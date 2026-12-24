//! Explicit, revision-checked writes for standalone UTF-8 Markdown documents.
use std::fs;
use std::io::Read as _;
use std::io::Write as _;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use markdown::mdast::Node;
use tempfile::NamedTempFile;

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const BOM: &str = "\u{feff}";

#[derive(PartialEq, Eq)]
pub struct MarkdownFile {
    path: PathBuf,
    original: String,
}

fn read(path: &Path) -> Result<String> {
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_file(), "Choose a regular Markdown file, not a link");
    ensure!(
        meta.len() <= MAX_BYTES as u64,
        "Markdown file exceeds 8 MiB"
    );
    let mut text = String::new();
    fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .context("Expected UTF-8 Markdown")?;
    validate(&text)?;
    Ok(text)
}

fn validate(text: &str) -> Result<()> {
    ensure!(text.len() <= MAX_BYTES, "Markdown file exceeds 8 MiB");
    ensure!(!text.contains('\0'), "Unexpected NUL in Markdown");
    Ok(())
}

// Check the destination by name, not the handle returned by persist. Another
// writer can replace the path while that handle still points to our bytes.
fn verify_saved(path: &Path, expected: &str) -> Result<()> {
    let actual = read(path)
        .context("Could not verify the saved file. Check the destination before retrying.")?;
    ensure!(
        actual == expected,
        "File changed immediately after saving. Compare your edits with a freshly opened copy."
    );
    Ok(())
}

// Flatpak's document portal and some network mounts have no file locks. The
// revision checks around the save still apply there. A lock that another
// program holds, or any other failure, must stop the save.
#[cfg(unix)]
fn held(lock: std::result::Result<(), fs::TryLockError>) -> Result<()> {
    match lock {
        Err(fs::TryLockError::Error(err)) if err.kind() == std::io::ErrorKind::Unsupported => {
            Ok(())
        }
        other => other.context("File is busy"),
    }
}

impl MarkdownFile {
    fn check_extension(path: &Path) -> Result<()> {
        ensure!(
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(
                    |ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
                ),
            "Choose a .md or .markdown file"
        );
        Ok(())
    }

    /// Save As only creates a new destination. Never replace a file that the
    /// editor has not opened and checked against its original revision.
    pub fn save_as(&self, path: &Path, text: &str) -> Result<Self> {
        Self::check_extension(path)?;
        let path = std::path::absolute(path)?;
        let mut original = self.convert_lines(text).unwrap_or_else(|_| text.to_owned());
        if self.original.starts_with(BOM) {
            original.insert(0, '\u{feff}');
        }
        validate(&original)?;
        let mut staged = NamedTempFile::new_in(path.parent().context("Missing folder")?)?;
        staged.write_all(original.as_bytes())?;
        staged.as_file().sync_all()?;
        staged
            .persist_noclobber(&path)
            // Keep the plain I/O error, so callers can tell an existing file apart.
            .map_err(|err| err.error)
            .context("Choose a new file name in a writable folder")?;
        verify_saved(&path, &original)?;
        Ok(Self { path, original })
    }

