//! SQLite remains authoritative for unsent edits on restart.
mod exchange;
mod merge;
mod tombstones;
mod worker;

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::OnceLock;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use dashtext_core::DraftId;
use dashtext_core::Folder;
use dashtext_core::Store;
use dashtext_core::SyncDraft;
use dashtext_core::SyncState;
use gpui_kit::App;
use sha2::Digest as _;
use sha2::Sha256;
use tailnet_sync::Policy;

use crate::i18n::tr;
use crate::library::Library;

pub fn available() -> bool {
    std::env::var("DASHTEXT_SYNC_OFF").as_deref() != Ok("1")
        && std::env::var_os("FLATPAK_ID").is_none()
        && !std::path::Path::new("/.flatpak-info").exists()
}

#[derive(Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub excluded: bool,
    pub last: String,
}
#[derive(Clone)]
pub struct Conflict {
    pub id: DraftId,
    pub title: String,
    pub version: Vec<u8>,
}
#[derive(Clone, Default)]
pub struct Status {
    pub enabled: bool,
    pub message: String,
    pub devices: Vec<Device>,
    pub conflicts: Vec<Conflict>,
}

struct Runtime {
    policy: PathBuf,
    status: Mutex<Status>,
    writer: Mutex<()>,
}
static RUNTIME: OnceLock<Runtime> = OnceLock::new();
fn runtime() -> Result<&'static Runtime> {
    RUNTIME.get().context("sync unavailable")
}
impl Runtime {
    fn change(&self, f: impl FnOnce(&mut Policy) -> Result<()>) -> Result<()> {
        let _guard = self
            .writer
            .lock()
            .map_err(|_poisoned| anyhow::anyhow!("sync unavailable"))?;
        let p = Policy::update(&self.policy, |p| {
            f(p)?;
            Ok::<_, anyhow::Error>(p.clone())
        })?;
        let mut view = self
            .status
            .lock()
            .map_err(|_poisoned| anyhow::anyhow!("sync unavailable"))?;
        view.enabled = p.enabled;
        for d in &mut view.devices {
            d.excluded = p.excluded.contains(&d.id);
        }
        Ok(())
    }
    fn show(&self, f: impl FnOnce(&mut Status)) {
        if let Ok(mut s) = self.status.lock() {
            f(&mut s);
        }
    }
}

pub fn status() -> Result<Status> {
    let mut view = runtime()?
        .status
        .lock()
        .map_err(|_poisoned| anyhow::anyhow!("sync unavailable"))?
        .clone();
    let message = tr(if view.enabled {
        match view.message.as_str() {
            "active" => "Sync complete.",
            "partial" => "Some drafts are still pending. Retrying…",
            "failed" => "Sync interrupted. Retrying…",
            "paused" => "Sync paused. Check Tailscale.",
            "changed" => "Sync paused. Tailnet changed.",
            _ => "Waiting for devices…",
        }
    } else {
        "Sync is off."
    });
    message.clone_into(&mut view.message);
    Ok(view)
}
pub fn set_enabled(enabled: bool) -> Result<()> {
    runtime()?.change(|p| {
        p.enabled = enabled;
        Ok(())
    })
}
pub fn set_excluded(id: &str, exclude: bool) -> Result<()> {
    runtime()?.change(|p| {
        if exclude {
            p.excluded.insert(id.to_owned());
        } else {
            p.include(id);
        }
        Ok(())
    })
}

pub(crate) struct Edit {
    local: Option<SyncDraft>,
    previous: Option<SyncState>,
    next: SyncState,
}
impl Edit {
    pub fn visible(&self) -> bool {
        self.local.as_ref() != Some(&self.next.draft)
    }
    pub fn apply(&self, store: &mut Store) -> Result<()> {
        ensure!(
            store.setting("scratchpad.id")?.as_deref() != Some(&self.next.draft.id.to_string()),
            "private scratchpad"
        );
        store.sync_apply(self.local.as_ref(), self.previous.as_ref(), &self.next)?;
        Ok(())
    }
    fn build(
        store: &Store,
        id: DraftId,
        incoming: Option<&[u8]>,
        choice: Option<Folder>,
    ) -> Result<Self> {
        let local = store.sync_draft(id)?;
        let previous = store.sync_state(id)?;
        let next = merge::merge(local.as_ref(), previous.as_ref(), incoming, choice)?;
        ensure!(next.draft.id == id, "wrong document");
        Ok(Self {
            local,
            previous,
            next,
        })
    }
}
pub fn resolve(id: DraftId, folder: Folder, version: &[u8], cx: &mut App) -> Result<()> {
    let library = Library::global(cx);
    let edit = Edit::build(library.read(cx).sync_reader(), id, None, Some(folder))?;
    ensure!(
        edit.previous
            .as_ref()
            .is_some_and(|v| v.conflict && Sha256::digest(&v.bytes).as_slice() == version),
        "stale review"
    );
    library.update(cx, |l, c| l.apply_sync(&edit, c))?;
    runtime()?.show(|s| s.conflicts.retain(|c| c.id != id));
    Ok(())
}

