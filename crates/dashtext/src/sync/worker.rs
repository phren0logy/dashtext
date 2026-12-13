//! A worker owns the network and reads the library. All commits go through
//! Library on the UI thread, guarded by both the draft and document versions.
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Result;
use anyhow::ensure;
use async_channel::Sender;
use dashtext_core::DraftId;
use dashtext_core::Store;
use sha2::Digest as _;
use sha2::Sha256;
use tailnet_sync::Network;
use tailnet_sync::Policy;
use tailnet_sync::Session;
use tailnet_sync::discover;

use super::Conflict;
use super::Device;
use super::Edit;
use super::Mutation;
use super::Request;
use super::Runtime;
use super::exchange;
use super::merge;
use super::runtime;
use super::tombstones;

// A paired test must never join a running desktop's exchange.
const PORT: u16 = if cfg!(test) { 49375 } else { 49374 };
const APP: &str = if cfg!(test) {
    "dashtext-test/2"
} else {
    "dashtext/2"
};
const INTERVAL: Duration = Duration::from_secs(30);
type Docs = BTreeMap<DraftId, Vec<u8>>;

fn commit(sender: &Sender<Request>, edit: impl Into<Mutation>, session: &Session) -> Result<()> {
    let (reply, rx) = std::sync::mpsc::channel();
    sender
        .send_blocking(Request {
            edit: edit.into(),
            reply,
            scope: session.tailnet().to_owned(),
            peer: session.peer().id.clone(),
        })
        .map_err(|_closed| anyhow::anyhow!("app closed"))?;
    rx.recv()?
}

fn snapshot(store: &Store, mut apply: impl FnMut(Edit) -> Result<()>) -> Result<(Docs, bool)> {
    let mut pending = false;
    let pad = store.setting("scratchpad.id")?;
    let mut docs = Docs::new();
    for draft in store.sync_drafts()? {
        let id = draft.id;
        if pad.as_deref() == Some(&id.to_string()) {
            continue;
        }
        // Old Markdown sidecars could specify a nil ID. Never publish it or
        // silently change the identity of an existing local draft.
        if id.as_uuid().is_nil() {
            pending = true;
            continue;
        }
        let previous = store.sync_state(id)?;
        let previous = match previous {
            Some(state) if state.bytes.len() > merge::MAX_DOCUMENT => {
                pending = true;
                continue;
            }
            Some(state) if state.draft == draft => {
                docs.insert(id, state.bytes);
                continue;
            }
            previous => previous,
        };
        // Reuse the versions just read. The writer checks both before commit.
        let next = match merge::merge(Some(&draft), previous.as_ref(), None, None) {
            Err(err) if err.is::<merge::HistoryLimit>() => {
                pending = true;
                continue;
            }
            other => other?,
        };
        ensure!(next.draft.id == id, "wrong document");
        docs.insert(id, next.bytes.clone());
        apply(Edit {
            local: Some(draft),
            previous,
            next,
        })?;
    }
    Ok((docs, pending))
}

fn conflicts(store: &Store) -> Result<Vec<Conflict>> {
    let mut conflicts = Vec::new();
    for id in store.sync_conflicts()? {
        if let Some(state) = store.sync_state(id)?
            && state.conflict
            && let Some(draft) = store.draft(id)?
        {
            conflicts.push(Conflict {
                id,
                title: draft.title().chars().take(80).collect(),
                version: Sha256::digest(&state.bytes).to_vec(),
            });
        }
    }
    Ok(conflicts)
}

