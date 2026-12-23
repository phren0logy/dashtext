//! Both peers derive the same ordered batches from two frozen manifests.
//! The initiator writes first in each phase. No requests or end markers are needed.
use std::collections::BTreeMap;

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use automerge::Automerge;
use automerge::ROOT;
use automerge::ReadDoc;
use dashtext_core::DraftId;
use sha2::Digest;
use sha2::Sha256;
use tailnet_sync::MAX_FRAME;
use tailnet_sync::Session;

// A session is one bounded round. Both sides derive the plan from the same
// manifests. A retry filters committed hashes before applying either limit.
const MAGIC: &[u8] = b"DTX2";
const MAX_DOCS: usize = 250_000;
const MAX_DOCUMENT: usize = 32 * 1024 * 1024;
const MAX_TRANSFER: usize = 64 * 1024 * 1024;
const ROUND_DOCS: usize = 512;
// Magic, total count and per-sender rotation seed. Each record contains
// a canonical UUID, big-endian u32 byte count and SHA-256 of serialized bytes.
const HEADER: usize = 12;
const RECORD: usize = 36 + 4 + 32;
const PAGE: usize = (MAX_FRAME - HEADER) / RECORD;

type Docs = BTreeMap<DraftId, Vec<u8>>;
type Manifest = BTreeMap<DraftId, Entry>;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Entry {
    len: usize,
    hash: [u8; 32],
}

fn validate(id: DraftId, len: usize) -> Result<()> {
    ensure!(!id.as_uuid().is_nil(), "invalid draft UUID");
    ensure!(len > 0, "empty sync document");
    Ok(())
}

fn manifest(docs: &Docs) -> Result<Manifest> {
    ensure!(docs.len() <= MAX_DOCS, "too many drafts");
    docs.iter()
        .map(|(&id, bytes)| {
            validate(id, bytes.len())?;
            Ok((
                id,
                Entry {
                    len: bytes.len(),
                    hash: Sha256::digest(bytes).into(),
                },
            ))
        })
        .collect()
}

trait Frames {
    fn send(&mut self, bytes: &[u8]) -> Result<()>;
    fn receive(&mut self) -> Result<Vec<u8>>;
}

impl Frames for Session {
    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        Session::send(self, bytes).map_err(Into::into)
    }
    fn receive(&mut self) -> Result<Vec<u8>> {
        Session::receive(self).map_err(Into::into)
    }
}

// UUIDv7 has a time prefix and a random suffix. Grouping by suffix keeps
// recent edits spread across the buckets without storing per-peer state.
type Summary = [[u8; 32]; 256];

fn bucket(id: DraftId) -> usize {
    usize::from(id.as_uuid().as_bytes()[15])
}

fn summary(entries: &Manifest) -> Summary {
    let mut hashes: [Sha256; 256] = std::array::from_fn(|_| Sha256::new());
    for (&id, entry) in entries {
        let digest = &mut hashes[bucket(id)];
        digest.update(id.as_uuid().as_bytes());
        digest.update(entry.hash);
    }
    hashes.map(|hash| hash.finalize().into())
}

fn compare(session: &mut impl Frames, initiator: bool, local: &Summary) -> Result<Summary> {
    let bytes = local.as_flattened();
    if initiator {
        session.send(bytes)?;
    }
    let frame = session.receive()?;
    ensure!(frame.len() == bytes.len(), "invalid bucket summary");
    if !initiator {
        session.send(bytes)?;
    }
    let mut remote = [[0; 32]; 256];
    remote.as_flattened_mut().copy_from_slice(&frame);
    Ok(remote)
}

fn send_manifest(session: &mut impl Frames, entries: &Manifest, seed: u32) -> Result<()> {
    let count = u32::try_from(entries.len())?.to_be_bytes();
    let mut iter = entries.iter();
    loop {
        let mut frame = MAGIC.to_vec();
        frame.extend_from_slice(&count);
        frame.extend_from_slice(&seed.to_be_bytes());
        for (id, entry) in iter.by_ref().take(PAGE) {
            frame.extend_from_slice(id.to_string().as_bytes());
            // Preserve the hash even for unsupported sizes. Never let an
            // oversized local draft prevent unrelated changes from syncing.
            frame.extend_from_slice(&u32::try_from(entry.len).unwrap_or(u32::MAX).to_be_bytes());
            frame.extend_from_slice(&entry.hash);
        }
        session.send(&frame)?;
        if iter.len() == 0 {
            return Ok(());
        }
    }
}

