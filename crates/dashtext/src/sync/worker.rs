//! A worker owns the network and reads the library. All commits go through
//! Library on the UI thread, guarded by both the draft and document versions.
use std::collections::BTreeMap;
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
use tailnet_sync::App;
use tailnet_sync::Listener;
use tailnet_sync::Network;
use tailnet_sync::Policy;
use tailnet_sync::Session;
use tailnet_sync::discover;

use super::Conflict;
use super::Device;
use super::Edit;
use super::Mutation;
use super::Phase;
use super::Progress;
use super::Request;
use super::Runtime;
use super::exchange;
use super::merge;
use super::runtime;
use super::tombstones;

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
) -> Result<Progress> {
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
        return Ok(Progress::Partial);
    }
    let id = session.peer().id.clone();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    rt.change(|p| {
        ensure!(p.allows(session.tailnet(), &id), "sync paused");
        p.record_sync(session.peer(), now);
        Ok(())
    })?;
    Ok(Progress::Exchanged)
}

fn record(rt: &Runtime, id: &str, progress: Progress) {
    rt.show(|s| {
        if s.enabled
            && let Some(d) = s.devices.iter_mut().find(|d| d.id == id && !d.excluded)
        {
            d.progress = progress;
        }
    });
}

fn exchange_with(
    rt: &Runtime,
    store: &Store,
    sender: &Sender<Request>,
    session: Session,
    initiator: bool,
) {
    let id = session.peer().id.clone();
    let progress = transfer(rt, store, sender, session, initiator).unwrap_or(Progress::Failed);
    record(rt, &id, progress);
    if let Ok(list) = conflicts(store) {
        rt.show(|s| s.conflicts = list);
    }
}

fn policy(rt: &Runtime) -> Result<Policy, Phase> {
    let p = Policy::load(&rt.policy).map_err(|_error| Phase::Policy)?;
    if !p.enabled {
        rt.show(|s| s.enabled = false);
        return Err(Phase::Starting);
    }
    Ok(p)
}

fn discover_peers(rt: &Runtime) -> Result<Network, Phase> {
    let p = policy(rt)?;
    rt.show(|s| s.enabled = true);
    let net = discover().map_err(|_error| Phase::Discovery)?;
    #[cfg(test)]
    let net = super::tests::restrict_peers(net).map_err(|_error| Phase::Discovery)?;
    if p.tailnet.is_none() {
        rt.change(|p| Ok(p.pin(&net.tailnet)?))
            .map_err(|_error| Phase::Policy)?;
    }
    // Discovery can take seconds. Re-read exclusions under the same lock as
    // user controls so a late scan cannot undo a just-displayed preference.
    let _guard = rt.writer.lock().map_err(|_error| Phase::Policy)?;
    let p = policy(rt)?;
    if p.tailnet.as_deref() != Some(&net.tailnet) {
        return Err(Phase::Changed);
    }
    rt.show(|s| {
        s.last = p.last_sync.values().copied().max();
        let previous: BTreeMap<_, _> = std::mem::take(&mut s.devices)
            .into_iter()
            .filter(|d| !d.excluded && d.progress != Progress::Offline)
            .map(|d| (d.id, d.progress))
            .collect();
        s.devices = net
            .peers
            .iter()
            .map(|peer| {
                let excluded = p.excluded.contains(&peer.id);
                let progress = if !peer.online {
                    Progress::Offline
                } else if excluded {
                    Progress::Waiting
                } else {
                    previous.get(&peer.id).copied().unwrap_or(Progress::Waiting)
                };
                Device {
                    id: peer.id.clone(),
                    name: peer.name.clone(),
                    excluded,
                    last: p.last_sync.get(&peer.id).copied(),
                    progress,
                }
            })
            .collect();
    });
    Ok(net)
}

// Keep the listener alive across discovery refreshes. Otherwise two apps
// started together can repeatedly dial just as the other drops its socket.
#[derive(Default)]
struct Scheduler {
    socket: Option<Listener>,
    cursor: usize,
    started: bool,
}

// Linux monotonic time pauses during suspend. Refresh the peer list on
// wake, keeping the monotonic deadline if the wall clock moves backwards.
fn discovery_due(until: Instant, wall_until: SystemTime, now: Instant, wall: SystemTime) -> bool {
    now >= until || wall >= wall_until
}

