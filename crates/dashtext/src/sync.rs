//! Opt into an isolated desktop profile. Only this profile participates in
//! automatic sync. SQLite remains authoritative for unsent edits on restart.
mod exchange;
mod merge;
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
    std::env::var("DASHTEXT_SYNC_PREVIEW").as_deref() == Ok("1")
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
            Ok(p.clone())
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
            p.excluded.remove(id);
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

struct Request {
    scope: String,
    peer: String,
    edit: Edit,
    reply: std::sync::mpsc::Sender<Result<()>>,
}
pub fn start(path: PathBuf, cx: &mut App) {
    let policy = path.with_file_name("sync.json");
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
                Library::global(cx).update(cx, |l, c| l.apply_sync(&req.edit, c))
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
