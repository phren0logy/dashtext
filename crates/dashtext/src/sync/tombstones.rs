//! Exchange retired IDs before either peer builds its live manifest.
use anyhow::Result;
use anyhow::ensure;
use dashtext_core::DraftId;
use sha2::Digest;
use sha2::Sha256;
use tailnet_sync::Session;

type Marker = (DraftId, [u8; 32]);
const PAGE: usize = 8192;
const RECORD: usize = 36 + 32;
const MAX: usize = 1_000_000;

fn encode(rows: &[Marker]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(rows.len() * RECORD);
    for (id, digest) in rows {
        buf.extend_from_slice(id.to_string().as_bytes());
        buf.extend_from_slice(digest);
    }
    buf
}

fn decode(buf: &[u8], rows: &mut Vec<Marker>, count: usize) -> Result<()> {
    ensure!(buf.len() == count * RECORD, "invalid deletion page");
    for record in buf.as_chunks::<RECORD>().0 {
        let (raw, digest) = record.split_at(36);
        let id: DraftId = std::str::from_utf8(raw)?.parse()?;
        ensure!(
            !id.as_uuid().is_nil()
                && id.to_string().as_bytes() == raw
                && rows.last().is_none_or(|r| r.0 < id),
            "invalid deletion order"
        );
        rows.push((id, digest.try_into()?));
    }
    Ok(())
}

fn header(rows: &[Marker]) -> Result<Vec<u8>> {
    ensure!(rows.len() <= MAX, "deletion limit");
    let mut hash = Sha256::new();
    for page in rows.chunks(PAGE) {
        hash.update(encode(page));
    }
    let mut buf = b"DEL2".to_vec();
    buf.extend_from_slice(&u32::try_from(rows.len())?.to_be_bytes());
    buf.extend_from_slice(&hash.finalize());
    Ok(buf)
}

fn send(session: &mut Session, rows: &[Marker]) -> Result<()> {
    for page in rows.chunks(PAGE) {
        session.send(&encode(page))?;
    }
    Ok(())
}

pub(super) fn exchange(
    session: &mut Session,
    first: bool,
    local: &[Marker],
) -> Result<Vec<Marker>> {
    let ours = header(local)?;
    if first {
        session.send(&ours)?;
    }
    let theirs = session.receive()?;
    ensure!(
        theirs.len() == 40 && theirs.starts_with(b"DEL2"),
        "invalid deletion header"
    );
    let count = usize::try_from(u32::from_be_bytes(theirs[4..8].try_into()?))?;
    ensure!(count <= MAX, "deletion limit");
    if !first {
        session.send(&ours)?;
    }
    if theirs == ours {
        return Ok(Vec::new());
    }
    if first {
        send(session, local)?;
    }
    let mut remote = Vec::new();
    while remote.len() < count {
        let size = PAGE.min(count - remote.len());
        decode(&session.receive()?, &mut remote, size)?;
    }
    ensure!(header(&remote)? == theirs, "invalid deletion digest");
    if !first {
        send(session, local)?;
    }
    remote.retain(|(id, digest)| {
        local
            .binary_search_by_key(id, |m| m.0)
            .map_or(true, |i| local[i].1 > *digest)
    });
    Ok(remote)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_pages() {
        let row = (
            "01923344-5566-7788-9911-aabbccddeeff"
                .parse()
                .expect("uuid"),
            [1; 32],
        );
        let page = encode(&[row]);
        let mut rows = Vec::new();
        decode(&page, &mut rows, 1).expect("valid");
        assert_eq!(rows, [row]);
        assert!(decode(&page, &mut rows, 1).is_err());
        assert!(decode(&page[..67], &mut Vec::new(), 1).is_err());
        assert!(decode(&[0; 68], &mut Vec::new(), 1).is_err());
        assert_ne!(
            header(&rows).expect("hash"),
            header(&[(row.0, [2; 32])]).expect("hash")
        );
    }
}