fn receive_manifest(session: &mut impl Frames) -> Result<(Manifest, u32)> {
    let mut entries = Manifest::new();
    let mut header = None;
    loop {
        let frame = session.receive()?;
        ensure!(
            frame.len() >= HEADER && frame.starts_with(MAGIC),
            "invalid sync manifest"
        );
        let count = usize::try_from(u32::from_be_bytes(frame[4..8].try_into()?))?;
        let seed = u32::from_be_bytes(frame[8..12].try_into()?);
        ensure!(
            count <= MAX_DOCS && header.is_none_or(|h| h == (count, seed)),
            "invalid manifest header"
        );
        header = Some((count, seed));
        let bytes = &frame[HEADER..];
        ensure!(
            bytes.len() == (count - entries.len()).min(PAGE) * RECORD,
            "invalid manifest size"
        );
        for record in bytes.as_chunks::<RECORD>().0 {
            let raw = std::str::from_utf8(&record[..36])?;
            let id: DraftId = raw.parse().ok().context("invalid draft UUID")?;
            ensure!(
                raw == id.to_string() && entries.keys().next_back().is_none_or(|last| *last < id),
                "invalid manifest key"
            );
            let len = usize::try_from(u32::from_be_bytes(record[36..40].try_into()?))?;
            validate(id, len)?;
            entries.insert(
                id,
                Entry {
                    len,
                    hash: record[40..].try_into()?,
                },
            );
        }
        if entries.len() == count {
            return Ok((entries, seed));
        }
    }
}

type Batch = Vec<(DraftId, Entry)>;

fn batches(source: &Manifest, destination: &Manifest, seed: u32) -> (Vec<Batch>, bool) {
    let mut changes: Vec<_> = source
        .iter()
        .filter(|(id, entry)| destination.get(id) != Some(entry))
        .map(|(&id, &entry)| (id, entry))
        .collect();
    // Rotate *differences*, not the entire library. Even if one device keeps
    // changing its earliest entries, the next round can reach the others.
    let count = changes.len();
    if count != 0 {
        changes.rotate_left(seed as usize % count);
    }
    // Reserve one slot each for a normal update and a fragmented document.
    // Together these always fit the round budget.
    if let Some(i) = changes.iter().position(|(_, entry)| entry.len <= MAX_FRAME) {
        changes.swap(0, i);
        if let Some(i) = changes
            .iter()
            .position(|(_, entry)| entry.len > MAX_FRAME && entry.len <= MAX_DOCUMENT)
        {
            changes.swap(1, i);
        }
    }
    let mut result = Vec::new();
    let mut batch = Batch::new();
    let mut size = 0;
    let mut remaining = MAX_TRANSFER;
    let mut sent = 0;
    for (id, entry) in changes {
        if sent == ROUND_DOCS {
            break;
        }
        if entry.len > MAX_DOCUMENT || entry.len > remaining {
            continue;
        }
        remaining -= entry.len;
        sent += 1;
        if !batch.is_empty() && size + entry.len > MAX_FRAME {
            result.push(std::mem::take(&mut batch));
            size = 0;
        }
        size += entry.len;
        batch.push((id, entry));
    }
    if !batch.is_empty() {
        result.push(batch);
    }
    (result, sent < count)
}

