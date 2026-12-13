//! Plain Markdown files with optional metadata. Never interpret draft content as markup
//! for metadata: even a leading YAML block is part of the user's text.
use std::fs;
use std::io;
use std::io::Write as _;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::Deserialize;
use serde::Serialize;

use crate::Draft;
use crate::DraftId;
use crate::Folder;
use crate::Timestamp;

#[derive(Serialize, Deserialize)]
struct Metadata {
    id: String,
    created_at: i64,
    modified_at: i64,
    archived: bool,
    flagged: bool,
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_url: Option<String>,
}

fn write(path: &Path, bytes: &[u8], created: &mut Vec<std::path::PathBuf>) -> io::Result<()> {
    let mut opts = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut file = opts.create_new(true).write(true).open(path)?;
    created.push(path.to_owned());
    file.write_all(bytes)?;
    file.sync_all()
}

/// Create a new export directory. Refuse to overwrite any previous export.
pub fn export_markdown(dir: &Path, drafts: &[Draft]) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    let mut created = Vec::new();
    let result = write_export(dir, drafts, &mut created);
    if result.is_err() {
        for file in created {
            _ = fs::remove_file(file);
        }
        // Never recursively remove files we didn't create.
        _ = fs::remove_dir(dir);
    }
    result
}

fn write_export(
    dir: &Path,
    drafts: &[Draft],
    created: &mut Vec<std::path::PathBuf>,
) -> io::Result<()> {
    for draft in drafts {
        let path = dir.join(format!("{}.md", draft.id));
        let metadata = Metadata {
            id: draft.id.to_string(),
            created_at: draft.created_at.as_millis(),
            modified_at: draft.modified_at.as_millis(),
            archived: draft.folder == Folder::Archive,
            flagged: draft.flagged,
            tags: draft.tags.clone(),
            source: draft.source.clone(),
            source_url: draft.source_url.clone(),
        };
        write(&path, draft.content.as_bytes(), created)?;
        write(
            &path.with_extension("dashtext.json"),
            &serde_json::to_vec_pretty(&metadata)?,
            created,
        )?;
    }
    Ok(())
}

pub struct ImportDraft {
    pub(crate) draft: Draft,
    pub(crate) plain: bool,
}

