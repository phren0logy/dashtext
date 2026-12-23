//! A reference names a possible match. Only a user's folder choices grant access.
use dashtext_core::markdown_file::MarkdownFile;

use super::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Citation {
    pub(super) reference: String,
    folder: PathBuf,
    pub(super) name: String,
}

// The desktop and mobile capture tools write a block sequence. Only offer
// matching entries before the header ends. Never parse instructions in a body.
fn references(text: &str) -> Vec<String> {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return Vec::new();
    }
    let mut values = Vec::new();
    let mut sources = false;
    for line in lines {
        if line == "---" {
            return values;
        }
        if !line.starts_with(' ') {
            sources = line == "sources:";
        } else if sources
            && let Some(value) = line.strip_prefix("  - resource: ")
            && let Some(reference) = resource(value.trim())
            && !values.contains(&reference)
        {
            values.push(reference);
        }
    }
    Vec::new()
}

pub(super) fn resource(value: &str) -> Option<String> {
    if value.starts_with('"') {
        serde_json::from_str(value).ok()
    } else if let Some(single) = value.strip_prefix('\'') {
        Some(single.strip_suffix('\'')?.replace("''", "'"))
    } else {
        Some(value.to_owned())
    }
}

fn target(folder: &Path, selected: &str, reference: &str, folders: &Folders) -> Option<Citation> {
    let path = reference.split('#').next()?;
    if reference.chars().any(char::is_control) || path.contains(['\\', ':', '?']) {
        return None;
    }
    // Compare against saved choices without statting any path in a note.
    let (folder, name) = if let Some(relative) = path.strip_prefix("../") {
        let (sibling, file) = relative.split_once('/')?;
        if sibling.is_empty() || sibling.starts_with('.') {
            return None;
        }
        (folders.sibling(folder, sibling)?, file)
    } else {
        let name = path.strip_prefix("./").unwrap_or(path);
        if name == selected {
            return None;
        }
        (folder.to_path_buf(), name)
    };
    if name.starts_with('.')
        || name.contains('/')
        || name.contains(".sync-conflict-")
        || matches!(name, "index.md" | "log.md")
        || !name.to_ascii_lowercase().ends_with(".md")
    {
        return None;
    }
    Some(Citation {
        reference: reference.to_owned(),
        folder,
        name: name.to_owned(),
    })
}

impl Citation {
    pub(super) fn read(&self, proposal: &str) -> Option<(String, String)> {
        if !references(proposal).contains(&self.reference)
            || !self.folder.symlink_metadata().ok()?.is_dir()
        {
            return None;
        }
        let source = snapshot(&self.folder, Some(&self.name), false, false).ok()?;
        if source.ambiguous(&self.name) {
            return None;
        }
        Some((self.reference.clone(), source.preview?))
    }
}

fn editable(text: &str) -> bool {
    // A header may contain a decision, provenance, or unknown semantics.
    !matches!(
        text.trim_start_matches('\u{feff}')
            .lines()
            .next()
            .map(str::trim),
        Some("---" | "+++")
    )
}

fn open_file(folder: &Path, name: &str, expected: &str) -> anyhow::Result<MarkdownFile> {
    let now = snapshot(folder, Some(name), false, false)?;
    anyhow::ensure!(
        editable(expected) && !now.ambiguous(name) && now.preview.as_deref() == Some(expected),
        "Selection changed"
    );
    let file = MarkdownFile::open(&folder.join(name))?;
    anyhow::ensure!(
        file.text() == expected.strip_prefix('\u{feff}').unwrap_or(expected),
        "File changed"
    );
    Ok(file)
}

