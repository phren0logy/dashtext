//! Exercise the worker's SQLite boundary without a daemon, sockets or a UI.
//! Each peer has the same separate reader and writer connections as the app.
use anyhow::Context;
use dashtext_core::Folder;

use super::*;
use crate::sync::exchange;
use crate::sync::merge;
use crate::sync::round::Docs;
use crate::sync::round::receive;

struct Peer {
    reader: Store,
    writer: Store,
}

impl Peer {
    fn open(path: &Path) -> Result<Self> {
        let writer = Store::open(path)?;
        writer.sync_init()?;
        Ok(Self {
            reader: Store::open(path)?,
            writer,
        })
    }

    fn snapshot(&mut self) -> Result<Docs> {
        let (docs, pending) = snapshot(&self.reader, |e| e.apply(&mut self.writer))?;
        ensure!(!pending);
        Ok(docs)
    }

    fn deliver(&mut self, docs: &Docs) -> Result<()> {
        for (&id, bytes) in docs {
            receive(&self.reader, id, bytes, |e| e.apply(&mut self.writer))?;
        }
        Ok(())
    }
}

#[test]
fn offline_edits_survive_interrupted_commit_and_relay() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = Peer::open(&dir.path().join("a.db"))?;
    let path = dir.path().join("b.db");
    let mut b = Peer::open(&path)?;
    let mut c = Peer::open(&dir.path().join("c.db"))?;
    let id = a
        .writer
        .create_draft("one\ntwo\nthree", Folder::Inbox, false)?
        .id();
    let initial = a.snapshot()?;
    b.deliver(&initial)?;
    c.deliver(&initial)?;

    // Advance independent histories without sleeps or wall-clock ordering.
    for n in 0..32 {
        a.writer.extend_draft(id, &format!("start {n}"), true)?;
        b.writer.extend_draft(id, &format!("end {n}"), false)?;
        a.snapshot()?;
        b.snapshot()?;
    }
    a.writer.set_tags(id, "work")?;
    b.writer.set_tags(id, "trip")?;
    c.writer
        .save_edit(id, "one\ntwo\nthree", "one\n☕\nthree")?;
    let from_a = a.snapshot()?;
    let from_c = c.snapshot()?;

    // A local edit lands after the worker reads but before the writer commits.
    // The stale proposal must fail without touching the previous checkpoint.
    let prior = b.reader.sync_state(id)?;
    let interrupted = receive(&b.reader, id, &from_a[&id], |e| {
        b.writer.set_flagged(id, true)?;
        e.apply(&mut b.writer)
    });
    ensure!(interrupted.is_err() && b.reader.sync_state(id)? == prior);
    drop(b);
    let mut b = Peer::open(&path)?;
    b.deliver(&from_a)?;
    let history = b.reader.history(id)?;
    // Lost acknowledgement. Retry after restart before forwarding to C.
    drop(b);
    let mut b = Peer::open(&path)?;
    b.deliver(&from_a)?;
    ensure!(b.reader.history(id)? == history);
    let ab = b.snapshot()?;
    a.deliver(&from_c)?;
    c.deliver(&ab)?;
    b.deliver(&a.snapshot()?)?;
    b.deliver(&c.snapshot()?)?;
    let agreed = b.snapshot()?;
    a.deliver(&agreed)?;
    c.deliver(&agreed)?;
    let draft = b.reader.sync_draft(id)?.context("merged draft")?;
    let mut lines: Vec<_> = (0..32).rev().map(|n| format!("start {n}")).collect();
    lines.extend(["one".into(), "☕".into(), "three".into()]);
    lines.extend((0..32).map(|n| format!("end {n}")));
    ensure!(draft.content == lines.join("\n"));
    ensure!(draft.flagged && draft.tags == ["trip", "work"]);
    for peer in [&mut a, &mut b, &mut c] {
        ensure!(peer.reader.sync_draft(id)?.as_ref() == Some(&draft));
        ensure!(peer.snapshot()? == agreed);
        for replay in [&initial, &from_a, &from_c, &ab, &agreed] {
            receive(&peer.reader, id, &replay[&id], |_| {
                anyhow::bail!("unexpected replay write")
            })?;
        }
    }
    Ok(())
}

