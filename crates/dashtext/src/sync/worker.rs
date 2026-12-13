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
use super::Request;
use super::Runtime;
use super::exchange;
use super::runtime;

const PORT: u16 = 49374;
const APP: &str = "dashtext-preview/1";
const INTERVAL: Duration = Duration::from_secs(30);
type Docs = BTreeMap<DraftId, Vec<u8>>;

fn commit(sender: &Sender<Request>, edit: Edit, session: &Session) -> Result<()> {
    let (reply, rx) = std::sync::mpsc::channel();
    sender
        .send_blocking(Request {
            edit,
            reply,
            scope: session.tailnet().to_owned(),
            peer: session.peer().id.clone(),
        })
        .map_err(|_closed| anyhow::anyhow!("app closed"))?;
    rx.recv()?
}

fn snapshot(store: &Store, mut apply: impl FnMut(Edit) -> Result<()>) -> Result<Docs> {
    let pad = store.setting("scratchpad.id")?;
    let mut docs = Docs::new();
    for draft in store.sync_drafts()? {
        let id = draft.id;
        if pad.as_deref() == Some(&id.to_string()) {
            continue;
        }
        if let Some(state) = store.sync_state(id)?
            && state.draft == draft
        {
            docs.insert(id, state.bytes);
        } else {
            let edit = Edit::build(store, id, None, None)?;
            docs.insert(id, edit.next.bytes.clone());
            apply(edit)?;
        }
    }
    Ok(docs)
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

fn transfer(
    rt: &Runtime,
    store: &Store,
    sender: &Sender<Request>,
    mut session: Session,
    initiator: bool,
) -> Result<()> {
    let docs = snapshot(store, |e| commit(sender, e, &session))?;
    let incoming = exchange::exchange(&mut session, initiator, &docs)?;
    let mut skipped = false;
    for (id, bytes) in incoming {
        // An independently seeded UUID must never overwrite unrelated text.
        // Allow other drafts to make progress and withhold the success receipt.
        let Ok(edit) = Edit::build(store, id, Some(&bytes), None) else {
            skipped = true;
            continue;
        };
        if edit.previous.as_ref() != Some(&edit.next) {
            ensure!(
                Policy::load(&rt.policy)?.allows(session.tailnet(), &session.peer().id),
                "sync paused"
            );
            commit(sender, edit, &session)?;
        }
    }
    ensure!(!skipped, "unmergeable draft");
    // A transfer only counts as successful once both writers have committed.
    if initiator {
        session.send(b"committed")?;
    }
    ensure!(session.receive()? == b"committed", "receipt missing");
    if !initiator {
        session.send(b"committed")?;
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
        if s.message != "active" {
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
        let mut remaining = net.peers.len();
        while !sender.is_closed() && Instant::now() < until && Policy::load(&rt.policy)?.enabled {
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
        let docs = snapshot(&reader, |edit| edit.apply(&mut a)).expect("seed");
        assert_eq!(docs.len(), 1);
        assert!(!docs.contains_key(&pad.id()));
        Edit::build(&b, id, Some(&docs[&id]), None)
            .expect("import")
            .apply(&mut b)
            .expect("persist");
        a.move_to(id, Folder::Trash).expect("trash");
        b.extend_draft(id, "offline", false).expect("edit");
        let docs = snapshot(&reader, |edit| edit.apply(&mut a)).expect("offline");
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
                .len(),
            1
        );
    }
}
