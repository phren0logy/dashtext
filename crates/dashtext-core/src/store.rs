mod backup;
mod capture;
mod deletion;
mod import;
mod ingestion;
mod organize;
pub mod review;
mod scratchpad;
mod sync;
use std::path::Path;
use std::time::Duration;
use std::time::Instant;

pub use backup::LibraryReport;
pub use import::ConflictPolicy;
pub use import::ImportPreview;
pub use ingestion::CaptureClient;
pub use ingestion::CaptureEvent;
pub use ingestion::Receipt;
pub use ingestion::Submission;
pub use organize::Batch;
use rusqlite::Connection;
use rusqlite::ErrorCode;
use rusqlite::OptionalExtension as _;
use rusqlite::Row;
use rusqlite::TransactionBehavior;
use rusqlite::params;
pub use sync::SyncDraft;
pub use sync::SyncState;

use crate::draft::Draft;
use crate::draft::DraftId;
use crate::draft::Folder;
use crate::draft::Timestamp;
use crate::query::Scope;
use crate::query::SearchQuery;
use crate::query::Sort;
use crate::workspace::Workspace;
use crate::workspace::WorkspaceId;
use crate::workspace::WorkspaceView;

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0}")]
    InvalidOperation(&'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("draft {0} does not exist")]
    DraftNotFound(DraftId),
    #[error("draft {0} changed during sync. Reload it and retry.")]
    SyncConflict(DraftId),
    #[error("draft {0} has different content in the library. No files were imported.")]
    ImportConflict(DraftId),
    #[error(
        "the library was created by a newer version of Dashtext (schema {found}, supported {supported})"
    )]
    NewerSchema { found: i64, supported: i64 },
    #[error("invalid data in the library: {0}")]
    Corrupt(String),
}

