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

const MAGIC: &[u8] = b"DTX1";
const MAX_DOCS: usize = 20_000;
const MAX_TRANSFER: usize = 64 * 1024 * 1024;
// Canonical UUID, big-endian u32 byte count, SHA-256 of serialized bytes.
const RECORD: usize = 36 + 4 + 32;

type Docs = BTreeMap<DraftId, Vec<u8>>;
type Manifest = BTreeMap<DraftId, Entry>;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Entry {
    len: usize,
    hash: [u8; 32],
}

fn validate(id: DraftId, len: usize) -> Result<()> {
    ensure!(!id.as_uuid().is_nil(), "invalid draft UUID");
    ensure!((1..=MAX_FRAME).contains(&len), "invalid document size");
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

fn encode(entries: &Manifest) -> Result<Vec<u8>> {
    let mut frame = MAGIC.to_vec();
    for (id, entry) in entries {
        frame.extend_from_slice(id.to_string().as_bytes());
        frame.extend_from_slice(&u32::try_from(entry.len)?.to_be_bytes());
        frame.extend_from_slice(&entry.hash);
    }
    Ok(frame)
}

fn decode(frame: &[u8]) -> Result<Manifest> {
    let bytes = frame.strip_prefix(MAGIC).context("invalid sync manifest")?;
    ensure!(
        bytes.len().is_multiple_of(RECORD) && bytes.len() <= MAX_DOCS * RECORD,
        "invalid manifest size"
    );
    let mut entries = Manifest::new();
    for record in bytes.chunks_exact(RECORD) {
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
    Ok(entries)
}

type Batch = Vec<(DraftId, Entry)>;

fn batches(source: &Manifest, destination: &Manifest) -> Result<Vec<Batch>> {
    let mut result = Vec::new();
    let mut batch = Batch::new();
    let mut size = 0;
    let mut remaining = MAX_TRANSFER;
    for (&id, &entry) in source {
        if destination.get(&id) == Some(&entry) {
            continue;
        }
        remaining = remaining
            .checked_sub(entry.len)
            .context("sync transfer too large")?;
        if size + entry.len > MAX_FRAME {
            result.push(std::mem::take(&mut batch));
            size = 0;
        }
        size += entry.len;
        batch.push((id, entry));
    }
    if !batch.is_empty() {
        result.push(batch);
    }
    Ok(result)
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

pub(super) fn exchange(session: &mut Session, initiator: bool, docs: &Docs) -> Result<Docs> {
    let local = manifest(docs)?;
    let frame = encode(&local)?;
    if initiator {
        session.send(&frame)?;
    }
    let remote = decode(&session.receive()?)?;
    let outbound = batches(&local, &remote)?;
    let inbound = batches(&remote, &local)?;
    if !initiator {
        session.send(&frame)?;
    }

    let mut incoming = Docs::new();
    for sending in [initiator, !initiator] {
        if sending {
            for batch in &outbound {
                let mut bytes = Vec::new();
                for (id, _) in batch {
                    bytes.extend_from_slice(docs.get(id).context("missing local draft")?);
                }
                session.send(&bytes)?;
            }
        } else {
            for batch in &inbound {
                unpack(batch, &session.receive()?, &mut incoming)?;
            }
        }
    }
    Ok(incoming)
}

#[cfg(test)]
mod tests {
    use automerge::transaction::Transactable;

    use super::*;

    fn document(id: DraftId, text: &str) -> Result<Vec<u8>> {
        let mut doc = Automerge::new();
        let mut tx = doc.transaction();
        tx.put(ROOT, "id", id.to_string())?;
        tx.put(ROOT, "text", text)?;
        tx.commit();
        Ok(doc.save())
    }

    #[test]
    #[allow(
        clippy::panic_in_result_fn,
        reason = "test assertions with fallible fixture setup"
    )]
    fn empty_and_incremental() -> Result<()> {
        let empty = decode(&encode(&manifest(&Docs::new())?)?)?;
        assert!(batches(&empty, &empty)?.is_empty());
        let shared = DraftId::default();
        let changed = DraftId::default();
        let new = DraftId::default();
        let a = Docs::from([
            (shared, document(shared, "same")?),
            (changed, document(changed, "left")?),
        ]);
        let mut b = a.clone();
        b.insert(changed, document(changed, "right")?);
        b.insert(new, document(new, "new")?);
        let left = manifest(&a)?;
        let right = decode(&encode(&manifest(&b)?)?)?;
        assert!(batches(&right, &right)?.is_empty());
        assert_eq!(
            batches(&left, &right)?
                .into_iter()
                .flatten()
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
            [changed]
        );
        let mut received = Docs::new();
        for batch in batches(&right, &left)? {
            let bytes = batch
                .iter()
                .flat_map(|(id, _)| b[id].iter().copied())
                .collect::<Vec<_>>();
            unpack(&batch, &bytes, &mut received)?;
        }
        b.remove(&shared);
        assert_eq!(received, b);
        Ok(())
    }

    #[test]
    #[allow(
        clippy::panic_in_result_fn,
        reason = "test assertions with fallible fixture setup"
    )]
    fn malformed_manifest_and_payloads() -> Result<()> {
        let id = DraftId::default();
        let docs = Docs::from([(id, document(id, "draft")?)]);
        let entries = manifest(&docs)?;
        let mut wire = encode(&entries)?;
        assert!(decode(&wire[1..]).is_err());
        wire.extend_from_within(MAGIC.len()..);
        assert!(decode(&wire).is_err());
        wire.truncate(MAGIC.len() + RECORD);
        wire[MAGIC.len()] = b'x';
        assert!(decode(&wire).is_err());

        let batch = batches(&entries, &Manifest::new())?
            .pop()
            .context("missing batch")?;
        let mut swapped = batch.clone();
        swapped[0].0 = DraftId::default();
        assert!(unpack(&swapped, &docs[&id], &mut Docs::new()).is_err());
        let mut bytes = docs[&id].clone();
        bytes.push(1);
        assert!(unpack(&batch, &bytes, &mut Docs::new()).is_err());
        bytes.pop();
        bytes[0] ^= 1;
        assert!(unpack(&batch, &bytes, &mut Docs::new()).is_err());
        assert!(unpack(&batch, &[], &mut Docs::new()).is_err());
        let bad = manifest(&Docs::from([(id, vec![1])]))?;
        let invalid = batches(&bad, &Manifest::new())?
            .pop()
            .context("missing batch")?;
        assert!(unpack(&invalid, &[1], &mut Docs::new()).is_err());
        Ok(())
    }

    #[test]
    #[allow(
        clippy::panic_in_result_fn,
        reason = "test assertions with fallible fixture setup"
    )]
    fn limits_before_transfer() -> Result<()> {
        let id = DraftId::default();
        assert!(validate(id, 0).is_err());
        assert!(validate(id, MAX_FRAME + 1).is_err());
        let mut entries = Manifest::new();
        let full = Entry {
            len: MAX_FRAME,
            hash: [0; 32],
        };
        for _ in 0..MAX_TRANSFER / MAX_FRAME {
            entries.insert(DraftId::default(), full);
        }
        assert_eq!(batches(&entries, &Manifest::new())?.len(), entries.len());
        entries.insert(id, full);
        assert!(batches(&entries, &Manifest::new()).is_err());
        Ok(())
    }
}