#[test]
fn deletion_relay_survives_restart_and_preserves_distinct_offline_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = Peer::open(&dir.path().join("a.db"))?;
    let path = dir.path().join("b.db");
    let mut b = Peer::open(&path)?;
    let mut c = Peer::open(&dir.path().join("c.db"))?;
    let id = a
        .writer
        .create_tagged("trip", Folder::Inbox, true, "work")?
        .id();
    let initial = a.snapshot()?;
    b.deliver(&initial)?;
    c.deliver(&initial)?;
    a.writer.delete(id)?;
    let markers = a.reader.sync_tombstones()?;
    let [(retired, digest)] = markers.as_slice() else {
        anyhow::bail!("expected one deletion")
    };
    ensure!(*retired == id);
    b.writer.extend_draft(id, "Paris", false)?;
    c.writer.extend_draft(id, "Tokyo", false)?;
    let stale = c.snapshot()?;
    ensure!(b.writer.sync_delete(id, *digest)?);
    // Disconnect after processing the deletion, before sending the new copy.
    drop(b);
    let mut b = Peer::open(&path)?;
    ensure!(!b.writer.sync_delete(id, *digest)?);
    ensure!(b.reader.sync_tombstones()? == markers);
    ensure!(c.writer.sync_delete(id, *digest)?);
    c.deliver(&b.snapshot()?)?;
    let agreed = c.snapshot()?;
    ensure!(agreed.len() == 2);
    for peer in [&mut a, &mut b, &mut c] {
        peer.deliver(&agreed)?;
        ensure!(!peer.writer.sync_delete(id, *digest)?);
        ensure!(peer.deliver(&stale).is_err());
        ensure!(peer.reader.sync_draft(id)?.is_none());
        ensure!(peer.reader.sync_state(id)?.is_none());
        ensure!(peer.reader.sync_tombstones()? == markers);
        ensure!(peer.snapshot()? == agreed);
        let drafts = peer.reader.sync_drafts()?;
        ensure!(
            drafts
                .iter()
                .all(|d| d.folder == Folder::Inbox && d.flagged && d.tags == ["work"])
        );
        let mut texts: Vec<_> = drafts.iter().map(|d| d.content.as_str()).collect();
        texts.sort_unstable();
        ensure!(texts == ["trip\nParis", "trip\nTokyo"]);
    }
    Ok(())
}

#[test]
fn reconnect_after_only_the_recovery_copy_committed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("c.db");
    let mut a = Peer::open(&dir.path().join("a.db"))?;
    let mut b = Peer::open(&dir.path().join("b.db"))?;
    let mut c = Peer::open(&path)?;
    let id = a.writer.create_draft("first", Folder::Inbox, false)?.id();
    let left = a.snapshot()?;
    // The same UUID was edited independently before the first checkpoint.
    let mut alternative = a.reader.sync_draft(id)?.context("seed")?;
    alternative.content = "second".into();
    let state = merge::merge(Some(&alternative), None, None, None)?;
    b.writer.sync_apply(None, None, &state)?;
    let right = b.snapshot()?;
    a.deliver(&right)?;
    let reconciled = a.snapshot()?;
    let (&copy, _) = reconciled
        .iter()
        .find(|(key, _)| **key != id)
        .context("recovery")?;
    let (original, incoming) = if reconciled[&id] == left[&id] {
        (&right, &left)
    } else {
        (&left, &right)
    };
    c.deliver(original)?;
    let interrupted = receive(&c.reader, id, &incoming[&id], |e| {
        ensure!(e.next.draft.id == copy, "disconnect before original commit");
        e.apply(&mut c.writer)
    });
    ensure!(interrupted.is_err());
    drop(c);
    let mut c = Peer::open(&path)?;
    let recovered = c.reader.sync_draft(copy)?.context("durable copy")?;
    ensure!(c.reader.sync_draft(id)?.context("original")?.content == recovered.content);
    c.writer.extend_draft(copy, "reviewed", false)?;
    c.deliver(incoming)?;
    let agreed = c.snapshot()?;
    ensure!(agreed.len() == 2 && agreed[&id] == reconciled[&id]);
    for peer in [&mut a, &mut b, &mut c] {
        peer.deliver(&agreed)?;
        peer.deliver(original)?;
        ensure!(peer.snapshot()? == agreed);
        ensure!(
            peer.reader.sync_draft(copy)?.context("reviewed")?.content
                == format!("{}\nreviewed", recovered.content)
        );
    }
    Ok(())
}