    /// The path distinguishes documents with the same name in different folders.
    #[must_use]
    pub fn snapshot_prefix(&self) -> String {
        let stem: String = self
            .path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '-')
            .take(32)
            .collect();
        let key = crate::draft::content_digest(self.path.as_os_str().as_encoded_bytes());
        format!("before-{stem}-{}-", &key[..24])
    }

    pub fn open(path: &Path) -> Result<Self> {
        Self::check_extension(path)?;
        let path = std::path::absolute(path)?;
        let original = read(&path)?;
        Ok(Self { path, original })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn text(&self) -> &str {
        self.original.strip_prefix(BOM).unwrap_or(&self.original)
    }

    #[must_use]
    pub fn revision(&self) -> String {
        crate::draft::content_digest(self.original.as_bytes())
    }

    /// Convert the editor's LF text back to the document's line endings.
    pub fn save_editor_text(&mut self, text: &str, recovery_dir: &Path) -> Result<()> {
        let converted = self.convert_lines(text)?;
        self.save(&converted, recovery_dir)
    }

    fn convert_lines(&self, text: &str) -> Result<String> {
        let normalized = text.replace("\r\n", "\n");
        ensure!(!normalized.contains('\r'), "Unsupported carriage return");
        let old = self.text().replace("\r\n", "");
        ensure!(!old.contains('\r'), "Unsupported carriage return in file");
        if self.text().contains("\r\n") {
            ensure!(
                !old.contains('\n'),
                "Mixed line endings. Save a separate copy."
            );
            return Ok(normalized.replace('\n', "\r\n"));
        }
        Ok(normalized)
    }

    /// Snapshot the exact preimage before replacing a file. Cooperating writers
    /// lock the original. Also re-read the path immediately before the rename
    /// to catch external edits (not a distributed lock or filesystem CAS).
    pub fn save(&mut self, text: &str, recovery_dir: &Path) -> Result<()> {
        self.save_with_snapshot(text, recovery_dir).map(|_| ())
    }

    /// Return the local recovery file, or None for an unchanged document.
    pub fn save_with_snapshot(
        &mut self,
        text: &str,
        recovery_dir: &Path,
    ) -> Result<Option<PathBuf>> {
        self.save_checked(text, recovery_dir, verify_saved)
    }

    fn save_checked(
        &mut self,
        text: &str,
        recovery_dir: &Path,
        verify: impl FnOnce(&Path, &str) -> Result<()>,
    ) -> Result<Option<PathBuf>> {
        let next = if self.original.starts_with(BOM) {
            format!("{BOM}{text}")
        } else {
            text.to_owned()
        };
        validate(&next)?;
        let path = self.path();
        let changed = "File changed on disk. Compare your edits with a freshly opened copy.";
        ensure!(read(path)? == self.original, changed);
        if next == self.original {
            return Ok(None);
        }
        let mut options = fs::File::options();
        options.read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            // Allow reads and our replacement rename, deny competing writers.
            options.share_mode(0x1 | 0x4);
        }
        let lock = options.open(path)?;
        // Windows locks also block our own second read through a fresh handle.
        #[cfg(unix)]
        held(lock.try_lock())?;
        let metadata = lock.metadata()?;
        ensure!(!metadata.permissions().readonly(), "File is read-only");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            ensure!(metadata.nlink() == 1, "Cannot replace a hard-linked file");
        }
        let mut staged = NamedTempFile::new_in(path.parent().context("Missing folder")?)?;
        staged.write_all(next.as_bytes())?;
        staged.as_file().set_permissions(metadata.permissions())?;
        staged.as_file().sync_all()?;

        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder.recursive(true).create(recovery_dir)?;
        let mut backup = tempfile::Builder::new()
            .prefix(&self.snapshot_prefix())
            .suffix(".md")
            .tempfile_in(recovery_dir)?;
        backup.write_all(self.original.as_bytes())?;
        backup.as_file().sync_all()?;
        let (_, snapshot) = backup.keep()?;
        ensure!(read(path)? == self.original, changed);
        // MoveFileEx may deny replacement while the destination is still open.
        #[cfg(windows)]
        drop(lock);
        staged.persist(path)?;
        // On failure keep the recovery snapshot and the last confirmed
        // revision. Rolling back the path could overwrite a newer edit.
        verify(path, &next)?;
        self.original = next;
        Ok(Some(snapshot))
    }
}

/// A top-level Markdown heading, including its subsections. Offsets exclude BOM.
#[derive(Debug, serde::Serialize)]
pub struct Section {
    title: String,
    depth: u8,
    line: usize,
    range: Range<usize>,
}