fn receive(
    store: &Store,
    id: DraftId,
    bytes: &[u8],
    mut apply: impl FnMut(Edit) -> Result<()>,
) -> Result<()> {
    ensure!(
        store.setting("scratchpad.id")?.as_deref() != Some(&id.to_string()),
        "private scratchpad"
    );
    let local = store.sync_draft(id)?;
    let previous = store.sync_state(id)?;
    let next = match merge::merge(local.as_ref(), previous.as_ref(), Some(bytes), None) {
        Ok(next) => next,
        Err(err) => {
            let Some(ref draft) = local else {
                return Err(err);
            };
            let Some((winner, copy)) = merge::recover(draft, previous.as_ref(), bytes)? else {
                return Err(err);
            };
            let key = copy.draft.id;
            ensure!(
                winner.draft.id == id && key != id,
                "wrong recovery identity"
            );
            if !store.sync_is_deleted(key)? && store.sync_draft(key)?.is_none() {
                apply(Edit {
                    local: None,
                    previous: None,
                    next: copy,
                })?;
            }
            winner
        }
    };
    ensure!(next.draft.id == id, "wrong document");
    if previous.as_ref() != Some(&next) {
        apply(Edit {
            local,
            previous,
            next,
        })?;
    }
    Ok(())
}

fn transfer(
    rt: &Runtime,
    store: &Store,
    sender: &Sender<Request>,
    mut session: Session,
    initiator: bool,
) -> Result<()> {
    let retired = store.sync_tombstones()?;
    let mut partial = false;
    for (id, digest) in tombstones::exchange(&mut session, initiator, &retired)? {
        if commit(sender, Mutation::Delete(id, digest), &session).is_err() {
            ensure!(
                Policy::load(&rt.policy)?.allows(session.tailnet(), &session.peer().id),
                "sync paused"
            );
            partial = true;
        }
    }
    let (docs, skipped) = snapshot(store, |e| commit(sender, e, &session))?;
    let (incoming, pending) = exchange::exchange(&mut session, initiator, &docs)?;
    partial |= pending || skipped;
    for (id, bytes) in incoming {
        if store.sync_is_deleted(id)? {
            partial = true;
            continue;
        }
        if receive(store, id, &bytes, |edit| commit(sender, edit, &session)).is_err() {
            ensure!(
                Policy::load(&rt.policy)?.allows(session.tailnet(), &session.peer().id),
                "sync paused"
            );
            partial = true;
        }
    }
    let receipt: &[u8] = if partial { b"partial" } else { b"committed" };
    if initiator {
        session.send(receipt)?;
    }
    let remote = session.receive()?;
    ensure!(
        remote == b"committed" || remote == b"partial",
        "receipt missing"
    );
    if !initiator {
        session.send(receipt)?;
    }
    if partial || remote == b"partial" {
        let list = conflicts(store)?;
        rt.show(|s| {
            s.message = "partial".into();
            s.conflicts = list;
        });
        return Ok(());
    }
    let id = session.peer().id.clone();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    rt.change(|p| {
        ensure!(p.allows(session.tailnet(), &id), "sync paused");
        p.last_sync.insert(id.clone(), now);
        Ok(())
    })?;
    let list = conflicts(store)?;
    rt.show(|s| {
        s.message = "active".into();
        s.conflicts = list;
        if let Some(d) = s.devices.iter_mut().find(|d| d.id == id) {
            d.last = stamp(now);
        }
    });
    Ok(())
}