enum Mutation {
    Draft(Box<Edit>),
    Delete(DraftId, [u8; 32]),
}
impl From<Edit> for Mutation {
    fn from(edit: Edit) -> Self {
        Self::Draft(Box::new(edit))
    }
}

struct Request {
    scope: String,
    peer: String,
    edit: Mutation,
    reply: std::sync::mpsc::Sender<Result<()>>,
}
fn inherit_preferences(path: &std::path::Path) -> Result<()> {
    let old = path.with_file_name("sync-preview").join("sync.json");
    if !path.try_exists()? && old.try_exists()? {
        let mut previous = Policy::load(&old)?;
        previous.last_sync.clear();
        Policy::update(path, |policy| {
            if !path.try_exists()? {
                *policy = previous;
            }
            Ok::<_, anyhow::Error>(())
        })?;
    }
    Ok(())
}

pub fn start(path: PathBuf, cx: &mut App) {
    let policy = path.with_file_name("sync.json");
    if inherit_preferences(&policy).is_err() {
        log::warn!("Sync paused. Could not read previous sync preferences.");
        return;
    }
    let enabled = Policy::load(&policy).is_ok_and(|p| p.enabled);
    let rt = Runtime {
        policy,
        status: Mutex::new(Status {
            enabled,
            ..Status::default()
        }),
        writer: Mutex::new(()),
    };
    if RUNTIME.set(rt).is_err() {
        return;
    }
    let (sender, rx) = async_channel::bounded::<Request>(1);
    cx.spawn(async move |cx| {
        while let Ok(req) = rx.recv().await {
            let result = cx.update(|cx| {
                ensure!(
                    Policy::load(&runtime()?.policy)?.allows(&req.scope, &req.peer),
                    "sync paused"
                );
                let target = match &req.edit {
                    Mutation::Draft(e) => e.visible().then_some(e.next.draft.id),
                    Mutation::Delete(id, _) => Some(*id),
                };
                if let Some(id) = target {
                    ensure!(crate::app::flush_for_sync(id, cx), "pending edits");
                }
                Library::global(cx).update(cx, |l, c| match &req.edit {
                    Mutation::Draft(e) => l.apply_sync(e, c),
                    Mutation::Delete(id, digest) => l.sync_delete(*id, *digest, c),
                })
            });
            _ = req.reply.send(result);
        }
    })
    .detach();
    if std::thread::Builder::new()
        .name("draft-sync".into())
        .spawn(move || worker::run(&path, &sender))
        .is_err()
    {
        log::warn!("Could not start sync worker");
    }
}

#[cfg(test)]
mod tests {
    use tailnet_sync::Network;

    use super::*;

    pub(super) fn restrict_peers(mut net: Network) -> Result<Network> {
        let one = std::env::var("DASHTEXT_TEST_SYNC_PEER");
        let two = std::env::var("DASHTEXT_TEST_SYNC_PEERS");
        match (one, two) {
            (Ok(peer), Err(std::env::VarError::NotPresent)) => {
                net.peers.retain(|p| p.id == peer);
                ensure!(net.peers.len() == 1, "expected one test peer");
            }
            (Err(std::env::VarError::NotPresent), Ok(peers)) => {
                let (a, b) = peers.split_once(',').context("expected two test IDs")?;
                net.peers.retain(|p| p.id == a || p.id == b);
                ensure!(net.peers.len() == 2, "expected two distinct eligible peers");
            }
            _ => anyhow::bail!("set exactly one test peer variable"),
        }
        Ok(net)
    }

