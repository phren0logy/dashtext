//! Outgoing captures only. No note, tag or link selects a destination.
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use dashtext_core::DraftId;
use sha2::Digest as _;
use sha2::Sha256;

use crate::paths::Paths;

fn queue_for(paths: &Paths, folder: &Path) -> Result<PathBuf> {
    ensure!(folder.is_absolute(), "choose an absolute folder path");
    // Resolve neither symlinks nor remote mounts before persisting a capture.
    let key = Sha256::digest(folder.as_os_str().as_encoded_bytes());
    let queue = paths
        .library()
        .with_file_name("okf-pending")
        .join(format!("{key:x}"));
    fs::create_dir_all(&queue)?;
    Ok(queue)
}

pub fn capture(paths: &Paths, folder: &Path, text: &str, source: Option<&str>) -> Result<String> {
    let note = if let Some(name) = source {
        let resource = format!("./{name}");
        render_note(text, &[], None, &[resource], true)?
    } else {
        render(text, &[], None, &[])?
    };
    let id = save(paths, folder, &note, false)?;
    Ok(format!("{id}.md"))
}

/// The outbox entry exists. Starting a new capture would duplicate it.
#[derive(Debug)]
pub struct Pending(DraftId);

impl std::fmt::Display for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pending {}.md. Retry in the same folder", self.0)
    }
}

pub fn save(paths: &Paths, folder: &Path, note: &str, offline: bool) -> Result<DraftId> {
    let queue = queue_for(paths, folder)?;
    let id = enqueue(&queue, note.as_bytes())?;
    if !offline {
        deliver(&queue, folder, id).context(Pending(id))?;
    }
    Ok(id)
}

fn ids(queue: &Path) -> Result<Vec<DraftId>> {
    let mut result = Vec::new();
    for entry in fs::read_dir(queue)? {
        let path = entry?.path();
        if let Some(id) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<DraftId>().ok())
            && path == queue.join(format!("{id}.pending"))
        {
            result.push(id);
        }
    }
    result.sort_unstable();
    Ok(result)
}

pub fn pending(paths: &Paths, folder: &Path) -> Result<usize> {
    Ok(ids(&queue_for(paths, folder)?)?.len())
}

pub fn retry(paths: &Paths, folder: &Path) -> Result<usize> {
    process(paths, folder, true, |_| {})
}

pub fn process(
    paths: &Paths,
    folder: &Path,
    retry: bool,
    mut report: impl FnMut(DraftId),
) -> Result<usize> {
    let queue = queue_for(paths, folder)?;
    let captures = ids(&queue)?;
    let mut failures = 0;
    let mut first = None;
    for &id in &captures {
        if retry && let Err(error) = deliver(&queue, folder, id) {
            failures += 1;
            first.get_or_insert((id, error));
            continue;
        }
        report(id);
    }
    if let Some((id, error)) = first {
        return Err(error).with_context(|| format!("{failures} still pending including {id}.md"));
    }
    Ok(captures.len())
}

pub fn render(
    body: &str,
    tags: &[String],
    resource: Option<&url::Url>,
    sources: &[String],
) -> Result<String> {
    render_note(body, tags, resource, sources, false)
}

pub(crate) fn render_note(
    body: &str,
    tags: &[String],
    resource: Option<&url::Url>,
    sources: &[String],
    proposal: bool,
) -> Result<String> {
    use std::fmt::Write as _;
    ensure!(!body.trim().is_empty(), "empty capture");
    for value in tags.iter().chain(sources) {
        ensure!(
            !value.trim().is_empty()
                && !value
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')),
            "expected single-line metadata"
        );
    }
    let mut note = String::from("---\ntype: Note\n");
    if proposal {
        note.push_str("status: draft\n");
    }
    if !tags.is_empty() {
        writeln!(note, "tags: {}", serde_json::to_string(tags)?)?;
    }
    if let Some(uri) = resource {
        writeln!(note, "resource: {}", serde_json::to_string(uri.as_str())?)?;
    }
    if !sources.is_empty() {
        note.push_str("sources:\n");
        for source in sources {
            writeln!(note, "  - resource: {}", serde_json::to_string(source)?)?;
        }
    }
    note.push_str("---\n");
    note.push_str(body);
    Ok(note)
}

fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn stage(dir: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new().suffix(".part").tempfile_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    verify(file.path(), bytes)?;
    Ok(file)
}

fn verify(path: &Path, bytes: &[u8]) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.len() == bytes.len() as u64 && fs::read(path)? == bytes,
        "file differs or is not a regular file; inspect before retrying"
    );
    Ok(())
}

fn enqueue(queue: &Path, bytes: &[u8]) -> Result<DraftId> {
    let id = DraftId::default();
    stage(queue, bytes)?.persist_noclobber(queue.join(format!("{id}.pending")))?;
    // Flush newly created queue components as well as the capture.
    for dir in queue.ancestors().take(3) {
        sync_dir(dir).context(Pending(id))?;
    }
    Ok(id)
}

// Closing the file is not enough: a program launched at that moment briefly
// holds a copy of it, and the next delivery would find the lock still taken.
struct Publishing(fs::File);

impl Drop for Publishing {
    fn drop(&mut self) {
        // Closing the file is the fallback when unlocking fails.
        let _result = self.0.unlock();
    }
}

// A disconnected provider can hang during metadata lookup. Bound outstanding
// remote I/O across GUI windows and CLI processes without blocking enqueue.
fn publication_lock(queue: &Path) -> Result<Publishing> {
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(
            queue
                .parent()
                .context("missing outbox")?
                .join(".publishing"),
        )?;
    lock.try_lock()
        .context("another folder delivery is in progress")?;
    Ok(Publishing(lock))
}

fn check_spelling(folder: &Path, filename: &str) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let name = entry?.file_name();
        if let Some(name) = name.to_str() {
            ensure!(
                name == filename || !name.eq_ignore_ascii_case(filename),
                "filename case collision; inspect the folder before retrying"
            );
        }
    }
    Ok(())
}