#[test]
fn checkpoint_after_long_partition_preserves_two_offline_versions() -> Result<()> {
    use automerge::AutoCommit;
    use automerge::ROOT;
    use automerge::ReadDoc;
    use automerge::transaction::Transactable;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.db");
    let mut a = Peer::open(&path)?;
    let mut b = Peer::open(&dir.path().join("b.db"))?;
    let mut c = Peer::open(&dir.path().join("c.db"))?;
    let id = a.writer.create_draft("base", Folder::Inbox, false)?.id();
    let initial = a.snapshot()?;
    b.deliver(&initial)?;
    c.deliver(&initial)?;

    // Advance A past automatic compaction without doing thousands of disk
    // writes. B and C can no longer merge their edits into the new history.
    a.writer.extend_draft(id, "first", false)?;
    let mut doc = AutoCommit::load(&a.snapshot()?[&id])?;
    for n in 0..4096 {
        doc.put(ROOT, "flagged", n % 2 == 0)?;
        doc.commit();
    }
    let history = doc.save();
    a.deliver(&Docs::from([(id, history)]))?;
    let checkpoint = a.snapshot()?;
    ensure!(AutoCommit::load(&checkpoint[&id])?.stats().num_changes == 2);
    b.writer.extend_draft(id, "second", false)?;
    c.writer.extend_draft(id, "third", false)?;
    let offline_b = b.snapshot()?;
    let offline_c = c.snapshot()?;

    // A recovers B, C receives the checkpoint first. Reconnect through B
    // after restart and replay both stale versions on all three replicas.
    a.deliver(&offline_b)?;
    c.deliver(&checkpoint)?;
    drop(a);
    let mut a = Peer::open(&path)?;
    b.deliver(&a.snapshot()?)?;
    b.deliver(&c.snapshot()?)?;
    let agreed = b.snapshot()?;
    ensure!(agreed.len() == 3 && agreed[&id] == checkpoint[&id]);
    for peer in [&mut a, &mut b, &mut c] {
        peer.deliver(&agreed)?;
        peer.deliver(&offline_b)?;
        peer.deliver(&offline_c)?;
        ensure!(peer.snapshot()? == agreed);
        let drafts = peer.reader.sync_drafts()?;
        let mut contents: Vec<_> = drafts.iter().map(|d| d.content.as_str()).collect();
        contents.sort_unstable();
        ensure!(contents == ["base\nfirst", "base\nsecond", "base\nthird"]);
    }
    Ok(())
}

#[test]
fn interrupted_multi_round_relay_preserves_edits_and_one_recovery_copy() -> Result<()> {
    use exchange::tests::paired;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("b.db");
    let mut a = Peer::open(&dir.path().join("a.db"))?;
    let mut b = Peer::open(&path)?;
    let mut c = Peer::open(&dir.path().join("c.db"))?;
    let id = a.writer.create_draft("base", Folder::Inbox, false)?.id();
    let retired = a
        .writer
        .create_tagged("plan", Folder::Inbox, true, "trip")?
        .id();
    let start = a.snapshot()?;
    b.deliver(&start)?;
    c.deliver(&start)?;

    // Keep the same note open for many offline edits. Both disconnected
    // devices also have the same unpublished change to a purged draft.
    for n in 0..64 {
        a.writer.extend_draft(id, &format!("before {n}"), true)?;
        b.writer.extend_draft(id, &format!("after {n}"), false)?;
        for peer in [&mut a, &mut b] {
            Edit::build(&peer.reader, id, None, None)?.apply(&mut peer.writer)?;
        }
    }
    c.writer.set_tags(id, "work")?;
    a.writer.delete(retired)?;
    let markers = a.reader.sync_tombstones()?;
    let [(deleted, digest)] = markers.as_slice() else {
        anyhow::bail!("expected one deletion")
    };
    ensure!(*deleted == retired);
    for peer in [&mut b, &mut c] {
        peer.writer.extend_draft(retired, "offline", false)?;
        ensure!(peer.writer.sync_delete(retired, *digest)?);
    }
    let additions = 513;
    for n in 0..additions {
        a.writer
            .create_draft(&format!("new {n}"), Folder::Inbox, false)?;
    }

    // Restart B halfway through applying the first 512-document
    // round. A commits B's side, but neither peer gets an acknowledgement.
    let (to_a, to_b, more) = paired(&a.snapshot()?, &b.snapshot()?)?;
    ensure!(more && to_b.len() == 512);
    a.deliver(&to_a)?;
    let committed: Docs = to_b.into_iter().take(256).collect();
    b.deliver(&committed)?;
    drop(b);
    let mut b = Peer::open(&path)?;
    let (to_a, to_b, more) = paired(&a.snapshot()?, &b.snapshot()?)?;
    // One shared note and the remaining additions. Both peers already have the copy.
    ensure!(!more && to_b.len() == additions + 1 - committed.len());
    ensure!(committed.keys().all(|key| !to_b.contains_key(key)));
    a.deliver(&to_a)?;
    b.deliver(&to_b)?;

    // C only exchanges documents with B. Relay its tag back to A.
    for right in [&mut c, &mut a] {
        for _ in 0..2 {
            let (incoming, outgoing, more) = paired(&b.snapshot()?, &right.snapshot()?)?;
            b.deliver(&incoming)?;
            right.deliver(&outgoing)?;
            if !more {
                break;
            }
        }
    }
    let agreed = b.snapshot()?;
    ensure!(agreed.len() == additions + 2);
    let mut lines: Vec<_> = (0..64).rev().map(|n| format!("before {n}")).collect();
    lines.push("base".into());
    lines.extend((0..64).map(|n| format!("after {n}")));
    for peer in [&mut a, &mut b, &mut c] {
        ensure!(paired(&agreed, &peer.snapshot()?)? == (Docs::new(), Docs::new(), false));
        ensure!(!peer.writer.sync_delete(retired, *digest)?);
        ensure!(peer.reader.sync_draft(retired)?.is_none());
        let note = peer.reader.sync_draft(id)?.context("merged text")?;
        ensure!(note.content == lines.join("\n") && note.tags == ["work"]);
        let drafts = peer.reader.sync_drafts()?;
        let mut copies = drafts.iter().filter(|d| d.content == "plan\noffline");
        let copy = copies.next().context("recovery copy")?;
        ensure!(copy.tags == ["trip"] && copy.flagged && copy.folder == Folder::Inbox);
        ensure!(copies.next().is_none());
    }
    Ok(())
}