impl Scheduler {
    fn cycle(
        &mut self,
        rt: &Runtime,
        store: &Store,
        sender: &Sender<Request>,
    ) -> Result<(), Phase> {
        let net = discover_peers(rt)?;
        // Never join a live desktop or a different test's exchange.
        #[cfg(not(test))]
        let (port, app) = (49374, "dashtext/2");
        #[cfg(test)]
        let (port, app) = if net.peers.len() == 2 {
            (49376, "dashtext-three-test/2")
        } else {
            (49375, "dashtext-test/2")
        };
        let app = App::new(app, &rt.policy).map_err(|_error| Phase::StartupFailed)?;
        if self
            .socket
            .as_ref()
            .is_none_or(|s| !s.local_addr().is_ok_and(|a| a.ip() == net.me.ip))
        {
            self.socket = None;
            let socket = app.listen(&net, port).map_err(|_error| Phase::Bind)?;
            socket.set_nonblocking(true).map_err(|_error| Phase::Bind)?;
            self.socket = Some(socket);
        }
        let Some(listener) = &self.socket else {
            return Err(Phase::Bind);
        };
        rt.show(|s| s.phase = Phase::Listening);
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
        {
            let p = policy(rt)?;
            match listener.try_accept() {
                Ok(Some(incoming)) => {
                    if let Ok(session) = incoming.authenticate(&app, &net) {
                        exchange_with(rt, store, sender, session, false);
                    }
                }
                Ok(None) => {
                    if remaining > 0 {
                        remaining -= 1;
                        self.cursor %= net.peers.len();
                        let peer = &net.peers[self.cursor];
                        self.cursor += 1;
                        // Rotate through slow or unreachable devices across cycles.
                        if !peer.online || net.me.id >= peer.id || !p.allows(&net.tailnet, &peer.id)
                        {
                            continue;
                        }
                        if let Ok(session) = app.connect(&net, peer, port) {
                            exchange_with(rt, store, sender, session, true);
                        } else {
                            record(rt, &peer.id, Progress::Unreachable);
                        }
                    } else {
                        sleep(Duration::from_millis(500));
                    }
                }
                Err(_) => return Err(Phase::Bind),
            }
        }
        Ok(())
    }
}
pub(super) fn run(path: &Path, sender: &Sender<Request>) {
    let Ok(rt) = runtime() else {
        return;
    };
    let Ok(store) = Store::open(path) else {
        rt.show(|s| s.phase = Phase::StartupFailed);
        return;
    };
    let mut scheduler = Scheduler::default();
    while !sender.is_closed() {
        if let Ok(list) = conflicts(&store) {
            rt.show(|s| s.conflicts = list);
        }
        if let Err(phase) = scheduler.cycle(rt, &store, sender) {
            scheduler = Scheduler::default();
            rt.show(|s| {
                s.phase = phase;
                if phase != Phase::Starting {
                    s.devices.clear();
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
    fn failed_attempts_leave_receipts_intact_and_exclusions_win() {
        use super::super::Status;

        let dir = tempfile::tempdir().expect("tempdir");
        let rt = Runtime {
            policy: dir.path().join("sync.json"),
            status: std::sync::Mutex::new(Status {
                enabled: true,
                phase: Phase::Listening,
                devices: vec![Device {
                    id: "other".into(),
                    name: "other".into(),
                    excluded: false,
                    last: None,
                    progress: Progress::Waiting,
                }],
                ..Status::default()
            }),
            writer: std::sync::Mutex::new(()),
        };
        rt.change(|p| {
            p.pin("home")?;
            p.last_sync.insert("other".into(), 42);
            Ok(())
        })
        .expect("update policy");
        for (progress, expected) in [
            (Progress::Exchanged, None),
            (
                Progress::Unreachable,
                Some("Couldn’t connect. Check Dashtext on this device."),
            ),
            (
                Progress::Partial,
                Some("Some drafts are still pending. Retrying…"),
            ),
            (Progress::Failed, Some("Sync interrupted. Retrying…")),
        ] {
            record(&rt, "other", progress);
            rt.show(|s| {
                assert_eq!(s.devices[0].message(), expected);
                assert_eq!(s.devices[0].last, Some(42));
                assert_eq!(s.last, Some(42));
                assert_eq!(s.message().is_some(), progress == Progress::Unreachable);
            });
        }
        rt.change(|p| {
            p.excluded.insert("other".into());
            Ok(())
        })
        .expect("update policy");
        record(&rt, "other", Progress::Failed);
        rt.show(|s| {
            assert_eq!(s.devices[0].message(), Some("Excluded"));
            assert!(s.message().is_some());
        });
        std::fs::write(&rt.policy, "invalid sensitive content").expect("corrupt policy");
        assert!(matches!(policy(&rt), Err(Phase::Policy)));
    }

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
