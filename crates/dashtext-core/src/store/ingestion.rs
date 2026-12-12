//! Write-only capture clients. The database never needs the bearer secret.
use super::*;

pub struct CaptureClient {
    pub id: i64,
    pub label: String,
    pub last_seen: Option<Timestamp>,
    pub captures: i64,
}

pub struct CaptureEvent {
    pub client: String,
    pub received_at: Timestamp,
    pub draft_id: String,
}

pub struct Submission {
    pub content: String,
    pub source: Option<String>,
    pub source_url: Option<String>,
    pub created_at: Option<Timestamp>,
    pub tags: String,
    pub flagged: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Receipt {
    Created(DraftId),
    Duplicate(DraftId),
    Conflict,
    Unauthorized,
    Limited,
}

impl Store {
    pub fn add_client(&self, label: &str, digest: &[u8; 32]) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO capture_clients (label,digest) VALUES (?1,?2)",
            params![label, digest],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn revoke_client(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM capture_clients WHERE id=?1", [id])?
            == 1)
    }

    pub fn capture_clients(&self) -> Result<Vec<CaptureClient>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id,label,last_seen,captures FROM capture_clients ORDER BY id")?;
        Ok(stmt
            .query_map([], |row| {
                Ok(CaptureClient {
                    id: row.get(0)?,
                    label: row.get(1)?,
                    last_seen: row.get::<_, Option<i64>>(2)?.map(Timestamp::from_millis),
                    captures: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn recent_captures(&self) -> Result<Vec<CaptureEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT label,received_at,draft_id FROM capture_receipts
             JOIN capture_clients ON capture_clients.id=capture_receipts.client
             ORDER BY received_at DESC, draft_id DESC LIMIT 25",
        )?;
        Ok(stmt
            .query_map([], |row| {
                Ok(CaptureEvent {
                    client: row.get(0)?,
                    received_at: Timestamp::from_millis(row.get(1)?),
                    draft_id: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn recognizes_client(&self, digest: &[u8; 32]) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM capture_clients WHERE digest=?1)",
            [digest],
            |r| r.get(0),
        )?)
    }

    /// Recheck authorization within the write transaction. Retrying the same
    /// input must never replace newer edits, even after the server restarts.
    pub fn submit(
        &self,
        digest: &[u8; 32],
        submission: Submission,
        key: Option<&[u8; 32]>,
        fingerprint: &[u8; 32],
    ) -> Result<Receipt> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let Some((client, label)) = tx
            .query_row(
                "SELECT id,label FROM capture_clients WHERE digest=?1",
                [digest],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        else {
            return Ok(Receipt::Unauthorized);
        };
        if let Some(key) = key {
            let previous = tx.query_row(
                "SELECT draft_id, fingerprint=?3 FROM capture_receipts WHERE client=?1 AND key_hash=?2",
                params![client, key, fingerprint],
                |r| Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?))
            ).optional()?;
            if let Some((id, matches)) = previous {
                if !matches {
                    return Ok(Receipt::Conflict);
                }
                let id = id
                    .parse()
                    .map_err(|e| StoreError::Corrupt(format!("{e}")))?;
                return Ok(Receipt::Duplicate(id));
            }
        }
        let now = Timestamp::now();
        let recent: i64 = tx.query_row(
            "SELECT count(*) FROM capture_receipts WHERE client=?1 AND received_at>?2",
            params![client, now.as_millis() - 60_000],
            |r| r.get(0),
        )?;
        if recent >= 60 {
            return Ok(Receipt::Limited);
        }
        let draft = Draft {
            id: DraftId::new(),
            content: submission.content,
            folder: Folder::Inbox,
            flagged: submission.flagged,
            tags: Vec::new(),
            created_at: submission.created_at.unwrap_or(now),
            modified_at: now,
            accessed_at: now,
            trashed_at: None,
            source: Some(submission.source.unwrap_or(label)),
            source_url: submission.source_url,
        };
        self.insert(&draft)?;
        self.replace_tags(draft.id, &submission.tags)?;
        tx.execute(
            "INSERT INTO capture_receipts(client, draft_id, received_at, key_hash, fingerprint)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![
                client,
                draft.id.to_string(),
                now.as_millis(),
                key,
                key.map(|_| fingerprint)
            ],
        )?;
        tx.execute(
            "UPDATE capture_clients SET last_seen=?1,captures=captures+1 WHERE id=?2",
            params![now.as_millis(), client],
        )?;
        tx.commit()?;
        Ok(Receipt::Created(draft.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn payload() -> Submission {
        Submission {
            content: "from a client".into(),
            source: None,
            source_url: None,
            created_at: None,
            tags: "work, travel".into(),
            flagged: true,
        }
    }
    #[test]
    fn retries_are_token_scoped_and_never_revert_the_draft() {
        let store = Store::open_in_memory().expect("open");
        let first = store.add_client("Browser", &[1; 32]).expect("add");
        store.add_client("Email", &[2; 32]).expect("add");
        let submit = |token, hash| {
            store
                .submit(&[token; 32], payload(), Some(&[0; 32]), &[hash; 32])
                .expect("submit")
        };
        assert_eq!(submit(3, 1), Receipt::Unauthorized);
        let receipt = submit(1, 1);
        let captures = store.recent_captures().expect("capture log");
        assert_eq!(captures.len(), 1);
        let id = captures
            .first()
            .expect("one capture")
            .draft_id
            .parse()
            .expect("valid draft ID");
        assert_eq!(receipt, Receipt::Created(id));
        let draft = store.existing_draft(id).expect("load");
        assert!(draft.has_tag("travel") && draft.is_flagged());
        assert_eq!(draft.source(), Some("Browser"));
        assert!(crate::SearchQuery::parse("source:browser tag:work").matches_draft(&draft, ""));
        assert!(!crate::SearchQuery::parse("-source:browser").matches_draft(&draft, ""));
        store.update_content(id, "edited").expect("save");
        assert_eq!(submit(1, 1), Receipt::Duplicate(id));
        assert_eq!(submit(1, 2), Receipt::Conflict);
        assert!(matches!(submit(2, 1), Receipt::Created(_)));
        assert!(store.revoke_client(first).expect("revoke"));
        assert_eq!(submit(1, 1), Receipt::Unauthorized);
        assert_eq!(store.existing_draft(id).expect("kept").content(), "edited");
        assert_eq!(store.capture_clients().expect("clients").len(), 1);
    }
    #[test]
    fn limits_each_client_independently() {
        let store = Store::open_in_memory().expect("open");
        for id in [1, 2] {
            store.add_client("test", &[id; 32]).expect("add");
        }
        let send = |id| {
            store
                .submit(&[id; 32], payload(), None, &[0; 32])
                .expect("submit")
        };
        for _ in 0..60 {
            assert!(matches!(send(1), Receipt::Created(_)));
        }
        assert_eq!(send(1), Receipt::Limited);
        assert!(matches!(send(2), Receipt::Created(_)));
        store
            .conn
            .execute("UPDATE capture_receipts SET received_at=0", [])
            .expect("expire");
        assert!(matches!(send(1), Receipt::Created(_)));
    }
}