fn unpack(batch: &Batch, mut frame: &[u8], incoming: &mut Docs) -> Result<()> {
    for &(id, entry) in batch {
        let (bytes, rest) = frame
            .split_at_checked(entry.len)
            .context("short sync batch")?;
        ensure!(
            <[u8; 32]>::from(Sha256::digest(bytes)) == entry.hash,
            "sync digest mismatch"
        );
        let doc = Automerge::load(bytes)
            .ok()
            .context("invalid sync document")?;
        let ids = doc
            .get_all(ROOT, "id")
            .ok()
            .context("invalid document identity")?;
        ensure!(
            matches!(ids.as_slice(), [(value, _)] if value.as_str() == Some(id.to_string().as_str())),
            "document identity mismatch"
        );
        incoming.insert(id, bytes.to_vec());
        frame = rest;
    }
    ensure!(frame.is_empty(), "trailing sync data");
    Ok(())
}

fn send_batch(session: &mut impl Frames, batch: &Batch, docs: &Docs) -> Result<()> {
    if let [(id, _)] = batch.as_slice() {
        for chunk in docs.get(id).context("missing draft")?.chunks(MAX_FRAME) {
            session.send(chunk)?;
        }
    } else {
        let mut bytes = Vec::new();
        for (id, _) in batch {
            bytes.extend_from_slice(docs.get(id).context("missing draft")?);
        }
        session.send(&bytes)?;
    }
    Ok(())
}

fn receive_batch(session: &mut impl Frames, batch: &Batch, incoming: &mut Docs) -> Result<()> {
    let len: usize = batch.iter().map(|(_, e)| e.len).sum();
    let mut bytes = session.receive()?;
    ensure!(bytes.len() == len.min(MAX_FRAME), "wrong batch size");
    while bytes.len() < len {
        let frame = session.receive()?;
        ensure!(
            frame.len() == (len - bytes.len()).min(MAX_FRAME),
            "wrong chunk size"
        );
        bytes.extend_from_slice(&frame);
    }
    unpack(batch, &bytes, incoming)
}

pub(super) fn exchange(
    session: &mut Session,
    initiator: bool,
    docs: &Docs,
) -> Result<(Docs, bool)> {
    let seed = getrandom::u32()
        .ok()
        .context("sync round seed unavailable")?;
    exchange_frames(session, initiator, docs, seed)
}