#[test]
fn offline_edit_reopens_trash_review_after_restart_and_lost_ack() -> Result<()> {
    resolve_after_restart(Folder::Inbox)?;
    resolve_after_restart(Folder::Trash)
}

fn resolve_after_restart(choice: Folder) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.db");
    let mut a = Peer::open(&path)?;
    let mut b = Peer::open(&dir.path().join("b.db"))?;
    let id = a.writer.create_draft("minutes", Folder::Inbox, false)?.id();
    b.deliver(&a.snapshot()?)?;
    a.writer.move_to(id, Folder::Trash)?;
    b.writer.extend_draft(id, "first edit", false)?;
    let trash = a.snapshot()?;
    let edited = b.snapshot()?;
    a.deliver(&edited)?;
    b.deliver(&trash)?;
    ensure!(a.reader.sync_conflicts()? == [id] && b.reader.sync_conflicts()? == [id]);

    // A decides to discard the draft while B continues editing offline.
    Edit::build(&a.reader, id, None, Some(Folder::Trash))?.apply(&mut a.writer)?;
    let discarded = a.snapshot()?;
    for n in 0..32 {
        b.writer.extend_draft(id, &format!("line {n}"), false)?;
        Edit::build(&b.reader, id, None, None)?.apply(&mut b.writer)?;
    }
    let later = b.snapshot()?;
    let expected = b.reader.sync_draft(id)?.context("offline draft")?;
    a.deliver(&later)?;
    drop(a); // Commit succeeded but the acknowledgement never arrived.
    let mut a = Peer::open(&path)?;
    let history = a.reader.history(id)?;
    a.deliver(&later)?;
    ensure!(a.reader.history(id)? == history);
    b.deliver(&discarded)?;
    for peer in [&a, &b] {
        ensure!(peer.reader.sync_conflicts()? == [id]);
        ensure!(peer.reader.sync_draft(id)?.as_ref() == Some(&expected));
        ensure!(peer.writer.delete(id).is_err());
    }

    // A decision that includes all edits must survive stale, out-of-order
    // deliveries without recreating the conflict or adding revisions.
    Edit::build(&a.reader, id, None, Some(choice))?.apply(&mut a.writer)?;
    let mut expected = expected;
    expected.folder = choice;
    let resolved = a.snapshot()?;
    b.deliver(&resolved)?;
    for peer in [&mut a, &mut b] {
        let before = peer.reader.history(id)?;
        for replay in [&discarded, &later, &trash, &edited] {
            peer.deliver(replay)?;
        }
        ensure!(peer.reader.sync_conflicts()?.is_empty());
        ensure!(peer.reader.history(id)? == before);
        ensure!(peer.snapshot()? == resolved);
        ensure!(peer.reader.sync_drafts()? == std::slice::from_ref(&expected));
    }
    Ok(())
}