fn stamp(secs: u64) -> String {
    i64::try_from(secs)
        .ok()
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn discover_peers(rt: &Runtime) -> Result<Network> {
    let p = Policy::load(&rt.policy)?;
    ensure!(p.enabled, "sync off");
    let net = discover()?;
    #[cfg(test)]
    let net = {
        let mut net = net;
        let peer = std::env::var("DASHTEXT_TEST_SYNC_PEER")?;
        net.peers.retain(|p| p.id == peer);
        ensure!(net.peers.len() == 1, "expected one test peer");
        net
    };
    if p.tailnet.is_none() {
        rt.change(|p| p.pin(&net.tailnet))?;
    } else if p.tailnet.as_deref() != Some(&net.tailnet) {
        rt.show(|s| {
            s.message = "changed".into();
            s.devices.clear();
        });
        anyhow::bail!("tailnet changed");
    }
    rt.show(|s| {
        s.devices = net
            .peers
            .iter()
            .map(|peer| Device {
                id: peer.id.clone(),
                name: peer.name.clone(),
                excluded: p.excluded.contains(&peer.id),
                last: p
                    .last_sync
                    .get(&peer.id)
                    .copied()
                    .map(stamp)
                    .unwrap_or_default(),
            })
            .collect();
        if s.message != "active" && s.message != "partial" {
            s.message.clear();
        }
    });
    Ok(net)
}

// Keep the listener alive across discovery refreshes. Otherwise two apps
// started together can repeatedly dial just as the other drops its socket.
#[derive(Default)]
struct Scheduler {
    socket: Option<TcpListener>,
    cursor: usize,
    started: bool,
}

// Linux monotonic time pauses during suspend. Refresh the peer list on
// wake, keeping the monotonic deadline if the wall clock moves backwards.
fn discovery_due(until: Instant, wall_until: SystemTime, now: Instant, wall: SystemTime) -> bool {
    now >= until || wall >= wall_until
}

impl Scheduler {
    fn cycle(&mut self, rt: &Runtime, store: &Store, sender: &Sender<Request>) -> Result<()> {
        let net = discover_peers(rt)?;
        if self
            .socket
            .as_ref()
            .is_none_or(|s| !s.local_addr().is_ok_and(|a| a.ip() == net.me.ip))
        {
            self.socket = None;
            let socket = tailnet_sync::listen(&net, PORT)?;
            socket.set_nonblocking(true)?;
            self.socket = Some(socket);
        }
        let Some(listener) = &self.socket else {
            anyhow::bail!("listener unavailable");
        };
        // One early retry catches simultaneous starts without steady-state polling.
        let period = if self.started {
            INTERVAL
        } else {
            Duration::from_secs(5)
        };
        self.started = true;
        let until = Instant::now() + period;
        let wall_until = SystemTime::now() + period;
        let mut remaining = net.peers.len();
        while !sender.is_closed()
            && !discovery_due(until, wall_until, Instant::now(), SystemTime::now())
            && Policy::load(&rt.policy)?.enabled
        {
            match listener.accept() {
                Ok((socket, _)) => {
                    if let Ok(session) = Session::accept(socket, &net, APP, &rt.policy)
                        && transfer(rt, store, sender, session, false).is_err()
                    {
                        rt.show(|s| s.message = "failed".into());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if remaining > 0 {
                        remaining -= 1;
                        self.cursor %= net.peers.len();
                        let peer = &net.peers[self.cursor];
                        self.cursor += 1;
                        // Rotate through slow or unreachable devices across cycles.
                        if !peer.online || net.me.id >= peer.id {
                            continue;
                        }
                        if let Ok(session) = Session::connect(&net, peer, PORT, APP, &rt.policy)
                            && transfer(rt, store, sender, session, true).is_err()
                        {
                            rt.show(|s| s.message = "failed".into());
                        }
                    } else {
                        sleep(Duration::from_millis(500));
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}
pub(super) fn run(path: &Path, sender: &Sender<Request>) {
    let (Ok(rt), Ok(store)) = (runtime(), Store::open(path)) else {
        return;
    };
    let mut scheduler = Scheduler::default();
    while !sender.is_closed() {
        if let Ok(list) = conflicts(&store) {
            rt.show(|s| s.conflicts = list);
        }
        if scheduler.cycle(rt, &store, sender).is_err() {
            scheduler = Scheduler::default();
            rt.show(|s| {
                if s.message != "changed" {
                    s.message = "paused".into();
                }
            });
            for _ in 0..10 {
                sleep(Duration::from_secs(1));
                if sender.is_closed() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use dashtext_core::Folder;

    use super::*;

    #[test]
    fn wake_refreshes_discovery_even_when_monotonic_time_pauses() {
        let start = Instant::now();
        let wall = UNIX_EPOCH + INTERVAL;
        let due = |now, time| discovery_due(start + INTERVAL, wall + INTERVAL, now, time);
        assert!(!due(start, wall));
        assert!(due(start, wall + Duration::from_hours(1)));
        assert!(due(start + INTERVAL, UNIX_EPOCH));
    }

    #[test]
    fn nil_import_does_not_block_other_drafts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.db");
        let mut writer = Store::open(&path)?;
        writer.sync_init()?;
        let reader = Store::open(&path)?;
        let file = dir.path().join("legacy.md");
        std::fs::write(&file, "legacy text")?;
        std::fs::write(
            file.with_extension("dashtext.json"),
            r#"{"id":"00000000-0000-0000-0000-000000000000","created_at":1,"modified_at":1,"tags":[],"archived":false,"flagged":false}"#,
        )?;
        writer.import_with_policy(
            &dashtext_core::read_markdown(&file)?,
            dashtext_core::ConflictPolicy::Abort,
        )?;
        let id = writer.create_draft("ordinary", Folder::Inbox, false)?.id();
        let (docs, pending) = snapshot(&reader, |edit| edit.apply(&mut writer))?;
        ensure!(pending && docs.len() == 1 && docs.contains_key(&id));
        ensure!(reader.sync_drafts()?.len() == 2);
        Ok(())
    }

    #[test]
    fn profile_round_trip_preserves_private_data_and_review() {
        let dir = tempfile::tempdir().expect("sandbox");
        let path = dir.path().join("a.db");
        let mut a = Store::open(&path).expect("first");
        let mut b = Store::open(&dir.path().join("b.db")).expect("second");
        a.sync_init().expect("init first");
        b.sync_init().expect("init second");
        let reader = Store::open(&path).expect("reader");
        let pad = a
            .create_draft("private", Folder::Inbox, false)
            .expect("scratchpad");
        a.set_setting("scratchpad.id", &pad.id().to_string())
            .expect("mark private");
        let id = a
            .create_draft("draft", Folder::Inbox, false)
            .expect("create")
            .id();
        let (docs, _) = snapshot(&reader, |edit| edit.apply(&mut a)).expect("seed");
        assert_eq!(docs.len(), 1);
        assert!(!docs.contains_key(&pad.id()));
        Edit::build(&b, id, Some(&docs[&id]), None)
            .expect("import")
            .apply(&mut b)
            .expect("persist");
        a.move_to(id, Folder::Trash).expect("trash");
        b.extend_draft(id, "offline", false).expect("edit");
        let (docs, _) = snapshot(&reader, |edit| edit.apply(&mut a)).expect("offline");
        Edit::build(&b, id, Some(&docs[&id]), None)
            .expect("merge")
            .apply(&mut b)
            .expect("review");
        assert_eq!(conflicts(&b).expect("list").len(), 1);
        assert!(b.move_to(id, Folder::Trash).is_err());
        let stale = Edit::build(&b, id, None, Some(Folder::Trash)).expect("decision");
        let restore = Edit::build(&b, id, None, Some(Folder::Inbox)).expect("restore");
        restore.apply(&mut b).expect("apply");
        assert!(stale.apply(&mut b).is_err());
        let resolved = b.sync_state(id).expect("read").expect("document");
        Edit::build(&reader, id, Some(&resolved.bytes), None)
            .expect("receive")
            .apply(&mut a)
            .expect("commit");
        assert_eq!(
            a.sync_draft(id).expect("first"),
            b.sync_draft(id).expect("second")
        );
        let backup = dir.path().join("snapshot.db");
        Store::backup_library(&path, &backup).expect("backup");
        let restored = dir.path().join("restored.db");
        Store::backup_library(&backup, &restored).expect("restore");
        let copy = Store::open(&restored).expect("restored writer");
        copy.sync_init().expect("resume sync");
        assert_eq!(
            copy.sync_state(id).expect("restored document"),
            a.sync_state(id).expect("original document")
        );
        assert!(resolved.draft.content.contains("offline"));
        assert!(conflicts(&reader).expect("resolved").is_empty());
        assert_eq!(
            snapshot(&reader, |_| anyhow::bail!("unexpected replay"))
                .expect("reopen")
                .0
                .len(),
            1
        );
    }
}

#[cfg(test)]
mod reconnect;