    // Each test runs alone in a fresh process with a new policy. Only a
    // completed exchange with every selected peer can populate all receipts.
    fn reconnect(cx: &mut gpui_kit::TestAppContext, dir: &tempfile::TempDir, net: &Network) {
        cx.executor().allow_parking();
        let db = dir.path().join("library.db");
        let policy = dir.path().join("sync.json");
        cx.update(|cx| {
            crate::app::init(cx);
            Library::global(cx)
                .read(cx)
                .sync_reader()
                .sync_init()
                .expect("sync tables");
            start(db, cx);
        });
        let deadline = std::time::Instant::now()
            + std::time::Duration::from_mins(if net.peers.len() == 2 { 4 } else { 2 });
        loop {
            cx.run_until_parked();
            let p = Policy::load(&policy).expect("policy");
            if net
                .peers
                .iter()
                .all(|peer| p.last_sync.contains_key(&peer.id))
            {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "only {} of {} peer receipts",
                p.last_sync.len(),
                net.peers.len()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[gpui_kit::test]
    #[ignore = "requires two devices with DASHTEXT_TEST_SYNC_PEER set to each other"]
    fn paired_desktop_sync(cx: &mut gpui_kit::TestAppContext) {
        let net = restrict_peers(tailnet_sync::discover().expect("Tailscale")).expect("peer");
        assert_eq!(net.peers.len(), 1);
        assert!(net.peers[0].online);
        let ours = if net.me.id < net.peers[0].id {
            "left"
        } else {
            "right"
        };
        // Force a second round in each direction using only the test listener.
        let dir = crate::test_support::init(cx, &[]);
        {
            let seed = Store::open(&dir.path().join("library.db")).expect("seed");
            for index in 0..=512 {
                let draft = seed
                    .create_draft(&format!("{ours} {index}"), Folder::Inbox, false)
                    .expect("create fixture");
                if index == 0 {
                    seed.set_tags(draft.id(), "pilot").expect("pilot tag");
                }
            }
        }
        reconnect(cx, &dir, &net);
        let reader = Store::open(&dir.path().join("library.db")).expect("reopen");
        let drafts = reader.sync_drafts().expect("drafts");
        assert_eq!(drafts.len(), 1026);
        let expected = ["left", "right"]
            .into_iter()
            .flat_map(|side| (0..=512).map(move |i| format!("{side} {i}")))
            .collect::<std::collections::BTreeSet<_>>();
        let actual = drafts
            .into_iter()
            .map(|d| {
                if d.content.ends_with(" 0") {
                    assert_eq!(d.tags, ["pilot"]);
                } else {
                    assert!(d.tags.is_empty());
                }
                d.content
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(actual, expected);
    }

    #[gpui_kit::test]
    #[ignore = "requires three devices, each with DASHTEXT_TEST_SYNC_PEERS=OTHER_ID,OTHER_ID"]
    fn three_device_sync(cx: &mut gpui_kit::TestAppContext) {
        let net = restrict_peers(tailnet_sync::discover().expect("Tailscale")).expect("peers");
        assert_eq!(net.peers.len(), 2);
        assert!(net.peers.iter().all(|p| p.online));
        let rank = net.peers.iter().filter(|p| p.id < net.me.id).count();
        let dir = crate::test_support::init(cx, &[]);
        let db = dir.path().join("library.db");
        let live = "01923344-5566-7788-9911-aabbccddeeff".parse().expect("id");
        let retired = "01923344-5566-7788-9911-aabbccddee00".parse().expect("id");
        // Start from identical checkpoints, as if restoring the same backup.
        // Close the offline writer before the real desktop worker takes over.
        {
            let mut store = Store::open(&db).expect("offline writer");
            store.sync_init().expect("init");
            for (id, content) in [(live, "one\ntwo\nthree"), (retired, "trip")] {
                let draft = SyncDraft {
                    id,
                    content: content.into(),
                    folder: Folder::Inbox,
                    flagged: false,
                    tags: vec![],
                };
                let state = merge::merge(Some(&draft), None, None, None).expect("seed");
                store.sync_apply(None, None, &state).expect("checkpoint");
            }
            match rank {
                0 => {
                    store.extend_draft(live, "before", true).expect("prepend");
                    store.delete(retired).expect("delete");
                }
                1 => {
                    store
                        .save_edit(live, "one\ntwo\nthree", "one\n☕\nthree")
                        .expect("edit");
                    store
                        .extend_draft(retired, "Paris", false)
                        .expect("offline edit");
                }
                _ => {
                    store.extend_draft(live, "after", false).expect("append");
                    store.set_tags(live, "travel").expect("tag");
                }
            }
        }
        reconnect(cx, &dir, &net);
        let reader = Store::open(&db).expect("reopen");
        assert!(reader.sync_is_deleted(retired).expect("tombstone"));
        assert!(reader.sync_draft(retired).expect("retired").is_none());
        assert!(reader.sync_conflicts().expect("conflicts").is_empty());
        let drafts = reader.sync_drafts().expect("drafts");
        assert_eq!(drafts.len(), 2);
        assert!(drafts.iter().any(|draft| draft.id == live));
        for draft in drafts {
            assert_eq!(draft.folder, Folder::Inbox);
            if draft.id == live {
                assert_eq!(draft.content, "before\none\n☕\nthree\nafter");
                assert_eq!(draft.tags, ["travel"]);
            } else {
                assert_eq!(draft.content, "trip\nParis");
            }
            let state = reader
                .sync_state(draft.id)
                .expect("read")
                .expect("checkpoint");
            assert_eq!(state.draft, draft);
        }
    }

    #[test]
    fn inherit_only_preferences_once() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sync.json");
        let legacy = dir.path().join("sync-preview/sync.json");
        Policy::update(&legacy, |p| {
            p.pin("home")?;
            p.enabled = false;
            p.excluded.insert("skip".into());
            p.last_sync.insert("other".into(), 42);
            Ok::<_, anyhow::Error>(())
        })?;
        inherit_preferences(&path)?;
        let p = Policy::load(&path)?;
        ensure!(!p.enabled);
        ensure!(p.excluded.contains("skip"));
        ensure!(p.tailnet.as_deref() == Some("home"));
        ensure!(p.last_sync.is_empty());
        Policy::update(&path, |p| {
            p.enabled = true;
            Ok::<_, anyhow::Error>(())
        })?;
        std::fs::write(&legacy, b"broken")?;
        inherit_preferences(&path)?;
        ensure!(Policy::load(&path)?.enabled);
        std::fs::remove_file(&path)?;
        ensure!(inherit_preferences(&path).is_err());
        Ok(())
    }
}