fn deliver(queue: &Path, folder: &Path, id: DraftId) -> Result<()> {
    let _lock = publication_lock(queue)?;
    let pending = queue.join(format!("{id}.pending"));
    ensure!(
        fs::symlink_metadata(&pending)?.is_file(),
        "invalid pending capture"
    );
    let bytes = fs::read(&pending)?;
    let filename = format!("{id}.md");
    check_spelling(folder, &filename)?;
    let target = folder.join(&filename);
    if let Err(error) = fs::symlink_metadata(&target) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(error.into());
        }
        let staged = stage(folder, &bytes).context("could not stage in destination")?;
        // A hard link creates a new directory entry or fails. Never fall back
        // to a replacing rename or truncate-capable direct write.
        if let Err(err) = fs::hard_link(staged.path(), &target)
            && err.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(err).context("safe publication unavailable");
        }
    }
    sync_dir(folder)?;
    check_spelling(folder, &filename)?;
    verify(&target, &bytes)?;
    fs::remove_file(pending)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_keeps_exact_markdown_and_quotes_untrusted_metadata() {
        let body = "---\r\nx-unknown: nested\r\n---\r\nβ  \n";
        assert_eq!(
            render(body, &[], None, &[]).expect("note"),
            format!("---\ntype: Note\n---\n{body}")
        );
        assert!(render(body, &["a\n---".into()], None, &[]).is_err());
        assert!(render("  ", &[], None, &[]).is_err());
        let uri = url::Url::parse("https://example.com/card").expect("uri");
        let result = render(
            body,
            &["a,b".into(), "true".into()],
            Some(&uri),
            &["../source.md".into()],
        )
        .expect("note");
        assert_eq!(
            result,
            format!(
                "---\ntype: Note\ntags: [\"a,b\",\"true\"]\nresource: \"https://example.com/card\"\nsources:\n  - resource: \"../source.md\"\n---\n{body}"
            )
        );
    }

    #[test]
    fn ambiguous_completion_and_conflicts_preserve_existing_notes() {
        let private = tempfile::tempdir().expect("private");
        let queue = tempfile::tempdir_in(private.path()).expect("queue");
        let folder = tempfile::tempdir().expect("folder");
        let bytes = b"---\ntype: Note\n---\nbody";
        let id = enqueue(queue.path(), bytes).expect("enqueue");
        let pending = queue.path().join(format!("{id}.pending"));
        let target = folder.path().join(format!("{id}.md"));
        let variant = folder.path().join(format!("{id}.MD"));
        fs::write(&variant, bytes).expect("case variant");
        assert!(deliver(queue.path(), folder.path(), id).is_err());
        assert!(pending.exists());
        fs::remove_file(variant).expect("remove variant");
        let old = b"---\ntype: Note\nx-nested: [true]\n---\nchanged";
        fs::write(&target, old).expect("conflict");
        assert!(deliver(queue.path(), folder.path(), id).is_err());
        assert_eq!(fs::read(&target).expect("read"), old);
        assert_eq!(fs::read(&pending).expect("pending"), bytes);
        // Simulate a crash after publication but before clearing the queue.
        fs::write(&target, bytes).expect("already delivered");
        deliver(queue.path(), folder.path(), id).expect("acknowledge");
        assert!(!pending.exists());
        assert_eq!(folder.path().read_dir().expect("list").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn matching_symlink_cannot_acknowledge_a_capture() {
        let private = tempfile::tempdir().expect("private");
        let dir = tempfile::tempdir_in(private.path()).expect("fixture");
        let id = enqueue(dir.path(), b"test").expect("enqueue");
        let pending = dir.path().join(format!("{id}.pending"));
        std::os::unix::fs::symlink(&pending, dir.path().join(format!("{id}.md"))).expect("link");
        assert!(deliver(dir.path(), dir.path(), id).is_err());
        assert!(pending.exists());
    }
}

#[cfg(test)]
mod workflow {
    use super::*;

    #[test]
    fn only_a_queued_capture_suggests_retry() {
        let home = tempfile::tempdir().expect("home");
        let paths = Paths::in_dir(home.path());
        let folder = home.path().join("Inbox");
        let failure = capture(&paths, &folder, " ", None).expect_err("blank capture");
        assert!(!failure.is::<Pending>());
        let offline = capture(&paths, &folder, "first", None).expect_err("offline");
        assert!(offline.is::<Pending>());
        assert_eq!(pending(&paths, &folder).expect("count"), 1);
    }

    #[test]
    fn busy_provider_leaves_new_captures_available_for_retry() {
        let home = tempfile::tempdir().expect("home");
        let paths = Paths::in_dir(home.path());
        let folder = home.path().join("Inbox");
        fs::create_dir(&folder).expect("inbox");
        let lock = publication_lock(&queue_for(&paths, &folder).expect("queue")).expect("lock");
        assert!(capture(&paths, &folder, "new", None).is_err());
        assert_eq!(pending(&paths, &folder).expect("count"), 1);
        assert_eq!(folder.read_dir().expect("list").count(), 0);
        drop(lock);
        assert_eq!(retry(&paths, &folder).expect("retry"), 1);
    }

    #[test]
    fn a_program_launched_during_delivery_does_not_keep_the_lock() {
        let home = tempfile::tempdir().expect("home");
        let queue = home.path().join("queue");
        let lock = publication_lock(&queue).expect("lock");
        let inherited = lock.0.try_clone().expect("copy held by a new process");
        drop(lock);
        publication_lock(&queue).expect("released");
        drop(inherited);
    }

    #[test]
    fn offline_capture_retries_only_its_folder_and_preserves_conflicts() {
        let home = tempfile::tempdir().expect("fixture");
        let paths = Paths::in_dir(home.path());
        let folder = home.path().join("Inbox");
        assert!(capture(&paths, &folder, "β  \n", None).is_err());
        assert_eq!(pending(&paths, &folder).expect("count"), 1);
        assert_eq!(retry(&paths, home.path()).expect("other"), 0);
        fs::create_dir(&folder).expect("mount");
        let id = save(&paths, &folder, "other", true).expect("queue");
        let conflict = folder.join(format!("{id}.md"));
        fs::write(&conflict, "existing").expect("conflict");
        assert!(retry(&paths, &folder).is_err());
        assert_eq!(pending(&paths, &folder).expect("remaining"), 1);
        assert_eq!(fs::read_to_string(conflict).expect("existing"), "existing");
        assert_eq!(folder.read_dir().expect("list").count(), 2);
        let name = capture(&paths, &folder, "new", None).expect("online");
        assert_eq!(
            fs::read_to_string(folder.join(name)).expect("new"),
            "---\ntype: Note\n---\nnew"
        );
        assert!(!paths.library().exists());
    }
}