/// Ordered schema migrations. Each entry moves `user_version` from its index
/// to its index plus one. Never edit a released migration; append a new one.
const MIGRATIONS: &[&str] = &[
    // 1: drafts, workspaces and settings.
    "
    CREATE TABLE drafts (
        id TEXT PRIMARY KEY NOT NULL,
        content TEXT NOT NULL,
        folder TEXT NOT NULL DEFAULT 'inbox' CHECK (folder IN ('inbox', 'archive', 'trash')),
        flagged INTEGER NOT NULL DEFAULT 0 CHECK (flagged IN (0, 1)),
        created_at INTEGER NOT NULL,
        modified_at INTEGER NOT NULL,
        accessed_at INTEGER NOT NULL,
        trashed_at INTEGER
    ) STRICT;

    CREATE INDEX drafts_by_folder ON drafts (folder, modified_at);

    CREATE TABLE workspaces (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL,
        position INTEGER NOT NULL,
        view TEXT NOT NULL DEFAULT '{}',
        created_at INTEGER NOT NULL,
        modified_at INTEGER NOT NULL
    ) STRICT;

    CREATE TABLE settings (
        key TEXT PRIMARY KEY NOT NULL,
        value TEXT NOT NULL
    ) STRICT;
    ",
    // 2: tags and recoverable text revisions. Deleting a draft purges both.
    "
    CREATE TABLE draft_tags (
        draft_id TEXT NOT NULL REFERENCES drafts(id) ON DELETE CASCADE,
        tag TEXT NOT NULL,
        PRIMARY KEY(draft_id, tag)
    ) STRICT;
    CREATE INDEX drafts_by_tag ON draft_tags(tag, draft_id);
    CREATE TABLE revisions (
        revision INTEGER PRIMARY KEY,
        draft_id TEXT NOT NULL REFERENCES drafts(id) ON DELETE CASCADE,
        modified_at INTEGER NOT NULL,
        content TEXT NOT NULL
    ) STRICT;
    CREATE INDEX revisions_by_draft ON revisions(draft_id, revision);
    CREATE TRIGGER save_revision BEFORE UPDATE OF content ON drafts
    WHEN OLD.content != NEW.content BEGIN
        INSERT INTO revisions(draft_id, modified_at, content) VALUES (OLD.id, OLD.modified_at, OLD.content);
        DELETE FROM revisions WHERE draft_id = OLD.id AND revision <= (
            SELECT revision FROM revisions WHERE draft_id = OLD.id ORDER BY revision DESC LIMIT 1 OFFSET 100
        );
    END;
    ",
    // 3: local execution metadata only. Keep the last 25 runs per draft.
    "
    CREATE TABLE action_runs (
        run INTEGER PRIMARY KEY,
        draft_id TEXT NOT NULL REFERENCES drafts(id) ON DELETE CASCADE,
        filename TEXT NOT NULL,
        finished_at INTEGER NOT NULL,
        succeeded INTEGER NOT NULL CHECK(succeeded IN (0,1))
    ) STRICT;
    CREATE INDEX runs_by_draft ON action_runs(draft_id, run);
    CREATE TRIGGER trim_action_runs AFTER INSERT ON action_runs BEGIN
        DELETE FROM action_runs WHERE draft_id = NEW.draft_id AND run <= (
            SELECT run FROM action_runs WHERE draft_id = NEW.draft_id ORDER BY run DESC LIMIT 1 OFFSET 25
        );
    END;
    ",
    // 4: attribution survives revocation. Key receipts belong to a client and a live draft.
    "
    ALTER TABLE drafts ADD COLUMN source TEXT;
    ALTER TABLE drafts ADD COLUMN source_url TEXT;
    CREATE TABLE capture_clients (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        digest BLOB NOT NULL UNIQUE,
        label TEXT NOT NULL,
        last_seen INTEGER,
        captures INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE TABLE capture_receipts (
        client INTEGER NOT NULL REFERENCES capture_clients(id) ON DELETE CASCADE,
        draft_id TEXT PRIMARY KEY REFERENCES drafts(id) ON DELETE CASCADE,
        received_at INTEGER NOT NULL,
        key_hash BLOB,
        fingerprint BLOB,
        UNIQUE(client, key_hash)
    ) STRICT;
    CREATE INDEX receipts_by_client ON capture_receipts(client, received_at);
    ",
    // 5: walk the newest visible drafts in menu order without sorting every body.
    "CREATE INDEX drafts_by_recent ON drafts(accessed_at DESC, id DESC) WHERE folder != 'trash';",
];

/// Enough to find the action again without storing draft text, URLs or responses.
#[derive(Debug)]
pub struct ActionRun {
    pub filename: String,
    pub finished_at: Timestamp,
    pub succeeded: bool,
}

impl Store {
    pub fn record_action(&self, id: DraftId, filename: &str, succeeded: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO action_runs(draft_id,filename,finished_at,succeeded)
             SELECT id,?2,?3,?4 FROM drafts WHERE id=?1",
            params![
                id.to_string(),
                filename,
                Timestamp::now().as_millis(),
                succeeded
            ],
        )?;
        Ok(())
    }

    pub fn action_runs(&self, id: DraftId) -> Result<Vec<ActionRun>> {
        let mut query=self.conn.prepare(
            "SELECT filename,finished_at,succeeded FROM action_runs WHERE draft_id=?1 ORDER BY run DESC"
        )?;
        Ok(query
            .query_map([id.to_string()], |row| {
                Ok(ActionRun {
                    filename: row.get(0)?,
                    finished_at: Timestamp::from_millis(row.get(1)?),
                    succeeded: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn clear_action_runs(&self, id: DraftId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM action_runs WHERE draft_id=?1",
            [id.to_string()],
        )?;
        Ok(())
    }
}

/// How long to wait for another process's write before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

const DRAFT_COLUMNS: &str = "id, content, folder, flagged, created_at, modified_at, accessed_at, trashed_at, source, source_url";

const TAGS: &str =
    "(SELECT json_group_array(tag ORDER BY tag) FROM draft_tags WHERE draft_id = drafts.id)";

/// Normalize a comma-separated tag field, including nested paths.
#[must_use]
pub fn parse_tags(input: &str) -> Vec<String> {
    let mut tags: Vec<_> = input
        .split(',')
        .map(|s| {
            s.trim()
                .trim_start_matches('#')
                .split('/')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("/")
                .to_lowercase()
        })
        .filter(|s| !s.is_empty())
        .collect();
    tags.sort();
    tags.dedup();
    tags
}

/// Draft counts for each [`Scope`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScopeCounts {
    inbox: usize,
    flagged: usize,
    archive: usize,
    all: usize,
    trash: usize,
}

impl ScopeCounts {
    #[must_use]
    pub fn get(&self, scope: Scope) -> usize {
        match scope {
            Scope::Inbox => self.inbox,
            Scope::Flagged => self.flagged,
            Scope::Archive => self.archive,
            Scope::All => self.all,
            Scope::Trash => self.trash,
        }
    }
}

/// The draft library, persisted in SQLite.
///
/// Several processes may open the same library (the app and `dashtext new`,
/// for example); the database runs in WAL mode with a busy timeout so short
/// concurrent writes wait for each other instead of failing.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Drop unused page and prepared statement caches without closing the library.
    pub fn release_caches(&self) -> Result<()> {
        self.conn.flush_prepared_statement_cache();
        self.conn.release_memory()?;
        Ok(())
    }

    /// Opens the library at `path`, creating and migrating it as needed.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_file(path, false)
    }

    /// Save the old schema beside the live library before a mobile upgrade.
    pub fn open_with_migration_backup(path: &Path) -> Result<Self> {
        Self::open_file(path, true)
    }

    fn open_file(path: &Path, protect: bool) -> Result<Self> {
        let conn = Connection::open(path)?;
        // Before anything that takes a lock: another process (the app, or
        // `dashtext new`) may be creating or migrating the same library.
        conn.busy_timeout(BUSY_TIMEOUT)?;
        enable_wal(&conn)?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn, protect.then_some(path))
    }

    /// Opens a private, empty library that lives only in memory.
    #[cfg(test)]
    fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(conn: Connection, live: Option<&Path>) -> Result<Self> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut store = Self { conn };
        store.migrate(live)?;
        Ok(store)
    }

    fn migrate(&mut self, live: Option<&Path>) -> Result<()> {
        let supported = i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX);
        // An up-to-date reader (e.g. the bar) need not wait for an active writer.
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version == supported {
            return Ok(());
        }
        // Recheck after taking the write lock in case another opener migrated first.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if found > supported {
            return Err(StoreError::NewerSchema { found, supported });
        }

        if let Some(path) = live.filter(|_| found > 0 && found < supported) {
            // Keep the writer lock until migration commits. A second, read-only
            // connection can see the committed WAL without missing a later write.
            backup::before_migration(path, found)?;
        }

        for (version, sql) in (1_i64..).zip(MIGRATIONS).skip_while(|(v, _)| *v <= found) {
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", version)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Creates a draft with `content` in `folder`.
    pub fn create_draft(&self, content: &str, folder: Folder, flagged: bool) -> Result<Draft> {
        let now = Timestamp::now();
        let draft = Draft {
            id: DraftId::new(),
            content: content.to_owned(),
            folder,
            flagged,
            tags: Vec::new(),
            source: None,
            source_url: None,
            created_at: now,
            modified_at: now,
            accessed_at: now,
            trashed_at: (folder == Folder::Trash).then_some(now),
        };
        self.insert(&draft)?;
        Ok(draft)
    }

    fn insert(&self, draft: &Draft) -> Result<()> {
        self.conn.execute(
            &format!(
                "INSERT INTO drafts ({DRAFT_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
            ),
            params![
                draft.id.to_string(),
                draft.content,
                draft.folder.as_str(),
                draft.flagged,
                draft.created_at.as_millis(),
                draft.modified_at.as_millis(),
                draft.accessed_at.as_millis(),
                draft.trashed_at.map(Timestamp::as_millis),
                draft.source,
                draft.source_url,
            ],
        )?;
        Ok(())
    }

    pub fn draft(&self, id: DraftId) -> Result<Option<Draft>> {
        self.conn
            .query_row(
                &format!("SELECT {DRAFT_COLUMNS}, {TAGS} FROM drafts WHERE id = ?1"),
                [id.to_string()],
                draft_from_row,
            )
            .optional()?
            .transpose()
    }

    fn existing_draft(&self, id: DraftId) -> Result<Draft> {
        self.draft(id)?.ok_or(StoreError::DraftNotFound(id))
    }

    /// Returns the drafts in `scope`, ordered by `sort`.
    pub fn drafts(&self, scope: Scope, sort: Sort) -> Result<Vec<Draft>> {
        self.matching_drafts(scope, sort, usize::MAX, |_| true)
    }

    /// Return the newest matches without collecting the entire library.
    pub fn search(&self, scope: Scope, query: &SearchQuery, limit: usize) -> Result<Vec<Draft>> {
        self.matching_drafts(scope, Sort::default(), limit, |draft| {
            query.is_empty() || query.matches_draft(draft, &draft.content().to_lowercase())
        })
    }

    fn matching_drafts(
        &self,
        scope: Scope,
        sort: Sort,
        limit: usize,
        matches: impl Fn(&Draft) -> bool,
    ) -> Result<Vec<Draft>> {
        let filter = match scope {
            Scope::Inbox => "folder = 'inbox'",
            Scope::Flagged => "flagged = 1 AND folder != 'trash'",
            Scope::Archive => "folder = 'archive'",
            Scope::All => "folder != 'trash'",
            Scope::Trash => "folder = 'trash'",
        };
        let mut statement = self.conn.prepare(&format!(
            "SELECT {DRAFT_COLUMNS}, {TAGS} FROM drafts WHERE {filter} ORDER BY {}",
            sort.order_by()
        ))?;
        let mut rows = statement.query([])?;
        let mut drafts = Vec::new();
        while drafts.len() < limit
            && let Some(row) = rows.next()?
        {
            let draft = draft_from_row(row)??;
            if matches(&draft) {
                drafts.push(draft);
            }
        }
        Ok(drafts)
    }

    /// Let the bar counter use the covering folder index without reading draft bodies.
    pub fn inbox_count(&self) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT count(*) FROM drafts WHERE folder = 'inbox'",
            [],
            |row| count_at(row, 0),
        )?)
    }

    pub fn counts(&self) -> Result<ScopeCounts> {
        Ok(self.conn.query_row(
            "SELECT
                COUNT(*) FILTER (WHERE folder = 'inbox'),
                COUNT(*) FILTER (WHERE flagged = 1 AND folder != 'trash'),
                COUNT(*) FILTER (WHERE folder = 'archive'),
                COUNT(*) FILTER (WHERE folder != 'trash'),
                COUNT(*) FILTER (WHERE folder = 'trash')
            FROM drafts",
            [],
            |row| {
                Ok(ScopeCounts {
                    inbox: count_at(row, 0)?,
                    flagged: count_at(row, 1)?,
                    archive: count_at(row, 2)?,
                    all: count_at(row, 3)?,
                    trash: count_at(row, 4)?,
                })
            },
        )?)
    }

    /// Replaces a draft's content. The modification time only moves when the
    /// content actually changes.
    fn update_content(&self, id: DraftId, content: &str) -> Result<Draft> {
        let now = Timestamp::now();
        self.conn.execute(
            "UPDATE drafts SET content = ?2, modified_at = ?3 WHERE id = ?1 AND content != ?2",
            params![id.to_string(), content, now.as_millis()],
        )?;
        self.existing_draft(id)
    }

    pub fn set_tags(&self, id: DraftId, input: &str) -> Result<Draft> {
        let tx = self.conn.unchecked_transaction()?;
        self.replace_tags(id, input)?;
        let draft = self.existing_draft(id)?;
        tx.commit()?;
        Ok(draft)
    }

    fn replace_tags(&self, id: DraftId, input: &str) -> Result<()> {
        let key = id.to_string();
        self.conn
            .execute("DELETE FROM draft_tags WHERE draft_id=?1", [&key])?;
        for tag in parse_tags(input) {
            self.conn.execute(
                "INSERT INTO draft_tags(draft_id,tag) VALUES(?1,?2)",
                params![key, tag],
            )?;
        }
        Ok(())
    }

    /// Seed an empty library in one write, even if a capture arrives while
    /// the first-run prompt is on screen. Existing or trashed drafts win.
    pub fn populate_empty_inbox(&self, texts: &[&str]) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let occupied: bool =
            tx.query_row("SELECT EXISTS(SELECT 1 FROM drafts)", [], |row| row.get(0))?;
        if !occupied {
            for text in texts {
                let draft = self.create_draft(text, Folder::Inbox, false)?;
                self.replace_tags(draft.id(), "example")?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn create_tagged(
        &self,
        content: &str,
        folder: Folder,
        flagged: bool,
        tags: &str,
    ) -> Result<Draft> {
        if tags.trim().is_empty() {
            return self.create_draft(content, folder, flagged);
        }
        let tx = self.conn.unchecked_transaction()?;
        let draft = self.create_draft(content, folder, flagged)?;
        self.replace_tags(draft.id(), tags)?;
        let result = self.existing_draft(draft.id())?;
        tx.commit()?;
        Ok(result)
    }

    /// Suggest tags on recently written notes before older ones.
    pub fn tags(&self) -> Result<Vec<String>> {
        let mut query = self.conn.prepare(
            "SELECT tag FROM draft_tags JOIN drafts ON id=draft_id
             WHERE folder != 'trash' GROUP BY tag ORDER BY max(modified_at) DESC, tag",
        )?;
        Ok(query
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn history(&self, id: DraftId) -> Result<Vec<(i64, Timestamp, String)>> {
        let mut query = self.conn.prepare(
            "SELECT revision,modified_at, content FROM revisions WHERE draft_id=?1 ORDER BY revision DESC",
        )?;
        Ok(query
            .query_map([id.to_string()], |r| {
                Ok((r.get(0)?, Timestamp::from_millis(r.get(1)?), r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn workspaces(&self) -> Result<Vec<Workspace>> {
        let mut query = self
            .conn
            .prepare("SELECT id, name, view FROM workspaces ORDER BY position, created_at")?;
        query
            .query_map([], workspace_from_row)?
            .map(|r| r?)
            .collect()
    }

    pub fn delete_workspace(&self, id: WorkspaceId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM workspaces WHERE id=?1 AND position > 0",
            [id.to_string()],
        )?;
        Ok(())
    }

    pub fn set_flagged(&self, id: DraftId, flagged: bool) -> Result<Draft> {
        self.conn.execute(
            "UPDATE drafts SET flagged = ?2 WHERE id = ?1",
            params![id.to_string(), flagged],
        )?;
        self.existing_draft(id)
    }

    /// Moves a draft to `folder`, recording when it entered the trash.
    pub fn move_to(&self, id: DraftId, folder: Folder) -> Result<Draft> {
        let trashed_at = (folder == Folder::Trash).then(|| Timestamp::now().as_millis());
        self.conn.execute(
            "UPDATE drafts
             SET folder = ?2,
                 trashed_at = CASE WHEN folder = ?2 THEN trashed_at ELSE ?3 END
             WHERE id = ?1",
            params![id.to_string(), folder.as_str(), trashed_at],
        )?;
        self.existing_draft(id)
    }

    /// Records that the draft was opened.
    pub fn mark_accessed(&self, id: DraftId) -> Result<()> {
        self.conn.execute(
            "UPDATE drafts SET accessed_at = ?2 WHERE id = ?1",
            params![id.to_string(), Timestamp::now().as_millis()],
        )?;
        Ok(())
    }

    /// Permanently deletes a draft.
    pub fn delete(&self, id: DraftId) -> Result<()> {
        self.remove_matching("id = ?1", [id.to_string()])?;
        Ok(())
    }

    /// Permanently deletes every draft in the trash.
    pub fn empty_trash(&self) -> Result<usize> {
        self.remove_matching("folder = 'trash'", [])
    }

    /// Permanently deletes drafts that entered the trash before `cutoff`.
    pub fn purge_trash(&self, cutoff: Timestamp) -> Result<usize> {
        // Startup is usually read-only. If anything is due, remove_matching
        // checks the same predicate again under the writer lock.
        const EXPIRED: &str = "folder = 'trash' AND trashed_at < ?1";
        let args = [cutoff.as_millis()];
        if !self
            .conn
            .prepare(&format!("SELECT 1 FROM drafts WHERE {EXPIRED}"))?
            .exists(args)?
        {
            return Ok(0);
        }
        self.remove_matching(EXPIRED, args)
    }

    /// Returns the first workspace, creating the default one on first use.
    pub fn default_workspace(&self) -> Result<Workspace> {
        let existing = self
            .conn
            .query_row(
                "SELECT id, name, view FROM workspaces ORDER BY position, created_at LIMIT 1",
                [],
                workspace_from_row,
            )
            .optional()?
            .transpose()?;
        if let Some(workspace) = existing {
            return Ok(workspace);
        }

        let workspace = Workspace::new("Drafts");
        self.save_workspace(&workspace)?;
        Ok(workspace)
    }

    pub fn save_workspace(&self, workspace: &Workspace) -> Result<()> {
        let now = Timestamp::now().as_millis();
        let view = serde_json::to_string(workspace.view())
            .map_err(|error| StoreError::Corrupt(error.to_string()))?;
        self.conn.execute(
            "INSERT INTO workspaces (id, name, position, view, created_at, modified_at)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position) + 1, 0) FROM workspaces), ?3, ?4, ?4)
             ON CONFLICT (id) DO UPDATE
             SET name = excluded.name, view = excluded.view, modified_at = excluded.modified_at",
            params![workspace.id().to_string(), workspace.name(), view, now],
        )?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn remove_setting(&self, key: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }
}

fn count_at(row: &Row<'_>, ix: usize) -> rusqlite::Result<usize> {
    let count: i64 = row.get(ix)?;
    Ok(usize::try_from(count).unwrap_or(0))
}

/// Maps a row to a draft. The outer `Result` carries SQLite errors, the inner
/// one rejects values SQLite accepted but the domain does not.
fn draft_from_row(row: &Row<'_>) -> rusqlite::Result<Result<Draft>> {
    let id: String = row.get(0)?;
    let folder: String = row.get(2)?;
    let content = row.get(1)?;
    let flagged = row.get(3)?;
    let tags: String = row.get(10)?;
    let source = row.get(8)?;
    let source_url = row.get(9)?;
    let created_at = Timestamp::from_millis(row.get(4)?);
    let modified_at = Timestamp::from_millis(row.get(5)?);
    let accessed_at = Timestamp::from_millis(row.get(6)?);
    let trashed_at = row.get::<_, Option<i64>>(7)?.map(Timestamp::from_millis);

    Ok((|| {
        Ok(Draft {
            id: id
                .parse()
                .map_err(|error| StoreError::Corrupt(format!("draft id `{id}`: {error}")))?,
            content,
            folder: folder
                .parse()
                .map_err(|error| StoreError::Corrupt(format!("{error}")))?,
            flagged,
            tags: serde_json::from_str(&tags).map_err(|e| StoreError::Corrupt(e.to_string()))?,
            created_at,
            modified_at,
            accessed_at,
            trashed_at,
            source,
            source_url,
        })
    })())
}

fn workspace_from_row(row: &Row<'_>) -> rusqlite::Result<Result<Workspace>> {
    let id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let view: String = row.get(2)?;

    Ok((|| {
        let id: WorkspaceId = id
            .parse()
            .map_err(|error| StoreError::Corrupt(format!("workspace id `{id}`: {error}")))?;
        // A view written by a newer version may not parse; fall back to the
        // defaults rather than locking the user out of their library.
        let view: WorkspaceView = serde_json::from_str(&view).unwrap_or_default();
        Ok(Workspace::from_parts(id, name, view))
    })())
}

/// Switches `conn` to write-ahead logging. Changing the journal mode needs an exclusive lock,
/// and SQLite reports `SQLITE_BUSY` at once instead of waiting in the busy handler, so this
/// retries while another process opens the same library.
fn enable_wal(conn: &Connection) -> Result<()> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::DatabaseBusy && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return Ok(result?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::SortDirection;
    use crate::query::SortKey;

    fn store() -> Store {
        Store::open_in_memory().expect("open in-memory store")
    }

    #[test]
    fn examples_never_mix_with_another_capture_or_trash() {
        for folder in [Folder::Inbox, Folder::Archive, Folder::Trash] {
            let store = store();
            store
                .create_draft("Personal", folder, false)
                .expect("draft");
            store.populate_empty_inbox(&["Example"]).expect("seed");
            let counts = store.counts().expect("counts");
            assert_eq!(counts.get(Scope::All) + counts.get(Scope::Trash), 1);
        }
    }

    #[test]
    fn action_history_is_local_bounded_and_cascades() {
        let store = store();
        let first = store
            .create_draft("one", Folder::Inbox, false)
            .expect("draft")
            .id();
        let second = store
            .create_draft("two", Folder::Inbox, false)
            .expect("draft")
            .id();
        store.record_action(second, "other", true).expect("record");
        for index in 0..29 {
            store
                .record_action(first, &index.to_string(), index % 2 == 0)
                .expect("record");
        }
        let runs = store.action_runs(first).expect("runs");
        assert_eq!(runs.len(), 25);
        assert_eq!(runs.first().expect("latest").filename, "28");
        assert!(runs.first().expect("latest").succeeded);
        assert_eq!(runs.last().expect("oldest").filename, "4");
        store.clear_action_runs(first).expect("clear");
        assert!(store.action_runs(first).expect("runs").is_empty());
        assert_eq!(store.action_runs(second).expect("other").len(), 1);
        store.delete(second).expect("delete");
        store
            .record_action(second, "late", false)
            .expect("late completion");
        assert!(store.action_runs(second).expect("deleted").is_empty());
    }

    #[test]
    fn upgrades_a_v1_library_without_changing_drafts() {
        let conn = Connection::open_in_memory().expect("sqlite");
        conn.execute_batch(MIGRATIONS.first().expect("v1"))
            .expect("schema");
        conn.pragma_update(None, "user_version", 1)
            .expect("version");
        let id = DraftId::new();
        conn.execute("INSERT INTO drafts(id,content,created_at,modified_at,accessed_at) VALUES(?1,'legacy',1,2,3)",[id.to_string()]).expect("seed");
        let store = Store::init(conn, None).expect("migrate");
        let draft = store.existing_draft(id).expect("read");
        assert_eq!(draft.content(), "legacy");
        assert!(draft.tags().is_empty());
        assert!(store.history(id).expect("history").is_empty());
        let tagged = store
            .set_tags(id, "Work / Billing, #work/billing, HOME, ,/")
            .expect("tags");
        assert_eq!(tagged.tags(), ["home", "work/billing"]);
        assert_eq!(tagged.modified_at(), draft.modified_at());
        let matches = |filter| crate::SearchQuery::parse(filter).matches_draft(&tagged, "legacy");
        assert!(matches("tag:WORK legacy -tag:personal"));
        assert!(!matches("tag:wor"));
        assert!(!matches("-tag:work"));
        assert!(store.set_tags(id, "").expect("clear").tags().is_empty());
    }

    #[test]
    fn history_is_bounded_reversible_and_purged_with_draft() {
        let store = store();
        let id = store
            .create_tagged("0", Folder::Inbox, false, "a")
            .expect("create")
            .id();
        for n in 0..=102 {
            store.update_content(id, &n.to_string()).expect("edit");
        }
        let history = store.history(id).expect("history");
        assert_eq!(history.len(), 100);
        assert_eq!(history.first().expect("newest").2, "101");
        assert_eq!(history.last().expect("oldest").2, "2");
        store.update_content(id, "101").expect("restore");
        assert_eq!(
            store
                .history(id)
                .expect("history")
                .first()
                .expect("prior")
                .2,
            "102"
        );
        store.delete(id).expect("purge");
        assert!(store.history(id).expect("gone").is_empty());
        assert!(store.tags().expect("gone").is_empty());
    }

    #[test]
    fn tag_presence_composes_with_negation_named_tags_and_text() {
        let store = store();
        let tagged = store
            .create_tagged(
                "Review is:untagged",
                Folder::Inbox,
                false,
                "next week/calls",
            )
            .expect("tagged");
        let bare = store
            .create_draft("Review is:tagged is:later", Folder::Inbox, false)
            .expect("untagged");
        for (term, expected) in [
            ("IS:Tagged", [true, false]),
            ("is:untagged", [false, true]),
            ("-is:tagged", [false, true]),
            ("-is:untagged", [true, false]),
            ("is:tagged is:untagged", [false, false]),
            (
                r#"review is:tagged "tag:next week" -tag:later"#,
                [true, false],
            ),
            (r#""is:tagged""#, [false, true]),
            (r#"-"is:tagged""#, [true, false]),
            (r#""is:untagged""#, [true, false]),
            ("is:later", [false, true]),
        ] {
            let query = crate::SearchQuery::parse(term);
            assert!(!query.is_empty(), "{term}");
            let results = [&tagged, &bare]
                .map(|draft| query.matches_draft(draft, &draft.content().to_lowercase()));
            assert_eq!(results, expected, "{term}");
        }
    }

    #[test]
    fn saved_untagged_inbox_tracks_tag_changes_and_respects_scope() {
        let store = store();
        let mut workspace = Workspace::new("Triage");
        workspace.set_scope(Scope::Inbox);
        workspace.set_filter("is:untagged -done");
        store.save_workspace(&workspace).expect("save");
        let saved = store
            .workspaces()
            .expect("reload")
            .into_iter()
            .find(|w| w.id() == workspace.id())
            .expect("triage");
        let query = crate::SearchQuery::parse(saved.filter());
        let matches = |draft: &Draft| {
            saved.scope().contains(draft)
                && query.matches_draft(draft, &draft.content().to_lowercase())
        };
        let visible = || {
            store
                .drafts(saved.scope(), saved.sort())
                .expect("load scope")
                .into_iter()
                .filter(|draft| matches(draft))
                .map(|draft| draft.id())
                .collect::<Vec<_>>()
        };
        for (content, folder) in [
            ("other", Folder::Archive),
            ("removed", Folder::Trash),
            ("Done", Folder::Inbox),
        ] {
            assert!(!matches(
                &store.create_draft(content, folder, false).expect("seed")
            ));
        }
        let draft = store
            .create_draft("Call", Folder::Inbox, false)
            .expect("draft");
        let id = draft.id();
        assert!(matches(&draft));
        assert_eq!(visible(), [id]);
        assert!(!matches(&store.set_tags(id, "work/calls").expect("tag")));
        assert!(visible().is_empty());
        assert!(matches(&store.set_tags(id, "").expect("clear")));
        assert_eq!(visible(), [id]);
    }

    #[test]
    fn saved_filters_are_independent_of_the_default_workspace() {
        let store = store();
        let default = store.default_workspace().expect("default");
        let mut work = Workspace::new("Work");
        work.set_filter("tag:work -milk");
        work.set_scope(Scope::All);
        work.set_sort(Sort {
            key: SortKey::Created,
            direction: SortDirection::Ascending,
        });
        work.set_hide_previews(true);
        store.save_workspace(&work).expect("save");
        work.rename("Clients");
        store.save_workspace(&work).expect("rename");
        store.delete_workspace(default.id()).expect("protected");
        assert_eq!(
            store.workspaces().expect("read"),
            [default.clone(), work.clone()]
        );
        store.delete_workspace(work.id()).expect("delete");
        assert_eq!(store.workspaces().expect("read"), [default]);
    }

    #[test]
    fn releasing_idle_caches_preserves_history_and_allows_another_save() {
        let store = store();
        let draft = store
            .create_draft("first", Folder::Inbox, false)
            .expect("create");
        let id = draft.id();
        store.update_content(id, "second").expect("update");
        store.release_caches().expect("windowless");
        assert_eq!(
            store.existing_draft(id).expect("reload").content(),
            "second"
        );
        assert_eq!(store.history(id).expect("history")[0].2, "first");
        store.update_content(id, "third").expect("save again");
    }

    #[test]
    fn created_drafts_land_in_their_folder() {
        let store = store();
        let draft = store
            .create_draft("Hello\nworld", Folder::Inbox, false)
            .expect("store operation");

        assert_eq!(
            store.draft(draft.id()).expect("store operation"),
            Some(draft.clone())
        );
        assert_eq!(
            store
                .drafts(Scope::Inbox, Sort::default())
                .expect("store operation"),
            vec![draft]
        );
        assert!(
            store
                .drafts(Scope::Archive, Sort::default())
                .expect("store operation")
                .is_empty()
        );
    }

    #[test]
    fn search_applies_the_limit_after_scoping_and_matching() {
        let s = store();
        let first = s
            .create_tagged("Café", Folder::Inbox, false, "work/a")
            .expect("first");
        let second = s
            .create_tagged("Café", Folder::Archive, false, "work/b")
            .expect("second");
        let other = s
            .create_tagged("Café later", Folder::Inbox, false, "work")
            .expect("skip");
        s.create_tagged("Café", Folder::Trash, false, "work")
            .expect("trash");
        s.conn
            .execute(
                "UPDATE drafts SET modified_at=1 WHERE id=?1",
                [first.id().to_string()],
            )
            .expect("oldest");
        s.conn
            .execute(
                "UPDATE drafts SET modified_at=2 WHERE id=?1",
                [second.id().to_string()],
            )
            .expect("newest match");
        s.conn
            .execute(
                "UPDATE drafts SET modified_at=3 WHERE id=?1",
                [other.id().to_string()],
            )
            .expect("non-match");
        let query = SearchQuery::parse("CAFÉ tag:work -later");
        assert!(s.search(Scope::All, &query, 0).expect("zero").is_empty());
        let ids = |scope, limit| {
            s.search(scope, &query, limit)
                .expect("search")
                .iter()
                .map(Draft::id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(Scope::All, 1), [second.id()]);
        assert_eq!(ids(Scope::All, 5), [second.id(), first.id()]);
        assert_eq!(ids(Scope::Inbox, 5), [first.id()]);
    }

    #[test]
    fn scopes_follow_folders_and_flags() {
        let store = store();
        let inbox = store
            .create_draft("inbox", Folder::Inbox, true)
            .expect("store operation");
        let archived = store
            .create_draft("archived", Folder::Archive, false)
            .expect("store operation");
        let trashed = store
            .create_draft("trashed", Folder::Trash, true)
            .expect("store operation");

        let ids = |scope| -> Vec<DraftId> {
            store
                .drafts(
                    scope,
                    Sort {
                        key: SortKey::Created,
                        direction: SortDirection::Ascending,
                    },
                )
                .expect("store operation")
                .iter()
                .map(Draft::id)
                .collect()
        };
        assert_eq!(ids(Scope::Inbox), vec![inbox.id()]);
        assert_eq!(ids(Scope::Flagged), vec![inbox.id()]);
        assert_eq!(ids(Scope::Archive), vec![archived.id()]);
        assert_eq!(ids(Scope::All), vec![inbox.id(), archived.id()]);
        assert_eq!(ids(Scope::Trash), vec![trashed.id()]);

        let counts = store.counts().expect("store operation");
        assert_eq!(
            store.inbox_count().expect("count"),
            counts.get(Scope::Inbox)
        );
        for scope in Scope::ALL {
            assert_eq!(counts.get(scope), ids(scope).len(), "{scope:?}");
        }
    }

    #[test]
    fn scope_contains_agrees_with_queries() {
        let store = store();
        store
            .create_draft("a", Folder::Inbox, true)
            .expect("store operation");
        store
            .create_draft("b", Folder::Archive, true)
            .expect("store operation");
        store
            .create_draft("c", Folder::Trash, false)
            .expect("store operation");
        let everything: Vec<Draft> = [Scope::All, Scope::Trash]
            .into_iter()
            .map(|scope| store.drafts(scope, Sort::default()))
            .collect::<Result<Vec<_>>>()
            .expect("list drafts")
            .concat();

        for scope in Scope::ALL {
            let expected = store
                .drafts(scope, Sort::default())
                .expect("store operation")
                .len();
            let actual = everything.iter().filter(|d| scope.contains(d)).count();
            assert_eq!(actual, expected, "{scope:?}");
        }
    }

    #[test]
    fn update_content_only_moves_modified_time_on_change() {
        let store = store();
        let draft = store
            .create_draft("same", Folder::Inbox, false)
            .expect("store operation");
        store
            .conn
            .execute("UPDATE drafts SET modified_at = 1", [])
            .expect("store operation");

        let unchanged = store
            .update_content(draft.id(), "same")
            .expect("store operation");
        assert_eq!(unchanged.modified_at(), Timestamp::from_millis(1));

        let changed = store
            .update_content(draft.id(), "different")
            .expect("store operation");
        assert_eq!(changed.content(), "different");
        assert!(changed.modified_at() > Timestamp::from_millis(1));
    }

    #[test]
    fn moving_to_trash_records_when() {
        let store = store();
        let draft = store
            .create_draft("x", Folder::Inbox, false)
            .expect("store operation");

        let trashed = store
            .move_to(draft.id(), Folder::Trash)
            .expect("store operation");
        assert_eq!(trashed.folder(), Folder::Trash);
        assert!(trashed.trashed_at.is_some());

        let restored = store
            .move_to(draft.id(), Folder::Inbox)
            .expect("store operation");
        assert_eq!(restored.folder(), Folder::Inbox);
        assert_eq!(restored.trashed_at, None);
    }

    #[test]
    fn purge_trash_removes_only_old_trash() {
        let store = store();
        let old = store
            .create_draft("old", Folder::Trash, false)
            .expect("store operation");
        let recent = store
            .create_draft("recent", Folder::Trash, false)
            .expect("store operation");
        let kept = store
            .create_draft("kept", Folder::Inbox, false)
            .expect("store operation");
        store
            .conn
            .execute(
                "UPDATE drafts SET trashed_at = 10 WHERE id = ?1",
                [old.id().to_string()],
            )
            .expect("store operation");

        assert_eq!(
            store
                .purge_trash(Timestamp::from_millis(20))
                .expect("store operation"),
            1
        );
        assert_eq!(store.draft(old.id()).expect("store operation"), None);
        assert!(store.draft(recent.id()).expect("store operation").is_some());
        assert!(store.draft(kept.id()).expect("store operation").is_some());

        assert_eq!(store.empty_trash().expect("store operation"), 1);
        assert_eq!(
            store.counts().expect("store operation").get(Scope::Trash),
            0
        );
    }

    #[test]
    fn missing_drafts_are_reported() {
        let store = store();
        let id = DraftId::new();
        assert!(matches!(
            store.set_flagged(id, true),
            Err(StoreError::DraftNotFound(missing)) if missing == id
        ));
    }

    #[test]
    fn sort_orders_by_requested_timestamp() {
        let store = store();
        let first = store
            .create_draft("first", Folder::Inbox, false)
            .expect("store operation");
        let second = store
            .create_draft("second", Folder::Inbox, false)
            .expect("store operation");
        store
            .conn
            .execute(
                "UPDATE drafts SET modified_at = 100 WHERE id = ?1",
                [second.id().to_string()],
            )
            .expect("store operation");
        store
            .conn
            .execute(
                "UPDATE drafts SET modified_at = 200 WHERE id = ?1",
                [first.id().to_string()],
            )
            .expect("store operation");

        let by_modified = store
            .drafts(Scope::Inbox, Sort::default())
            .expect("store operation");
        assert_eq!(by_modified[0].id(), first.id());
        let by_created = store
            .drafts(
                Scope::Inbox,
                Sort {
                    key: SortKey::Created,
                    direction: SortDirection::Descending,
                },
            )
            .expect("store operation");
        assert_eq!(by_created[0].id(), second.id());
    }

    #[test]
    fn sort_compare_matches_query_order() {
        let store = store();
        // Repeated timestamps exercise the id tie-break.
        for (content, modified, accessed) in
            [("a", 100, 9), ("b", 101, 8), ("c", 100, 8), ("d", 101, 7)]
        {
            let draft = store
                .create_draft(content, Folder::Inbox, false)
                .expect("store operation");
            store
                .conn
                .execute(
                    "UPDATE drafts SET modified_at = ?2, accessed_at = ?3 WHERE id = ?1",
                    params![draft.id().to_string(), modified, accessed],
                )
                .expect("store operation");
        }
        for key in [SortKey::Created, SortKey::Modified, SortKey::Accessed] {
            for direction in [SortDirection::Ascending, SortDirection::Descending] {
                let sort = Sort { key, direction };
                let queried = store.drafts(Scope::Inbox, sort).expect("store operation");
                let mut sorted = queried.clone();
                sorted.sort_by(|a, b| sort.compare(a, b));
                assert_eq!(sorted, queried, "{sort:?}");
            }
        }
    }

    #[test]
    fn default_workspace_is_created_once_and_saved() {
        let store = store();
        let mut workspace = store.default_workspace().expect("store operation");
        assert_eq!(workspace.scope(), Scope::Inbox);

        workspace.set_scope(Scope::Archive);
        store.save_workspace(&workspace).expect("store operation");
        assert_eq!(
            store.default_workspace().expect("store operation"),
            workspace
        );
    }

    #[test]
    fn settings_round_trip() {
        let store = store();
        assert_eq!(
            store.setting("capture.buffer").expect("store operation"),
            None
        );
        store
            .set_setting("capture.buffer", "one")
            .expect("store operation");
        store
            .set_setting("capture.buffer", "two")
            .expect("store operation");
        assert_eq!(
            store
                .setting("capture.buffer")
                .expect("store operation")
                .as_deref(),
            Some("two")
        );
        store
            .remove_setting("capture.buffer")
            .expect("store operation");
        assert_eq!(
            store.setting("capture.buffer").expect("store operation"),
            None
        );
    }

    #[test]
    fn reopening_a_file_keeps_drafts() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("library.db");
        let id = Store::open(&path)
            .expect("store operation")
            .create_draft("persisted", Folder::Inbox, false)
            .expect("store operation")
            .id();

        let reopened = Store::open(&path).expect("store operation");
        assert_eq!(
            reopened
                .draft(id)
                .expect("store operation")
                .map(|d| d.content().to_owned()),
            Some("persisted".to_owned())
        );
    }

    #[test]
    fn widget_reads_the_last_commit_during_a_pending_write() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("library.db");
        let mut writer = Store::open(&path).expect("create library");
        writer
            .create_draft("saved", Folder::Inbox, false)
            .expect("seed");
        let tx = writer.conn.transaction().expect("begin");
        tx.execute("UPDATE drafts SET content = 'unfinished'", [])
            .expect("write");
        let reader = Store::open(&path).expect("read without waiting for the writer");
        assert_eq!(reader.inbox_count().expect("count"), 1);
        assert_eq!(reader.panel_titles().expect("titles")[0].1, "saved");
        tx.rollback().expect("rollback");
    }

    #[test]
    fn concurrent_first_opens_migrate_once() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("library.db");
        let openers: Vec<_> = (0..4)
            .map(|_| {
                let path = path.clone();
                std::thread::spawn(move || Store::open(&path).map(|_| ()))
            })
            .collect();
        for opener in openers {
            opener
                .join()
                .expect("opener thread")
                .expect("every process opens the library");
        }
    }

    #[test]
    fn newer_schema_is_refused() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("library.db");
        Connection::open(&path)
            .expect("store operation")
            .pragma_update(None, "user_version", 999)
            .expect("store operation");

        assert!(matches!(
            Store::open(&path),
            Err(StoreError::NewerSchema { found: 999, .. })
        ));
    }
}