#[must_use]
pub fn sections(text: &str) -> Vec<Section> {
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.frontmatter = true;
    let Ok(Node::Root(root)) = markdown::to_mdast(text, &options) else {
        return Vec::new();
    };
    let mut sections = Vec::<Section>::new();
    let mut parents = Vec::<usize>::new();
    for node in &root.children {
        if let Node::Heading(h) = node
            && let Some(pos) = &h.position
        {
            while let Some(&i) = parents.last()
                && sections[i].depth >= h.depth
            {
                sections[i].range.end = pos.start.offset;
                parents.pop();
            }
            parents.push(sections.len());
            sections.push(Section {
                title: node
                    .to_string()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                depth: h.depth,
                line: pos.start.line,
                range: pos.start.offset..text.len(),
            });
        }
    }
    sections
}

#[must_use]
pub fn section_at(text: &str, offset: usize) -> Option<Range<usize>> {
    if !text.is_char_boundary(offset) {
        return None;
    }
    sections(text)
        .into_iter()
        .rev()
        .find(|s| s.range.start <= offset)
        .map(|s| s.range)
}

impl MarkdownFile {
    /// Identify an exact occurrence within an exact outline. A line alone is
    /// never a persistent identifier across edits.
    pub fn section(&self, revision: &str, line: usize) -> Result<Range<usize>> {
        ensure!(
            revision == self.revision(),
            "File changed. Read the outline again."
        );
        sections(self.text())
            .into_iter()
            .find(|s| s.line == line)
            .map(|s| s.range)
            .context("No section starts at that line")
    }

    /// Replace the heading and its descendants, leaving everything else intact.
    pub fn with_section(&self, revision: &str, line: usize, replacement: &str) -> Result<String> {
        let range = self.section(revision, line)?;
        let replacement = self.convert_lines(replacement)?;
        ensure!(
            range.end == self.text().len() || replacement.is_empty() || replacement.ends_with('\n'),
            "End the replacement with a newline before the next heading"
        );
        let mut next = self.text().to_owned();
        next.replace_range(range, &replacement);
        validate(&next)?;
        Ok(next)
    }
}