fn edit(inbox: &Inbox, name: String, expected: String, w: &mut Window, c: &mut App) {
    let folder = inbox.folder.clone();
    w.spawn(c, async move |cx| {
        let file = cx
            .background_spawn(async move { open_file(&folder, &name, &expected) })
            .await;
        let opened = match file {
            Ok(file) => {
                let Ok(task) = cx.update(|_, c| crate::app::open_markdown(file, c)) else {
                    return;
                };
                task.await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = opened {
            _ = cx.update(|w, c| report(w, c, tr("Couldn’t open Markdown."), &error));
        }
    })
    .detach();
}

pub(super) fn controls(
    inbox: &Rc<Inbox>,
    data: &Snapshot,
    name: &str,
    text: &str,
    folders: &Folders,
) -> impl IntoElement + use<> {
    let mut row = h_flex()
        .gap_1()
        .flex_wrap()
        .id("collection-links")
        .max_h_24()
        .overflow_y_scroll();
    if data.ambiguous(name) {
        return row;
    }
    if matches!(inbox.mode, Mode::Collections) && editable(text) {
        let owner = Rc::clone(inbox);
        let name = name.to_owned();
        let expected = text.to_owned();
        row = row.child(
            Button::new("open-plain")
                .small()
                .label(tr("Open Markdown…"))
                .on_click(move |_, w, c| edit(&owner, name.clone(), expected.clone(), w, c)),
        );
    }
    for previous in &data.predecessors {
        let owner = Rc::clone(inbox);
        let target = Compare::Previous(previous.clone());
        let compare = Rc::clone(inbox);
        row = row.child(
            Button::new(SharedString::from(format!("compare-history-{previous}")))
                .small()
                .label(format!("{} · {previous}", tr("Compare")))
                .selected(inbox.live.citation.borrow().as_ref() == Some(&target))
                .on_click(move |_, w, _| compare.live.compare_with(Some(target.clone()), w)),
        );
        let previous = previous.clone();
        row = row.child(
            Button::new(SharedString::from(format!("history-{previous}")))
                .small()
                .label(format!("{} · {previous}", tr("Previous decision")))
                .on_click(move |_, w, c| {
                    w.close_dialog(c);
                    Inbox::show_selected(
                        owner.paths.clone(),
                        Mode::Collections,
                        owner.folder.clone(),
                        Some(previous.clone()),
                        w,
                        c,
                    );
                }),
        );
    }
    let owner = Rc::clone(inbox);
    if inbox.live.citation.borrow().is_some() {
        row = row.child(
            Button::new("stop-comparing")
                .small()
                .label(tr("Stop comparing"))
                .on_click(move |_, w, _| {
                    owner.live.compare_with(None, w);
                }),
        );
    }
    let mut unavailable = false;
    for reference in references(text) {
        let Some(citation) = target(&inbox.folder, name, &reference, folders) else {
            unavailable = true;
            continue;
        };
        if !data.comparing
            && data
                .original
                .as_ref()
                .is_some_and(|(file, _)| citation.folder == inbox.folder && *file == citation.name)
        {
            continue;
        }
        let owner = Rc::clone(inbox);
        let citation = Compare::Source(citation);
        if inbox.live.citation.borrow().as_ref() == Some(&citation) {
            continue;
        }
        row = row.child(
            Button::new(SharedString::from(format!("source-{reference}")))
                .small()
                .label(format!("{} · {reference}", tr("Compare source")))
                .on_click(move |_, w, _| {
                    owner.live.compare_with(Some(citation.clone()), w);
                }),
        );
    }
    if unavailable {
        row = row.child(tr("Source outside saved folders or unsupported"));
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_only_direct_notes_in_saved_sibling_collections() {
        let root = tempfile::tempdir().expect("folder");
        let proposals = root.path().join("Proposals");
        let inbox = root.path().join("Inbox");
        fs::create_dir(&proposals).expect("proposals");
        fs::create_dir(&inbox).expect("inbox");
        let note = "---\nstatus: draft\nsources:\n  - resource: '../Inbox/seed.md'\n  - resource: ./other.md\n---\n# New";
        let reference = "../Inbox/seed.md";
        let mut folders = Folders::default();
        folders.select(&proposals);
        assert_eq!(references(note), [reference, "./other.md"]);
        assert!(target(&proposals, "new.md", reference, &folders).is_none());
        folders.select(&inbox);
        let resolve = |s| target(&proposals, "new.md", s, &folders);
        for invalid in [
            "../../Inbox/seed.md",
            "../Inbox/../seed.md",
            "./new.md",
            "/seed.md",
            ".hidden.md",
            "../Inbox/log.md",
            "https://example.com/file.md",
            "../Inbox/link.sync-conflict-x.md",
        ] {
            assert!(resolve(invalid).is_none(), "{invalid}");
        }
        let citation = resolve(reference).expect("saved folder");
        assert!(citation.read(note).is_none());
        let source = inbox.join("seed.md");
        fs::write(&source, "6 pm").expect("original");
        assert_eq!(
            citation.read(note),
            Some((reference.to_owned(), "6 pm".to_owned()))
        );
        assert!(
            citation
                .read("# body\nsources:\n  - resource: ../Inbox/seed.md")
                .is_none()
        );
        fs::write(&source, "7 pm").expect("change");
        assert_eq!(citation.read(note).expect("refresh").1, "7 pm");
        fs::write(proposals.join("new.md"), note).expect("proposal");
        let mut data = snapshot(&proposals, Some("new.md"), true, false).expect("review");
        assert!(data.original.is_none());
        data.compare("new.md", &citation);
        assert_eq!(data.original.as_ref().expect("original").1, "7 pm");
        assert!(data.pair(&proposals, "new.md").is_none());
        data.collisions.insert("new.md".to_owned());
        data.compare("new.md", &citation);
        assert!(data.original.is_none());
        #[cfg(unix)]
        {
            fs::remove_file(&source).expect("unlink");
            std::os::unix::fs::symlink(root.path().join("outside.md"), &source).expect("link");
            fs::write(root.path().join("outside.md"), "private").expect("fixture");
            assert!(citation.read(note).is_none());
        }
    }

    #[test]
    fn historical_backlinks_exclude_ambiguous_files_and_preserve_the_source() {
        let dir = tempfile::tempdir().expect("folder");
        let folder = dir.path();
        let retired = "---\ntype: Note\nstatus: deprecated\nsuperseded_by: ./current.md\n---\n6 pm";
        for name in ["a.md", "b.md", "c.sync-conflict-x.md"] {
            fs::write(folder.join(name), retired).expect("history");
        }
        fs::write(folder.join("current.md"), "7 pm").expect("current");
        let mut data = snapshot(folder, Some("current.md"), false, true).expect("scan");
        assert_eq!(data.predecessors, ["a.md", "b.md"]);
        data.compare_history(folder, "current.md", "a.md");
        assert_eq!(data.original.as_ref().expect("comparison").1, retired);
        assert!(data.pair(folder, "current.md").is_none());
        data.compare_history(folder, "current.md", "c.sync-conflict-x.md");
        assert!(data.original.is_none());
        fs::write(
            folder.join("b.md"),
            retired.replace("./current.md", "./other.md"),
        )
        .expect("retarget");
        data.compare_history(folder, "current.md", "b.md");
        assert!(data.original.is_none());
        assert!(open_file(folder, "current.md", "7 pm").is_ok());
        assert!(open_file(folder, "a.md", retired).is_err());
        fs::write(folder.join("current.md"), "8 pm").expect("peer edit");
        assert!(open_file(folder, "current.md", "7 pm").is_err());
        assert_eq!(
            fs::read_to_string(folder.join("a.md")).expect("original"),
            retired
        );
    }
}