/// Read all files before starting the import transaction. Ignore symbolic links.
pub fn read_markdown(path: &Path) -> io::Result<Vec<ImportDraft>> {
    let mut files = Vec::new();
    let mut pending = vec![path.to_path_buf()];
    while let Some(file) = pending.pop() {
        let kind = fs::symlink_metadata(&file)?.file_type();
        if kind.is_dir() {
            for entry in fs::read_dir(file)? {
                pending.push(entry?.path());
            }
        } else if kind.is_file()
            && file.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
            })
        {
            files.push(file);
        }
    }
    files.sort();
    let mut drafts = Vec::new();
    for file in files {
        let content = fs::read_to_string(&file)?;
        let sidecar = file.with_extension("dashtext.json");
        let metadata = match fs::symlink_metadata(&sidecar) {
            Ok(info) if info.is_file() => {
                Some(serde_json::from_slice::<Metadata>(&fs::read(sidecar)?)?)
            }
            Ok(_) => return Err(io::Error::other("Expected a regular metadata file")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if metadata.is_none() && content.trim().is_empty() {
            continue;
        }
        let now = Timestamp::now();
        let modified = fs::metadata(&file)?
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|t| i64::try_from(t.as_millis()).ok())
            .map_or(now, Timestamp::from_millis);
        let mut draft = Draft {
            id: DraftId::new(),
            content,
            folder: Folder::Inbox,
            flagged: false,
            created_at: modified,
            modified_at: modified,
            accessed_at: now,
            trashed_at: None,
            tags: Vec::new(),
            source: None,
            source_url: None,
        };
        let plain = metadata.is_none();
        if let Some(meta) = metadata {
            draft.id = meta.id.parse().map_err(io::Error::other)?;
            draft.created_at = Timestamp::from_millis(meta.created_at);
            draft.modified_at = Timestamp::from_millis(meta.modified_at);
            if meta.archived {
                draft.folder = Folder::Archive;
            }
            draft.flagged = meta.flagged;
            draft.source = meta.source;
            draft.source_url = meta.source_url;
            draft.tags = crate::parse_tags(&meta.tags.join(","));
        }
        drafts.push(ImportDraft { draft, plain });
    }
    Ok(drafts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scope;
    use crate::Sort;
    use crate::Store;
    #[test]
    fn round_trip_preserves_ids_metadata_and_identical_drafts() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("export");
        let store = Store::open(&dir.path().join("original")).expect("store");
        let text = "---\nplain text\n---\nβ  \n";
        let tagged = store
            .create_tagged(text, Folder::Archive, true, "Work/Today, home")
            .expect("draft");
        store
            .create_draft(text, Folder::Inbox, false)
            .expect("draft");
        let drafts = store.drafts(Scope::All, Sort::default()).expect("read");
        export_markdown(&path, &drafts).expect("export");
        assert!(export_markdown(&path, &drafts).is_err());
        let files = read_markdown(&path).expect("read");
        let other = Store::open(&dir.path().join("copy")).expect("store");
        assert_eq!(other.import_drafts(&files).expect("import"), 2);
        assert_eq!(other.import_drafts(&files).expect("duplicate"), 0);
        let copy = other.draft(tagged.id()).expect("read").expect("tagged");
        assert_eq!(copy.tags(), tagged.tags());
        assert!(copy.is_flagged());
        assert_eq!(copy.folder(), Folder::Archive);
        assert_eq!(copy.content(), text);
        assert_eq!(copy.modified_at(), tagged.modified_at());
        fs::write(path.join("000.md"), "extra").expect("write");
        fs::write(path.join(format!("{}.md", tagged.id())), "changed").expect("change");
        assert!(
            other
                .import_drafts(&read_markdown(&path).expect("read"))
                .is_err()
        );
        assert_eq!(other.counts().expect("counts").get(Scope::All), 2);
    }

    #[test]
    fn preview_and_keep_both_are_repeatable_and_leave_local_versions_alone() {
        use crate::ConflictPolicy;
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("export");
        let store = Store::open(&dir.path().join("library.db")).expect("store");
        let original = store
            .create_tagged("Original", Folder::Archive, true, "work")
            .expect("original");
        export_markdown(&path, std::slice::from_ref(&original)).expect("export");
        fs::write(path.join(format!("{}.md", original.id())), "Edited").expect("edit");
        fs::write(path.join("new.md"), "New").expect("new");
        fs::write(path.join("same.md"), "New").expect("duplicate");
        // A plain copy of the conflict must not sneak in when the user skips it.
        fs::write(path.join("000.md"), "Edited").expect("plain copy");
        let files = read_markdown(&path).expect("read");
        let preview = store.preview_import(&files).expect("preview");
        assert_eq!(preview.conflicts, [original.id()]);
        assert_eq!((preview.new, preview.duplicates), (1, 2));
        assert_eq!(store.counts().expect("counts").get(Scope::All), 1);
        assert_eq!(
            store
                .import_with_policy(&files, ConflictPolicy::Skip)
                .expect("skip"),
            1
        );
        assert_eq!(
            store
                .import_with_policy(&files, ConflictPolicy::KeepBoth)
                .expect("keep"),
            1
        );
        assert_eq!(
            store
                .import_with_policy(&files, ConflictPolicy::KeepBoth)
                .expect("retry"),
            0
        );
        assert_eq!(store.draft(original.id()).expect("read"), Some(original));
        let all = store.drafts(Scope::Archive, Sort::default()).expect("read");
        assert!(
            all.iter()
                .any(|d| d.content() == "Edited" && d.has_tag("work") && d.is_flagged())
        );
    }

    #[test]
    fn export_failure_removes_only_its_new_files() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("export");
        let store = Store::open(&dir.path().join("library.db")).expect("store");
        let draft = store
            .create_draft("test", Folder::Inbox, false)
            .expect("draft");
        assert!(export_markdown(&path, &[draft.clone(), draft]).is_err());
        assert!(!path.exists());
        fs::create_dir(&path).expect("folder");
        fs::write(path.join("user.md"), "existing").expect("file");
        assert!(export_markdown(&path, &[]).is_err());
        assert_eq!(
            fs::read_to_string(path.join("user.md")).expect("read"),
            "existing"
        );
    }
}