#[cfg(test)]
#[allow(clippy::panic_in_result_fn)] // Tests use ? for fixture I/O and assertions for behavior.
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn only_a_filesystem_without_locks_may_skip_the_lock() {
        #[cfg(target_os = "linux")]
        use std::io::Error;
        use std::io::ErrorKind;
        assert!(held(Ok(())).is_ok());
        // Linux reports ENOSYS from the document portal.
        #[cfg(target_os = "linux")]
        assert_eq!(Error::from_raw_os_error(38).kind(), ErrorKind::Unsupported);
        assert!(held(Err(fs::TryLockError::Error(ErrorKind::Unsupported.into()))).is_ok());
        assert!(held(Err(fs::TryLockError::WouldBlock)).is_err());
        for kind in [ErrorKind::PermissionDenied, ErrorKind::Other] {
            assert!(held(Err(fs::TryLockError::Error(kind.into()))).is_err());
        }
    }

    #[test]
    fn save_as_never_clobbers_and_scopes_history_to_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("note.md");
        let other = dir.path().join("other");
        fs::create_dir(&other)?;
        let dest = other.join("note.md");
        fs::write(&source, "\u{feff}first\r\n")?;
        let file = MarkdownFile::open(&source)?;
        let copy = file.save_as(&dest, "second\n")?;
        assert_ne!(file.snapshot_prefix(), copy.snapshot_prefix());
        let refused = file.save_as(&dest, "changed").err().context("replaced")?;
        assert_eq!(
            refused
                .downcast_ref::<std::io::Error>()
                .map(std::io::Error::kind),
            Some(std::io::ErrorKind::AlreadyExists)
        );
        assert!(file.save_as(&dest.with_extension("txt"), "bad").is_err());
        assert_eq!(fs::read_to_string(dest)?, "\u{feff}second\r\n");
        assert_eq!(copy.revision(), MarkdownFile::open(copy.path())?.revision());
        assert_eq!(fs::read_to_string(source)?, "\u{feff}first\r\n");
        Ok(())
    }

    #[test]
    fn section_occurrence_and_snapshot() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("note.md");
        let recovery = dir.path().join("backup");
        let prefix = "\u{feff}---\r\nextra: café\r\n# hidden\r\n---\r\n# 🌱\r\n## Same\r\n~~~\r\n# example\r\n~~~\r\n";
        let suffix = "## Next\r\n<!-- keep -->  ";
        let original = format!("{prefix}## Same\r\nold\r\n### Nested\r\n{suffix}");
        fs::write(&path, &original)?;
        let mut file = MarkdownFile::open(&path)?;
        let revision = file.revision();
        let outline = sections(file.text());
        assert_eq!(
            outline.iter().map(|s| s.line).collect::<Vec<_>>(),
            [5, 6, 10, 12, 13]
        );
        assert_eq!(
            section_at(file.text(), file.text().find("old").context("missing")?),
            Some(file.section(&revision, 10)?)
        );
        assert!(file.section(&revision, 8).is_err());
        assert!(file.with_section(&revision, 10, "no newline").is_err());
        let next = file.with_section(&revision, 10, "## Same\nnew\n")?;
        file.save(&next, &recovery)?;
        assert_eq!(file.revision(), MarkdownFile::open(&path)?.revision());
        assert_eq!(file.save_with_snapshot(&next, &recovery)?, None);
        assert_eq!(
            fs::read_to_string(&path)?,
            format!("{prefix}## Same\r\nnew\r\n{suffix}")
        );
        assert!(file.section(&revision, 10).is_err());
        let snapshot = recovery.read_dir()?.next().context("no backup")??.path();
        assert_eq!(fs::read_to_string(snapshot)?, original);
        Ok(())
    }

    #[test]
    fn post_save_replacement_or_removal_preserves_recovery_and_revision() -> Result<()> {
        for replacement in [Some("peer\r\n"), None] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("file.md");
            let recovery = dir.path().join("backup");
            let original = "\u{feff}base\r\n";
            fs::write(&path, original)?;
            let mut file = MarkdownFile::open(&path)?;
            let revision = file.revision();
            let result = file.save_checked("mine\r\n", &recovery, |dest, expected| {
                assert_eq!(fs::read_to_string(dest)?, "\u{feff}mine\r\n");
                fs::remove_file(dest)?;
                if let Some(peer) = replacement {
                    fs::write(dest, peer)?;
                }
                verify_saved(dest, expected)
            });
            assert!(result.is_err());
            assert_eq!(file.revision(), revision);
            assert!(file.save("retry", &recovery).is_err());
            if let Some(peer) = replacement {
                assert_eq!(fs::read_to_string(&path)?, peer);
            } else {
                assert!(!path.try_exists()?);
            }
            let snapshot = recovery.read_dir()?.next().context("no backup")??.path();
            assert_eq!(fs::read_to_string(snapshot)?, original);
        }
        Ok(())
    }

    #[test]
    fn stale_or_unrecoverable_saves_leave_original_alone() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("file.markdown");
        fs::write(&path, "# One\n# Two")?;
        let mut file = MarkdownFile::open(&path)?;
        assert!(file.save("oops", &path).is_err());
        assert_eq!(fs::read_to_string(&path)?, "# One\n# Two");
        fs::write(&path, "# One\n# Six")?;
        assert!(file.save("oops", dir.path()).is_err());
        assert_eq!(fs::read_to_string(&path)?, "# One\n# Six");
        fs::remove_file(&path)?;
        assert!(file.save("oops", dir.path()).is_err());
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn reject_links_binary_and_line_ending_loss() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("file.md");
        fs::write(&path, "one\r\ntwo\n")?;
        let mut file = MarkdownFile::open(&path)?;
        assert!(file.save_editor_text("changed\n", dir.path()).is_err());
        #[cfg(unix)]
        {
            let link = dir.path().join("link.md");
            std::os::unix::fs::symlink(&path, &link)?;
            assert!(MarkdownFile::open(&link).is_err());
        }
        fs::write(&path, "a\0b")?;
        assert!(MarkdownFile::open(&path).is_err());
        Ok(())
    }
}
