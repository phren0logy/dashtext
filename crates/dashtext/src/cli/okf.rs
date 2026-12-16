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

use super::Invocation;
use super::Paths;

#[derive(Debug, clap::Args)]
pub(super) struct Args {
    /// Existing destination directory. Defaults to `DASHTEXT_OKF_FOLDER`.
    #[arg(long)]
    folder: Option<PathBuf>,
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Debug, clap::Subcommand)]
enum Operation {
    /// Save locally first, then try to publish one new Note.
    Capture {
        /// Queue locally without touching the destination until retry.
        #[arg(long)]
        offline: bool,
        /// One tag per option. Commas are literal.
        #[arg(long)]
        tag: Vec<String>,
        /// URI of the item described by the note.
        #[arg(long)]
        resource: Option<url::Url>,
        /// Provenance only. Never fetched.
        #[arg(long)]
        source: Vec<String>,
        /// Markdown body. Omit to read exact UTF-8 stdin.
        text: Vec<String>,
    },
    /// List pending filenames for this folder without contacting it.
    Pending,
    /// Retry pending captures for this folder without overwriting files.
    Retry,
}

impl Args {
    pub(super) fn run(self, paths: &Paths) -> Result<Invocation> {
        let folder = self
            .folder
            .or_else(|| std::env::var_os("DASHTEXT_OKF_FOLDER").map(PathBuf::from))
            .context("choose an OKF folder with --folder or DASHTEXT_OKF_FOLDER")?;
        ensure!(!folder.as_os_str().is_empty(), "empty OKF folder");
        let folder = std::path::absolute(folder)?;
        // Never canonicalize or contact the destination before the durable write.
        let key = Sha256::digest(folder.as_os_str().as_encoded_bytes());
        let queue = paths
            .library()
            .with_file_name("okf-pending")
            .join(format!("{key:x}"));
        fs::create_dir_all(&queue)?;
        match self.operation {
            Operation::Capture {
                offline,
                tag,
                resource,
                source,
                text,
            } => {
                let body = super::read_input(&text, true)?;
                let note = render(&body, &tag, resource.as_ref(), &source)?;
                let id = enqueue(&queue, note.as_bytes())?;
                if offline {
                    println!("pending {id}.md");
                    return Ok(Invocation::Done);
                }
                deliver(&queue, &folder, id).with_context(|| {
                    format!("pending {id}.md; use okf retry with the same folder")
                })?;
                println!("{id}.md");
            }
            Operation::Pending | Operation::Retry => {
                let mut failures = 0;
                for entry in fs::read_dir(&queue)? {
                    let path = entry?.path();
                    let Some(id) = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .and_then(|s| s.parse::<DraftId>().ok())
                    else {
                        continue;
                    };
                    if path != queue.join(format!("{id}.pending")) {
                        continue;
                    }
                    if matches!(self.operation, Operation::Retry)
                        && let Err(err) = deliver(&queue, &folder, id)
                    {
                        eprintln!("pending {id}.md: {err:#}");
                        failures += 1;
                        continue;
                    }
                    println!("{id}.md");
                }
                ensure!(failures == 0, "{failures} capture(s) still pending");
            }
        }
        Ok(Invocation::Done)
    }
}

fn render(
    body: &str,
    tags: &[String],
    resource: Option<&url::Url>,
    sources: &[String],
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
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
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
        sync_dir(dir)?;
    }
    Ok(id)
}

fn deliver(queue: &Path, folder: &Path, id: DraftId) -> Result<()> {
    let pending = queue.join(format!("{id}.pending"));
    ensure!(
        fs::symlink_metadata(&pending)?.is_file(),
        "invalid pending capture"
    );
    let bytes = fs::read(&pending)?;
    let target = folder.join(format!("{id}.md"));
    if !target.try_exists()? {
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
        let queue = tempfile::tempdir().expect("queue");
        let folder = tempfile::tempdir().expect("folder");
        let bytes = b"---\ntype: Note\n---\nbody";
        let id = enqueue(queue.path(), bytes).expect("enqueue");
        let pending = queue.path().join(format!("{id}.pending"));
        let target = folder.path().join(format!("{id}.md"));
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
        let dir = tempfile::tempdir().expect("fixture");
        let id = enqueue(dir.path(), b"test").expect("enqueue");
        let pending = dir.path().join(format!("{id}.pending"));
        std::os::unix::fs::symlink(&pending, dir.path().join(format!("{id}.md"))).expect("link");
        assert!(deliver(dir.path(), dir.path(), id).is_err());
        assert!(pending.exists());
    }
}
