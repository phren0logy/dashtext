//! An executable model for one synthetic draft. All databases are temporary.
mod library;

use std::collections::BTreeSet;

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use automerge::ActorId;
use automerge::AutoCommit;
use automerge::Change;
use automerge::ChangeHash;
use automerge::ObjId;
use automerge::ObjType;
use automerge::ROOT;
use automerge::ReadDoc;
use automerge::transaction::Transactable;
use rusqlite::Connection;
use rusqlite::TransactionBehavior;
use rusqlite::params;
use tempfile::TempDir;

fn object(doc: &AutoCommit, key: &str) -> Result<ObjId> {
    Ok(doc.get(ROOT, key)?.context("missing draft field")?.1)
}

// Every edit explicitly records that it observed a live draft. A fresh map
// prevents Automerge from treating repeated writes of "live" as no-ops.
fn mark(doc: &mut AutoCommit, trashed: bool) -> Result<()> {
    let id = doc.put_object(ROOT, "position", ObjType::Map)?;
    doc.put(id, "trashed", trashed)?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct View {
    text: String,
    tags: BTreeSet<String>,
    folder: &'static str,
}

fn project(doc: &AutoCommit) -> Result<View> {
    let mut positions = BTreeSet::new();
    for (_, id) in doc.get_all(ROOT, "position")? {
        let (value, _) = doc.get(id, "trashed")?.context("missing position")?;
        positions.insert(value.as_bool().context("invalid position")?);
    }
    let folder = match positions.len() {
        0 => anyhow::bail!("missing position"),
        1 if positions.contains(&true) => "trash",
        1 => "inbox",
        _ => "review",
    };
    Ok(View {
        text: doc.text(object(doc, "body")?)?,
        tags: doc.keys(object(doc, "tags")?).collect(),
        folder,
    })
}

struct Peer {
    dir: TempDir,
    actor: u8,
}

impl Peer {
    fn new(actor: u8, init: impl FnOnce(&Self) -> Result<()>) -> Result<Self> {
        let peer = Self {
            dir: tempfile::tempdir()?,
            actor,
        };
        init(&peer)?;
        peer.open()?.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE log (hash BLOB PRIMARY KEY, bytes BLOB NOT NULL) STRICT;
             CREATE TABLE draft (id INTEGER PRIMARY KEY, body TEXT, folder TEXT) STRICT;",
        )?;
        Ok(peer)
    }

    fn open(&self) -> Result<Connection> {
        let db = Connection::open(self.dir.path().join("pilot.db"))?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "foreign_keys", "ON")?;
        Ok(db)
    }

    // Rebuild on every access to exercise restart and incomplete delivery.
    fn load(&self, db: &Connection) -> Result<AutoCommit> {
        let mut doc = AutoCommit::new().with_actor(ActorId::from([self.actor; 16]));
        let mut query = db.prepare("SELECT hash, bytes FROM log ORDER BY rowid")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let change = Change::from_bytes(row.get(1)?)?;
            ensure!(
                change.hash().as_ref() == row.get::<_, Vec<u8>>(0)?,
                "journal hash mismatch"
            );
            doc.apply_changes([change])?;
        }
        Ok(doc)
    }

    // Use the same durable path for local changes and received deltas.
    fn publish(
        &self,
        prepare: impl FnOnce(&mut AutoCommit) -> Result<Vec<Change>>,
        materialize: impl FnOnce(&Connection, &AutoCommit) -> Result<()>,
    ) -> Result<()> {
        let mut db = self.open()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut doc = self.load(&tx)?;
        let changes = prepare(&mut doc)?;
        for change in changes {
            tx.execute(
                "INSERT INTO log VALUES (?, ?) ON CONFLICT(hash) DO NOTHING",
                params![change.hash().as_ref(), change.raw_bytes()],
            )?;
        }
        let view = project(&doc)?;
        tx.execute(
            "INSERT INTO draft VALUES (1, ?, ?) ON CONFLICT(id) DO UPDATE
             SET body=excluded.body, folder=excluded.folder",
            params![view.text, view.folder],
        )?;
        materialize(&tx, &doc)?;
        tx.commit()?;
        Ok(())
    }

    fn write(&self, mutate: impl FnOnce(&mut AutoCommit) -> Result<()>) -> Result<()> {
        self.publish(
            |doc| {
                mutate(doc)?;
                commit_change(doc)
            },
            |_, _| Ok(()),
        )
    }

    fn edit(&self, text: &str, tag: &str) -> Result<()> {
        self.write(|doc| {
            ensure!(project(doc)?.folder == "inbox", "resolve trash first");
            doc.update_text(&object(doc, "body")?, text)?;
            doc.put(object(doc, "tags")?, tag, true)?;
            mark(doc, false)
        })
    }

    fn receive(&self, changes: &[Change]) -> Result<()> {
        self.publish(
            |doc| {
                doc.apply_changes(changes.iter().cloned())?;
                Ok(changes.to_vec())
            },
            |_, _| Ok(()),
        )
    }

    fn read(&self) -> Result<AutoCommit> {
        self.load(&self.open()?)
    }

    fn view(&self) -> Result<View> {
        let db = self.open()?;
        let view = project(&self.load(&db)?)?;
        let cached: (String, String) =
            db.query_row("SELECT body, folder FROM draft WHERE id=1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        assert_eq!(cached, (view.text.clone(), view.folder.to_owned()));
        Ok(view)
    }
}

