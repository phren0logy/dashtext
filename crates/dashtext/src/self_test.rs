//! Fixed, headless scenarios using only private temporary files. Never start
//! the application, sync workers, instance client, or user-defined actions.
use std::fs;
use std::io::Write as _;

use anyhow::Context as _;
use anyhow::ensure;
use dashtext_core::Folder;
use dashtext_core::Store;
use dashtext_core::SyncState;
use dashtext_core::markdown_file::MarkdownFile;
use dashtext_core::markdown_file::section_at;

use crate::lines::Transform;

pub(super) fn run() -> anyhow::Result<()> {
    let mut passed = Vec::new();
    let result = exercise(&mut passed);
    let report = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
        "ok": result.is_ok(),
        "passed": passed,
        "not_tested": ["desktop_ui", "keyboard", "preview", "peer_sync"],
        "error": result.as_ref().err().map(|error| format!("{error:#}")),
    });
    writeln!(std::io::stdout().lock(), "{report}")?;
    result
}

fn exercise(passed: &mut Vec<&'static str>) -> anyhow::Result<()> {
    const TEXT: &str = "# Café\r\n- [ ] seed swap\r\n```\r\n- [ ] example\r\n```";
    let root = tempfile::tempdir()?;
    let path = root.path().join("library.db");
    Store::open(&path)?.stash_capture(TEXT, "garden", true)?;
    let mut store = Store::open(&path)?;
    let (text, tags, flagged) = store.capture_state()?;
    ensure!(
        text == TEXT && tags == "garden" && flagged,
        "capture recovery"
    );
    let draft = store.commit_capture(&text, &tags, flagged)?;
    let id = draft.id();
    ensure!(
        draft.folder() == Folder::Inbox
            && draft.is_flagged()
            && draft.tags() == ["garden"]
            && draft.content() == TEXT
            && store.capture_state()? == Default::default(),
        "capture commit"
    );
    passed.push("capture_reopen");

    let edited = Transform::ToggleTasks.apply(TEXT);
    ensure!(
        edited == TEXT.replacen("[ ]", "[x]", 1),
        "Markdown task boundaries"
    );
    let hash = draft.content_hash();
    store.replace_content_if_hash(id, &hash, &edited)?;
    ensure!(
        store.replace_content_if_hash(id, &hash, "stale").is_err(),
        "accepted stale edit"
    );
    ensure!(
        store.draft(id)?.is_some_and(|d| d.content() == edited),
        "lost guarded edit"
    );
    passed.push("guarded_markdown_edit");

    ensure!(
        store.move_to(id, Folder::Trash)?.folder() == Folder::Trash && store.inbox_count()? == 0,
        "trash"
    );
    ensure!(
        store.move_to(id, Folder::Inbox)?.content() == edited && store.inbox_count()? == 1,
        "restore from trash"
    );
    passed.push("trash_restore");

    // Seed a local conflict through the normal projection API. No transport
    // starts, and the synthetic checkpoint is never exchanged with a peer.
    store.sync_init()?;
    let mut blank = store.sync_draft(id)?.context("missing draft")?;
    let original = blank.clone();
    blank.content.clear();
    let pending = SyncState {
        draft: blank,
        bytes: vec![1],
        conflict: true,
    };
    store.sync_apply(Some(&original), None, &pending)?;
    let history = store.history(id)?;
    ensure!(
        history.iter().any(|(_, _, body)| body == &edited),
        "missing revision"
    );
    ensure!(
        store.discard_blank(id)?.is_none() && store.move_to(id, Folder::Trash).is_err(),
        "pending review allowed trash"
    );
    ensure!(
        store.sync_draft(id)?.as_ref() == Some(&pending.draft)
            && store.sync_state(id)?.as_ref() == Some(&pending)
            && store.history(id)? == history,
        "pending review lost data"
    );
    passed.push("blank_draft_review");

    let backup = root.path().join("backup.db");
    let restored = root.path().join("restored.db");
    Store::backup_library(&path, &backup)?;
    drop(store);
    Store::restore_library(&backup, &restored)?;
    let copy = Store::open(&restored)?;
    ensure!(
        copy.sync_draft(id)?.as_ref() == Some(&pending.draft)
            && copy.sync_state(id)? == Some(pending)
            && copy.history(id)? == history,
        "restored library differs"
    );
    drop(copy);
    passed.push("live_backup_restore");
    markdown_file(root.path())?;
    passed.push("markdown_file_recovery");
    root.close()?;
    Ok(())
}

fn markdown_file(root: &std::path::Path) -> anyhow::Result<()> {
    const SOURCE: &str = "---\r\ncustom: α\r\n---\r\n# Time\r\n6 pm\r\n# Time\r\n8 pm\r\n";
    let path = root.join("workshop.md");
    let recovery = root.join("history");
    fs::write(&path, SOURCE)?;
    let mut file = MarkdownFile::open(&path)?;
    let mut stale = MarkdownFile::open(&path)?;
    let section = section_at(file.text(), SOURCE.len() - 1).context("missing section")?;
    let mut edited = file.text().to_owned();
    edited.replace_range(section, "# Time\r\n9 pm\r\n");
    file.save(&edited, &recovery)?;
    ensure!(
        stale.save("stale", &recovery).is_err(),
        "accepted stale file edit"
    );
    ensure!(
        fs::read_to_string(path)? == SOURCE.replace("8 pm", "9 pm"),
        "changed unrelated text"
    );
    let snapshot = fs::read_dir(recovery)?
        .next()
        .context("missing snapshot")??;
    ensure!(
        fs::read_to_string(snapshot.path())? == SOURCE,
        "invalid snapshot"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    #[test]
    fn self_test_cannot_combine_with_library_commands() {
        assert!(
            crate::cli::Cli::try_parse_from(["dashtext", "--self-test", "new", "note"]).is_err()
        );
    }

    #[test]
    fn disposable_scenarios() {
        let mut passed = Vec::new();
        super::exercise(&mut passed).expect("offline checks");
        assert!(passed.contains(&"live_backup_restore"));
    }
}