fn exchange_frames(
    session: &mut impl Frames,
    initiator: bool,
    docs: &Docs,
    seed: u32,
) -> Result<(Docs, bool)> {
    let mut local = manifest(docs)?;
    let ours = summary(&local);
    let theirs = compare(session, initiator, &ours)?;
    if ours == theirs {
        return Ok((Docs::new(), false));
    }
    let changed = |i: usize| ours[i] != theirs[i];
    local.retain(|&id, _| changed(bucket(id)));
    if initiator {
        send_manifest(session, &local, seed)?;
    }
    let (remote, remote_seed) = receive_manifest(session)?;
    let received = summary(&remote);
    ensure!(
        remote.keys().all(|&id| changed(bucket(id)))
            && (0..theirs.len()).all(|i| !changed(i) || received[i] == theirs[i]),
        "manifest does not match summary"
    );
    if !initiator {
        send_manifest(session, &local, seed)?;
    }
    let (outbound, more_out) = batches(&local, &remote, seed);
    let (inbound, more_in) = batches(&remote, &local, remote_seed);
    let mut incoming = Docs::new();
    for sending in [initiator, !initiator] {
        if sending {
            for batch in &outbound {
                send_batch(session, batch, docs)?;
            }
        } else {
            for batch in &inbound {
                receive_batch(session, batch, &mut incoming)?;
            }
        }
    }
    Ok((incoming, more_out || more_in))
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::VecDeque;
    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::Sender;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use automerge::ObjType;
    use automerge::transaction::Transactable;

    use super::*;

    #[derive(Default)]
    struct Buffer(VecDeque<Vec<u8>>);
    impl Frames for Buffer {
        fn send(&mut self, bytes: &[u8]) -> Result<()> {
            ensure!(bytes.len() <= MAX_FRAME, "large frame");
            self.0.push_back(bytes.to_vec());
            Ok(())
        }
        fn receive(&mut self) -> Result<Vec<u8>> {
            self.0.pop_front().context("missing frame")
        }
    }
    // Use nonblocking sends and timed receives so a protocol mismatch cannot hang CI.
    struct Pipe(Sender<Vec<u8>>, Receiver<Vec<u8>>);
    impl Frames for Pipe {
        fn send(&mut self, bytes: &[u8]) -> Result<()> {
            ensure!(bytes.len() <= MAX_FRAME, "large frame");
            self.0.send(bytes.to_vec())?;
            Ok(())
        }
        fn receive(&mut self) -> Result<Vec<u8>> {
            Ok(self.1.recv_timeout(Duration::from_secs(10))?)
        }
    }

    pub(in crate::sync) fn paired(a: &Docs, b: &Docs) -> Result<(Docs, Docs, bool)> {
        let (tx, rx) = channel();
        let (tx2, rx2) = channel();
        let ((left, more), (right, other_more)) = std::thread::scope(|s| -> Result<_> {
            let child = s.spawn(|| exchange_frames(&mut Pipe(tx, rx2), true, a, 1));
            let peer = exchange_frames(&mut Pipe(tx2, rx), false, b, 2)?;
            Ok((
                child
                    .join()
                    .map_err(|_panic| anyhow::anyhow!("peer failed"))??,
                peer,
            ))
        })?;
        ensure!(more == other_more, "peers disagree on progress");
        Ok((left, right, more))
    }

    fn round(a: &mut Docs, b: &mut Docs) -> Result<(usize, usize, bool)> {
        let (left, right, more) = paired(a, b)?;
        let counts = (left.len(), right.len(), more);
        a.extend(left);
        b.extend(right);
        Ok(counts)
    }

    fn document(id: DraftId, text: &str) -> Result<Vec<u8>> {
        let mut doc = Automerge::new();
        let mut tx = doc.transaction();
        tx.put(ROOT, "id", id.to_string())?;
        let body = tx.put_object(ROOT, "body", ObjType::Text)?;
        tx.splice_text(body, 0, 0, text)?;
        tx.put(ROOT, "flagged", false)?;
        tx.put(ROOT, "archived", false)?;
        tx.put_object(ROOT, "tags", ObjType::Map)?;
        let position = tx.put_object(ROOT, "position", ObjType::Map)?;
        tx.put(position, "state", "live")?;
        tx.commit();
        Ok(doc.save())
    }

    fn library(count: usize) -> Result<Docs> {
        let mut docs = Docs::new();
        for i in 0..count {
            let id = DraftId::default();
            let text = format!(
                "Project notes {i}\nCheck measurements and follow up with the installer on Friday."
            );
            docs.insert(id, document(id, &text)?);
        }
        Ok(docs)
    }

    #[test]
    fn offline_peers_exchange_incrementally_across_restarts() {
        let mut a = library(ROUND_DOCS + 7).expect("laptop");
        let mut b = library(2).expect("desktop");
        let mut c = library(3).expect("tablet");
        assert_eq!(round(&mut a, &mut b).expect("first"), (2, ROUND_DOCS, true));
        assert_eq!(
            round(&mut b, &mut c).expect("second"),
            (3, ROUND_DOCS, true)
        );
        // A draft added offline can fit alongside the seven unsent drafts.
        a.extend(library(1).expect("new"));
        assert_eq!(round(&mut a, &mut b).expect("resume"), (3, 8, false));
        assert_eq!(round(&mut a, &mut c).expect("catch up"), (0, 10, false));
        assert_eq!(
            round(&mut b, &mut c).expect("duplicate retry"),
            (0, 0, false)
        );
        assert!(a == b && b == c);
    }

    #[test]
    fn matching_buckets_only_send_the_summary() {
        let docs = library(30).expect("drafts");
        let mut buffer = Buffer::default();
        let hashes = summary(&manifest(&docs).expect("manifest"));
        buffer.send(hashes.as_flattened()).expect("peer");
        let (updates, more) = exchange_frames(&mut buffer, false, &docs, 1).expect("equal");
        assert!(updates.is_empty() && !more);
        assert_eq!(buffer.0.len(), 1);
        assert_eq!(buffer.0[0].len(), 8192);
        buffer.0[0][0] ^= 1;
        send_manifest(&mut buffer, &Manifest::new(), 42).expect("inconsistent");
        assert!(exchange_frames(&mut buffer, false, &docs, 1).is_err());
    }

    #[test]
    fn empty_and_same_length_edits() {
        assert_eq!(
            round(&mut Docs::new(), &mut Docs::new()).expect("empty"),
            (0, 0, false)
        );
        let id = DraftId::default();
        let a = Docs::from([(id, b"first".to_vec())]);
        let b = Docs::from([(id, b"other".to_vec())]);
        let left = manifest(&a).expect("left");
        let right = manifest(&b).expect("right");
        let (plan, pending) = batches(&left, &right, 0);
        assert_eq!(plan.len(), 1);
        assert!(!pending);
    }

    #[test]
    fn page_boundaries_are_strict() {
        let mut entries = Manifest::new();
        for _ in 0..=PAGE {
            entries.insert(
                DraftId::default(),
                Entry {
                    len: 1,
                    hash: [0; 32],
                },
            );
        }
        let mut buffer = Buffer::default();
        send_manifest(&mut buffer, &entries, 847).expect("encode");
        assert_eq!(buffer.0.len(), 2);
        let pages = buffer.0.clone();
        let (decoded, seed) = receive_manifest(&mut buffer).expect("two pages");
        assert!(entries == decoded);
        assert_eq!(seed, 847);
        for bad in [0, 4, 8, HEADER] {
            buffer.0.clone_from(&pages);
            buffer.0[1][bad] = b'x';
            assert!(receive_manifest(&mut buffer).is_err());
        }
        buffer.0.clone_from(&pages);
        let first = pages[0][HEADER..HEADER + RECORD].to_vec();
        buffer.0[1][HEADER..].copy_from_slice(&first);
        assert!(receive_manifest(&mut buffer).is_err());
        buffer.0 = pages;
        buffer.0.pop_back();
        assert!(receive_manifest(&mut buffer).is_err());
    }

    fn fragmented_document() -> Docs {
        let mut doc = Automerge::new();
        let id = DraftId::default();
        let mut payload = vec![0; MAX_FRAME + 20];
        getrandom::fill(&mut payload).expect("incompressible fixture");
        let mut tx = doc.transaction();
        tx.put(ROOT, "id", id.to_string()).expect("id");
        tx.put(ROOT, "bytes", payload).expect("bytes");
        tx.commit();
        Docs::from([(id, doc.save())])
    }

    #[test]
    fn interrupted_round_discards_earlier_batches_then_retries_cleanly() -> Result<()> {
        let mut docs = library(1)?;
        docs.extend(fragmented_document());
        let empty = Docs::new();
        // Record the sender's real summary, manifest, small draft and two fragments.
        let mut sender = Buffer::default();
        sender.send(summary(&Manifest::new()).as_flattened())?;
        send_manifest(&mut sender, &Manifest::new(), 0)?;
        let (incoming, pending) = exchange_frames(&mut sender, true, &docs, 0)?;
        ensure!(incoming.is_empty() && !pending && sender.0.len() == 5);
        for cut in 0..sender.0.len() {
            let (tx, rx) = channel();
            let (reply, _replies) = channel();
            for frame in sender.0.iter().take(cut) {
                tx.send(frame.clone())?;
            }
            drop(tx);
            ensure!(exchange_frames(&mut Pipe(reply, rx), false, &empty, 0).is_err());
        }
        let mut receiver = empty;
        ensure!(round(&mut docs, &mut receiver)? == (0, 2, false));
        ensure!(receiver == docs);
        ensure!(round(&mut docs, &mut receiver)? == (0, 0, false));
        Ok(())
    }

    #[test]
    fn frame_fragmentation_and_corruption() {
        let docs = fragmented_document();
        let id = *docs.keys().next().expect("one document");
        let entries = manifest(&docs).expect("manifest");
        let (batches, more) = batches(&entries, &Manifest::new(), 0);
        assert!(!more);
        let mut buffer = Buffer::default();
        let batch = &batches[0];
        send_batch(&mut buffer, batch, &docs).expect("send");
        assert_eq!(buffer.0.len(), 2);
        let original = buffer.0.clone();
        let mut incoming = Docs::new();
        receive_batch(&mut buffer, batch, &mut incoming).expect("reassemble");
        assert_eq!(incoming, docs);
        for index in 0..2 {
            let mut pages = original.clone();
            pages[index].pop();
            assert!(receive_batch(&mut Buffer(pages), batch, &mut Docs::new()).is_err());
        }
        buffer.0 = original;
        buffer.0[1][0] ^= 1;
        assert!(receive_batch(&mut buffer, batch, &mut Docs::new()).is_err());
        let mut swapped = batch.clone();
        swapped[0].0 = DraftId::default();
        assert!(unpack(&swapped, &docs[&id], &mut Docs::new()).is_err());
        assert!(unpack(batch, &[], &mut Docs::new()).is_err());
        let invalid = vec![(
            id,
            Entry {
                len: 1,
                hash: Sha256::digest([1]).into(),
            },
        )];
        assert!(unpack(&invalid, &[1], &mut Docs::new()).is_err());
    }

    #[test]
    fn ordinary_updates_fit_while_large_docs_are_pending() {
        let mut entries = Manifest::new();
        let small = DraftId::default();
        entries.insert(
            small,
            Entry {
                len: 1,
                hash: [0; 32],
            },
        );
        for len in [MAX_DOCUMENT, MAX_DOCUMENT, MAX_DOCUMENT + 1] {
            entries.insert(DraftId::default(), Entry { len, hash: [0; 32] });
        }
        for seed in 0..4 {
            let (plan, more) = batches(&entries, &Manifest::new(), seed);
            assert!(more);
            assert_eq!(plan.len(), 2);
            assert_eq!(plan[0][0].0, small);
            assert_eq!(plan[1][0].1.len, MAX_DOCUMENT);
        }
        assert!(validate(small, 0).is_err());
        assert!(batches(&entries, &entries, 0).0.is_empty());
    }

    #[test]
    #[ignore = "large in-memory Automerge workload, run with --ignored --nocapture"]
    fn large_library_round() {
        let now = std::time::Instant::now();
        let mut a = library(100_000).expect("sample library");
        let setup = now.elapsed();
        let mut b = a.clone();
        b.extend(library(42).expect("offline additions"));
        let start = std::time::Instant::now();
        let received = round(&mut a, &mut b).expect("receive");
        let elapsed = start.elapsed();
        assert_eq!(received, (42, 0, false));
        let start = std::time::Instant::now();
        assert_eq!(round(&mut a, &mut b).expect("replay"), (0, 0, false));
        eprintln!(
            "100k drafts, seed {setup:?}, receive 42 {elapsed:?}, unchanged replay {:?}",
            start.elapsed()
        );

        // Diverge in both directions across multiple manifest pages. Each side
        // commits a different prefix before the connection disappears.
        let shared = a.len();
        let (offline_a, offline_b) = (ROUND_DOCS + 7, ROUND_DOCS + 9);
        a.extend(library(offline_a).expect("offline A"));
        b.extend(library(offline_b).expect("offline B"));
        let (to_a, to_b, more) = paired(&a, &b).expect("interrupted");
        assert!(more && to_a.len() == ROUND_DOCS && to_b.len() == ROUND_DOCS);
        let (saved_a, saved_b) = (37, 101);
        a.extend(to_a.into_iter().take(saved_a));
        b.extend(to_b.into_iter().take(saved_b));
        // Reversing the initiator changes both rotation seeds. New drafts
        // created during the interruption must also arrive exactly once.
        a.extend(library(2).expect("during outage"));
        assert_eq!(
            round(&mut b, &mut a).expect("resume"),
            (offline_a + 2 - saved_b, offline_b - saved_a, false)
        );
        assert_eq!(a.len(), shared + offline_a + offline_b + 2);
        assert!(a.iter().eq(&b));
        assert_eq!(round(&mut a, &mut b).expect("lost ack"), (0, 0, false));
    }
}
