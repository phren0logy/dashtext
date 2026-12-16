use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use dashtext_core::Store;
use serde_json::Value;
use serde_json::json;
use tailnet_sync::App;
use tailnet_sync::Policy;
use tailnet_sync::embedded::Node;
use tailnet_sync::embedded::NodeState;

pub(super) static NODE: OnceLock<Node> = OnceLock::new();

pub(super) static ACTIVE: AtomicBool = AtomicBool::new(false);

fn check_active() -> Result<()> {
    ensure!(ACTIVE.load(Ordering::Acquire), "Sync stopped.");
    Ok(())
}

// Only explicit foreground actions enter here, serialized by the app's library queue.
// No inbound listener. A login or a refresh alone never exchanges draft data.
pub(super) fn request(path: &Path, private: &Path, reader: &Store, selected: Option<&str>) -> Result<Value> {
    check_active()?;
    let dir = private.join("PhoneSync");
    if NODE.get().is_none() {
        let node = Node::start(&dir.join("node"), "dashtext-iphone", false)?;
        NODE.set(node)
            .map_err(|_| anyhow::anyhow!("Node already running."))?;
    }
    let node = NODE.get().context("Could not start Tailscale.")?;
    match node.state()? {
        NodeState::Ready => {}
        NodeState::NeedsLogin { url: Some(url) } => return Ok(json!({"state":"login","url":url})),
        NodeState::NeedsApproval => return Ok(json!({"state":"approval"})),
        NodeState::Offline => return Ok(json!({"state":"offline"})),
        _ => return Ok(json!({"state":"starting"})),
    }
    let net = node.discover()?;
    check_active()?;
    let policy = dir.join("sync.json");
    Policy::update(&policy, |p| p.pin(&net.tailnet))?;
    let snapshot = Policy::load(&policy)?;
    if let Some(id) = selected {
        let peer = net
            .peers
            .iter()
            .find(|peer| peer.id == id && peer.online)
            .context("Device unavailable. Refresh the device list.")?;
        snapshot.check(&net.tailnet, id)?;
        let app = App::new("dashtext/2", &policy)?;
        check_active()?;
        let mut session = node.connect(&app, &net, peer, 49374)?;
        check_active()?;
        let mut writer = Store::open(path)?;
        writer.sync_init()?;
        let mut changed = false;
        let complete =
            round::exchange_round(&policy, reader, &mut session, true, |edit, session| {
                check_active()?;
                Policy::load(&policy)?.check(session.tailnet(), &session.peer().id)?;
                match edit {
                    round::Mutation::Draft(edit) => edit.apply(&mut writer)?,
                    round::Mutation::Delete(id, digest) => {
                        writer.sync_delete(id, digest)?;
                    }
                }
                changed = true;
                Ok(())
            })?;
        if !complete {
            return Ok(json!({"state":"partial","changed":changed}));
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        Policy::update(&policy, |p| {
            check_active()?;
            ensure!(
                p.allows(session.tailnet(), &session.peer().id),
                "Sync paused."
            );
            p.record_sync(session.peer(), now);
            Ok::<_, anyhow::Error>(())
        })?;
        return Ok(json!({"state":"complete","changed":changed}));
    }
    let peers: Vec<_> = net
        .peers
        .iter()
        .filter(|peer| snapshot.allows(&net.tailnet, &peer.id))
        .map(|peer| {
            json!({"id":peer.id,"name":peer.name,"online":peer.online,
                           "last":snapshot.last_sync.get(&peer.id)})
        })
        .collect();
    Ok(json!({"state":"ready","peers":peers}))
}

#[cfg(test)]
mod tests {
    use dashtext_core::Folder;

    use super::*;

    #[test]
    fn cancel_before_discovery_never_starts_a_node() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.db");
        let store = Store::open(&path)?;
        crate::dashtext_begin_sync();
        check_active()?;
        crate::dashtext_interrupt();
        assert!(request(&path, dir.path(), &store, Some("fixture")).is_err());
        assert!(!dir.path().join("PhoneSync").exists());
        Ok(())
    }

    #[test]
    fn desktop_and_phone_exchange_saved_drafts_without_stashed_text() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let phone_path = dir.path().join("phone.db");
        let desktop_path = dir.path().join("desktop.db");
        let mut phone = Store::open(&phone_path)?;
        let mut desktop = Store::open(&desktop_path)?;
        phone.sync_init()?;
        desktop.sync_init()?;
        let phone_reader = Store::open(&phone_path)?;
        let desktop_reader = Store::open(&desktop_path)?;

        let note = phone.commit_capture("# Shopping\n- Tea  \n", "errands", true)?;
        phone.stash_capture("Unfinished", "", false)?;
        let other = desktop.create_draft("Desk", Folder::Archive, false)?;
        let (a, _) = round::snapshot(&phone_reader, |e| e.apply(&mut phone))?;
        let (b, _) = round::snapshot(&desktop_reader, |e| e.apply(&mut desktop))?;
        let (to_phone, to_desktop, more) = exchange::tests::paired(&a, &b)?;
        assert!(!more);
        assert_eq!((to_phone.len(), to_desktop.len()), (1, 1));
        for _ in 0..2 {
            round::receive(&phone_reader, other.id(), &to_phone[&other.id()], |e| {
                e.apply(&mut phone)
            })?;
            round::receive(&desktop_reader, note.id(), &to_desktop[&note.id()], |e| {
                e.apply(&mut desktop)
            })?;
        }
        let saved = desktop.draft(note.id())?.context("missing phone draft")?;
        assert_eq!(saved.content(), note.content());
        assert!(saved.is_flagged() && saved.has_tag("errands"));
        assert_eq!(
            phone
                .draft(other.id())?
                .context("missing desktop draft")?
                .folder(),
            Folder::Archive
        );
        assert_eq!(phone.capture_state()?.0, "Unfinished");
        assert!(desktop.capture_state()?.0.is_empty());
        Ok(())
    }
}