fn commit_change(doc: &mut AutoCommit) -> Result<Vec<Change>> {
    let hash = doc.commit().context("expected a change")?;
    Ok(vec![
        doc.get_change_by_hash(&hash).context("missing change")?,
    ])
}

fn pair() -> Result<(Peer, Peer, Vec<ChangeHash>)> {
    pair_with(|_| Ok(()), "Café", |_, _| Ok(()))
}

fn pair_with(
    init: impl Fn(&Peer) -> Result<()>,
    text: &str,
    metadata: impl FnOnce(&mut AutoCommit, ObjId) -> Result<()>,
) -> Result<(Peer, Peer, Vec<ChangeHash>)> {
    let a = Peer::new(1, &init)?;
    let b = Peer::new(2, init)?;
    a.write(|doc| {
        let body = doc.put_object(ROOT, "body", ObjType::Text)?;
        doc.splice_text(body, 0, 0, text)?;
        let tags = doc.put_object(ROOT, "tags", ObjType::Map)?;
        metadata(doc, tags)?;
        mark(doc, false)
    })?;
    b.receive(&a.read()?.get_changes(&[]))?;
    let heads = a.read()?.get_heads();
    Ok((a, b, heads))
}

#[test]
fn offline_edits_and_in_flight_changes_converge_after_restarts() -> Result<()> {
    let (a, b, base) = pair()?;
    a.edit("☕ Café", "home")?;
    b.edit("Café tomorrow", "travel")?;
    let first = a.read()?.get_changes(&base);
    let b_delta = b.read()?.get_changes(&base);
    let sent = a.read()?.get_heads();
    a.edit("☕ Café", "travel/food")?;
    let later = a.read()?.get_changes(&sent);
    b.receive(&later)?;
    assert_eq!(b.read()?.get_missing_deps(&[]), sent);
    assert_eq!(b.view()?.text, "Café tomorrow");
    b.receive(&first)?;
    a.receive(&b_delta)?;
    b.receive(&later)?;
    b.receive(&first)?;
    a.receive(&b_delta)?;
    assert_eq!(a.read()?.get_heads(), b.read()?.get_heads());
    assert!(b.read()?.get_missing_deps(&[]).is_empty());
    assert_eq!(a.view()?, b.view()?);
    assert_eq!(
        a.view()?,
        View {
            text: "☕ Café tomorrow".into(),
            tags: ["home", "travel", "travel/food"].map(String::from).into(),
            folder: "inbox",
        }
    );
    let n: i64 = b
        .open()?
        .query_row("SELECT count(*) FROM log", [], |r| r.get(0))?;
    assert_eq!(n, 4);
    Ok(())
}

#[test]
fn trash_and_an_unseen_edit_require_a_choice() -> Result<()> {
    for keep_trashed in [true, false] {
        let (a, b, base) = pair()?;
        a.write(|doc| mark(doc, true))?;
        b.edit("Café notes", "work")?;
        let deletion = a.read()?.get_changes(&base);
        a.receive(&b.read()?.get_changes(&base))?;
        b.receive(&deletion)?;
        assert_eq!(a.view()?, b.view()?);
        assert_eq!(a.view()?.folder, "review");
        assert_eq!(a.view()?.text, "Café notes");
        assert!(a.edit("accidental overwrite", "work").is_err());
        let conflict = b.read()?.get_heads();
        a.write(|doc| mark(doc, keep_trashed))?;
        b.receive(&a.read()?.get_changes(&conflict))?;
        b.receive(&deletion)?;
        assert_eq!(a.view()?, b.view()?);
        assert_eq!(
            b.view()?.folder,
            if keep_trashed { "trash" } else { "inbox" }
        );
        assert_eq!(b.view()?.text, "Café notes");
    }
    Ok(())
}

#[test]
fn failed_projection_rolls_back_receipt_and_allows_redelivery() -> Result<()> {
    let (a, b, base) = pair()?;
    a.edit("Café receipt", "expenses")?;
    let delta = a.read()?.get_changes(&base);
    b.open()?.execute_batch(
        "CREATE TRIGGER fail BEFORE UPDATE ON draft BEGIN SELECT RAISE(ABORT,'test error'); END;",
    )?;
    assert!(b.receive(&delta).is_err());
    assert_eq!(b.read()?.get_heads(), base);
    assert_eq!(b.view()?.text, "Café");
    b.open()?.execute_batch("DROP TRIGGER fail")?;
    b.receive(&delta)?;
    assert_eq!(b.view()?, a.view()?);
    Ok(())
}

#[test]
fn overlapping_replacements_keep_both_recoverable_versions() -> Result<()> {
    let (a, b, base) = pair()?;
    a.edit("Breakfast", "work")?;
    b.edit("Lunch", "home")?;
    let left = a.read()?.get_heads();
    let right = b.read()?.get_heads();
    let changes = a.read()?.get_changes(&base);
    a.receive(&b.read()?.get_changes(&base))?;
    b.receive(&changes)?;
    assert_eq!(a.view()?, b.view()?);
    // A converged string need not express either writer's intent. Recover
    // the original texts by causal version even after closing both stores.
    for peer in [a, b] {
        let doc = peer.read()?;
        let body = object(&doc, "body")?;
        assert_eq!(doc.text_at(&body, &left)?, "Breakfast");
        assert_eq!(doc.text_at(&body, &right)?, "Lunch");
    }
    Ok(())
}
