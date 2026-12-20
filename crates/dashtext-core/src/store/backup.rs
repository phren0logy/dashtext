//! Use SQLite's online backup API to include committed WAL changes. Migrate,
//! sanitize and verify the copy before publishing a single self-contained file.
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;
use rusqlite::OpenFlags;
use rusqlite::backup::Backup;
use tempfile::NamedTempFile;

use super::BUSY_TIMEOUT;
use super::DRAFT_COLUMNS;
use super::Result;
use super::Store;
use super::StoreError;
use super::TAGS;
use super::draft_from_row;

#[derive(Debug, PartialEq, Eq)]
pub struct LibraryReport {
    drafts: usize,
    revisions: usize,
    workspaces: usize,
}

impl std::fmt::Display for LibraryReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} drafts including Trash, {} revisions, {} workspaces",
            self.drafts, self.revisions, self.workspaces
        )
    }
}

fn snapshot(source: &Path, destination: &Path) -> Result<Connection> {
    let input = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    input.busy_timeout(BUSY_TIMEOUT)?;
    let version: i64 = input.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 1 {
        return Err(StoreError::Corrupt(
            "not a versioned Dashtext library".into(),
        ));
    }
    let mut output = Connection::open(destination)?;
    output.pragma_update(None, "trusted_schema", "OFF")?;
    Backup::new(&input, &mut output)?.run_to_completion(256, Duration::from_millis(1), None)?;
    output.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(output)
}

fn copy(source: &Path, destination: &Path) -> Result<Store> {
    Store::init(snapshot(source, destination)?, None)
}

pub(super) fn before_migration(path: &Path, version: i64) -> Result<()> {
    let destination = path.with_file_name(format!(
        "library-before-v{version}-{}.db",
        uuid::Uuid::now_v7()
    ));
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = NamedTempFile::new_in(parent)?;
    let original = snapshot(path, temp.path())?;
    check_integrity(&original)?;
    drop(original);
    // Exercise migrations on a throwaway copy while preserving the original schema.
    Store::verify_library(temp.path())?;
    publish(temp, &destination, parent)
}

fn publish(temp: NamedTempFile, destination: &Path, parent: &Path) -> Result<()> {
    temp.as_file().sync_all()?;
    temp.persist_noclobber(destination)
        .map_err(io::Error::from)?;
    #[cfg(unix)]
    fs::File::open(parent)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = parent;
    Ok(())
}

fn check_integrity(conn: &Connection) -> Result<()> {
    let status: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if status != "ok" {
        return Err(StoreError::Corrupt(status));
    }
    if conn.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(StoreError::Corrupt("broken library references".into()));
    }
    Ok(())
}

impl Store {
    /// Preview only active drafts from a verified copy. Leave the original
    /// backup and any open live database untouched.
    pub fn recovery_drafts(source: &Path) -> Result<(LibraryReport, Vec<crate::ImportDraft>)> {
        let temporary = NamedTempFile::new()?;
        let store = copy(source, temporary.path())?;
        let report = store.validate()?;
        let drafts = store
            .drafts(crate::Scope::All, crate::Sort::default())?
            .into_iter()
            .map(|draft| crate::ImportDraft {
                draft,
                plain: false,
            })
            .collect();
        Ok((report, drafts))
    }

    /// Check the source and test migrations without changing the original file.
    pub fn verify_library(source: &Path) -> Result<LibraryReport> {
        let temporary = NamedTempFile::new()?;
        let store = copy(source, temporary.path())?;
        store.validate()
    }

    /// Copy into a new file, never replacing another library or an existing backup.
    /// Restoring uses this same path to avoid ever reactivating revoked clients.
    pub fn backup_library(source: &Path, destination: &Path) -> Result<LibraryReport> {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut name = destination.as_os_str().to_owned();
            name.push(suffix);
            if fs::symlink_metadata(&name).is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "choose a new path without existing database files",
                )
                .into());
            }
        }
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let temp = NamedTempFile::new_in(parent)?;
        let store = copy(source, temp.path())?;
        let report = store.validate()?;
        store.conn.pragma_update(None, "secure_delete", "ON")?;
        store.conn.execute("DELETE FROM capture_clients", [])?;
        store.remove_setting("editor.active")?;
        store.conn.execute_batch("VACUUM")?;
        if store.validate()? != report {
            return Err(StoreError::Corrupt(
                "unexpected change while preparing backup".into(),
            ));
        }
        drop(store);
        publish(temp, destination, parent)?;
        Ok(report)
    }

    /// Restore after the caller has quiesced sync and saved a safety snapshot.
    /// Keep existing file handles valid, including those of the share extension.
    pub fn restore_library(source: &Path, destination: &Path) -> Result<LibraryReport> {
        if !destination.try_exists()? {
            return Self::backup_library(source, destination);
        }
        // Verify, migrate and strip client access on a private copy before
        // acquiring a write lock on the live library.
        let stage = tempfile::tempdir()?;
        let prepared = stage.path().join("verified.db");
        let report = Self::backup_library(source, &prepared)?;
        let input = Connection::open_with_flags(prepared, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut live = Connection::open_with_flags(destination, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        live.busy_timeout(BUSY_TIMEOUT)?;
        // One SQLite transaction. Dropping an unfinished backup rolls back the
        // write on contention instead of retrying forever on the library queue.
        if Backup::new(&input, &mut live)?.step(-1)? != rusqlite::backup::StepResult::Done {
            return Err(StoreError::InvalidOperation(
                "Library busy. Retry the restore.",
            ));
        }
        Ok(report)
    }

    fn validate(&self) -> Result<LibraryReport> {
        check_integrity(&self.conn)?;
        if self.conn.table_exists(None, "draft_tombstones")? {
            self.validate_tombstones()?;
        }
        let mut drafts = 0;
        let mut query = self
            .conn
            .prepare(&format!("SELECT {DRAFT_COLUMNS}, {TAGS} FROM drafts"))?;
        for row in query.query_map([], draft_from_row)? {
            row??;
            drafts += 1;
        }
        // SQLite accepts invalid UTF-8 in TEXT columns. Settings include unsaved
        // Quick Capture text. Borrow the strings just as we do for history.
        let mut settings = self.conn.prepare("SELECT key, value FROM settings")?;
        let mut rows = settings.query([])?;
        while let Some(row) = rows.next()? {
            for index in [0, 1] {
                row.get_ref(index)?
                    .as_str()
                    .map_err(|error| StoreError::Corrupt(format!("setting: {error}")))?;
            }
        }
        let mut revisions = 0;
        let mut history = self
            .conn
            .prepare("SELECT revision, content FROM revisions")?;
        let mut rows = history.query([])?;
        while let Some(row) = rows.next()? {
            let revision: i64 = row.get(0)?;
            row.get_ref(1)?
                .as_str()
                .map_err(|error| StoreError::Corrupt(format!("revision {revision}: {error}")))?;
            revisions += 1;
        }
        let workspaces = self.workspaces()?.len();
        if self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces WHERE NOT json_valid(view))",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(StoreError::Corrupt("invalid workspace JSON".into()));
        }
        Ok(LibraryReport {
            drafts,
            revisions,
            workspaces,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Folder;
    use crate::store::MIGRATIONS;

    #[test]
    fn recovery_can_copy_a_locally_trashed_draft_without_restoring_or_overwriting_it() {
        let dir = tempfile::tempdir().expect("directory");
        let file = dir.path().join("library.db");
        let store = Store::open(&file).expect("library");
        let draft = store
            .create_draft("recover", Folder::Inbox, false)
            .expect("draft");
        let (_, drafts) = Store::recovery_drafts(&file).expect("read");
        store.move_to(draft.id(), Folder::Trash).expect("trash");
        assert_eq!(
            store.preview_import(&drafts).expect("preview").conflicts,
            [draft.id()]
        );
        assert_eq!(
            store
                .import_with_policy(&drafts, crate::ConflictPolicy::KeepBoth)
                .expect("recover"),
            1
        );
        assert_eq!(
            store.existing_draft(draft.id()).expect("original").folder(),
            Folder::Trash
        );
        assert_eq!(store.preview_import(&drafts).expect("repeat").duplicates, 1);
    }

    #[test]
    fn recovery_keeps_the_live_version_and_excludes_trash() {
        let dir = tempfile::tempdir().expect("directory");
        let file = dir.path().join("library.db");
        let backup = dir.path().join("backup.db");
        let store = Store::open(&file).expect("library");
        let original = store
            .create_tagged("before", Folder::Inbox, true, "trip")
            .expect("original");
        store
            .create_draft("gone", Folder::Trash, false)
            .expect("trash");
        Store::backup_library(&file, &backup).expect("backup");
        store
            .update_content(original.id(), "after")
            .expect("update");
        let (report, drafts) = Store::recovery_drafts(&backup).expect("preview");
        assert_eq!(report.drafts, 2);
        assert_eq!(drafts.len(), 1);
        assert_eq!(
            store.preview_import(&drafts).expect("preview").conflicts,
            [original.id()]
        );
        assert_eq!(
            store
                .import_with_policy(&drafts, crate::ConflictPolicy::KeepBoth)
                .expect("recover"),
            1
        );
        assert_eq!(
            store.existing_draft(original.id()).expect("live").content(),
            "after"
        );
        assert_eq!(store.preview_import(&drafts).expect("again").duplicates, 1);
        assert_eq!(
            store
                .drafts(crate::Scope::Inbox, crate::Sort::default())
                .expect("list")
                .iter()
                .filter(|d| d.has_tag("trip"))
                .count(),
            2
        );
    }

    #[test]
    fn live_backup_preserves_history_and_settings_but_never_reinstates_access() {
        let dir = tempfile::tempdir().expect("dir");
        let src = dir.path().join("live.db");
        let dst = dir.path().join("backup.db");
        let store = Store::open(&src).expect("open");
        let draft = store
            .create_tagged("first", Folder::Archive, true, "work")
            .expect("draft");
        store.update_content(draft.id(), "edited").expect("edit");
        store.add_client("client", &[9; 32]).expect("client");
        store.default_workspace().expect("workspace");
        store
            .set_setting("capture.buffer", "unsaved")
            .expect("stash");
        let report = Store::backup_library(&src, &dst).expect("backup");
        assert_eq!(
            report,
            LibraryReport {
                drafts: 1,
                revisions: 1,
                workspaces: 1
            }
        );
        assert_eq!(Store::verify_library(&dst).expect("verify"), report);
        assert!(Store::backup_library(&src, &dst).is_err());
        assert!(store.recognizes_client(&[9; 32]).expect("source client"));
        store.delete(draft.id()).expect("delete");
        let restored = Store::open(&dst).expect("restore");
        let copy = restored.existing_draft(draft.id()).expect("draft");
        assert_eq!(copy.content(), "edited");
        assert!(copy.has_tag("work") && copy.is_flagged());
        assert_eq!(restored.history(copy.id()).expect("history").len(), 1);
        assert_eq!(
            restored
                .setting("capture.buffer")
                .expect("stash")
                .as_deref(),
            Some("unsaved")
        );
        assert!(restored.capture_clients().expect("clients").is_empty());
    }

    #[test]
    fn unreadable_history_prevents_verification_recovery_and_publication() {
        let dir = tempfile::tempdir().expect("dir");
        let src = dir.path().join("live.db");
        let dst = dir.path().join("backup.db");
        let store = Store::open(&src).expect("open");
        let draft = store
            .create_draft("first", Folder::Inbox, false)
            .expect("draft");
        store.update_content(draft.id(), "second").expect("edit");
        store.update_content(draft.id(), "third").expect("edit");
        store
            .conn
            .execute(
                "UPDATE revisions SET content = CAST(x'ff' AS TEXT)
                 WHERE revision = (SELECT max(revision) FROM revisions)",
                [],
            )
            .expect("damage one revision");
        assert!(store.history(draft.id()).is_err());
        assert!(matches!(
            Store::verify_library(&src),
            Err(StoreError::Corrupt(message)) if message.contains("revision 2")
        ));
        assert!(Store::recovery_drafts(&src).is_err());
        assert!(Store::backup_library(&src, &dst).is_err());
        assert!(!dst.exists());
        assert_eq!(
            store.existing_draft(draft.id()).expect("live").content(),
            "third"
        );
    }

    #[test]
    fn unreadable_stashed_capture_prevents_backup_publication() {
        let dir = tempfile::tempdir().expect("dir");
        let src = dir.path().join("live.db");
        let dst = dir.path().join("backup.db");
        let store = Store::open(&src).expect("open");
        store
            .stash_capture("unfinished", "trip", true)
            .expect("stash");
        store
            .conn
            .execute(
                "UPDATE settings SET value = CAST(x'ff' AS TEXT) WHERE key = 'capture.buffer'",
                [],
            )
            .expect("damage stash");
        assert!(store.setting("capture.buffer").is_err());
        assert!(Store::verify_library(&src).is_err());
        assert!(Store::backup_library(&src, &dst).is_err());
        assert!(!dst.exists());
    }

    #[test]
    fn invalid_or_missing_input_never_creates_a_backup() {
        let dir = tempfile::tempdir().expect("dir");
        let src = dir.path().join("missing.db");
        let dst = dir.path().join("backup.db");
        assert!(Store::backup_library(&src, &dst).is_err());
        assert!(!src.exists());
        fs::write(&src, b"not a database").expect("fixture");
        assert!(Store::backup_library(&src, &dst).is_err());
        assert!(!dst.exists());
        assert_eq!(fs::read(&src).expect("read"), b"not a database");
    }

    #[test]
    fn upgrading_a_legacy_backup_does_not_upgrade_the_source() {
        let dir = tempfile::tempdir().expect("dir");
        let src = dir.path().join("v1.db");
        let dst = dir.path().join("upgraded.db");
        let db = Connection::open(&src).expect("open");
        db.execute_batch(MIGRATIONS.first().expect("first"))
            .expect("schema");
        db.pragma_update(None, "user_version", 1).expect("version");
        Store::backup_library(&src, &dst).expect("backup");
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .expect("unchanged"),
            1
        );
        assert!(
            Store::open(&dst)
                .expect("new")
                .capture_clients()
                .expect("migrated")
                .is_empty()
        );
    }

    #[test]
    fn mobile_upgrade_preserves_the_old_schema_and_committed_wal_once() {
        let dir = tempfile::tempdir().expect("directory");
        let path = dir.path().join("library.db");
        let db = Connection::open(&path).expect("open");
        db.pragma_update(None, "journal_mode", "WAL").expect("WAL");
        db.execute_batch(MIGRATIONS.first().expect("first"))
            .expect("schema");
        db.pragma_update(None, "user_version", 1).expect("version");
        db.execute(
            "INSERT INTO settings VALUES ('capture.buffer', 'unfinished')",
            [],
        )
        .expect("stash");

        for _ in 0..2 {
            Store::open_with_migration_backup(&path).expect("upgrade");
        }
        let copies: Vec<_> = fs::read_dir(dir.path())
            .expect("directory")
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("library-before-v1-")
            })
            .collect();
        assert_eq!(copies.len(), 1);
        let old = Connection::open(copies.first().expect("copy").path()).expect("open snapshot");
        assert_eq!(
            old.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .expect("old schema"),
            1
        );
        assert_eq!(
            old.query_row("SELECT value FROM settings", [], |row| row
                .get::<_, String>(0))
                .expect("old stash"),
            "unfinished"
        );
    }

    #[test]
    fn failed_mobile_snapshot_blocks_migration() {
        let dir = tempfile::tempdir().expect("directory");
        let path = dir.path().join("library.db");
        let db = Connection::open(&path).expect("open");
        db.execute_batch(MIGRATIONS.first().expect("first"))
            .expect("schema");
        db.pragma_update(None, "user_version", 1).expect("version");
        db.execute(
            "INSERT INTO settings VALUES ('capture.buffer', CAST(x'ff' AS TEXT))",
            [],
        )
        .expect("damage stash");
        assert!(Store::open_with_migration_backup(&path).is_err());
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .expect("old schema"),
            1
        );
        assert!(!db.table_exists(None, "revisions").expect("original schema"));
    }
}
