//! A read-only view of the selected directory. Replication belongs to the
//! folder provider. Never feed incoming files back into the capture queue.
mod changes;
mod links;
mod review;
use std::fs;
use std::io::Read as _;

use dashtext_core::collection::Card;
use gpui_kit::StatefulInteractiveElement as _;

use super::*;

#[derive(Default, Eq, PartialEq)]
struct Snapshot {
    names: Vec<String>,
    predecessors: Vec<String>,
    comparing: bool,
    compared_status: String,
    collisions: std::collections::HashSet<String>,
    cards: dashtext_core::collection::Catalog,
    review_index: Option<dashtext_core::collection::Catalog>,
    changes: changes::Lines,
    preview: Option<String>,
    original: Option<(String, String)>,
    decision: Option<dashtext_core::ReviewChoice>,
}

impl Snapshot {
    fn searchable(&self) -> &dashtext_core::collection::Catalog {
        self.review_index.as_ref().unwrap_or(&self.cards)
    }

    fn compare(&mut self, name: &str, reference: &links::Citation) {
        self.comparing = true;
        self.original = None;
        self.compared_status.clear();
        if !self.ambiguous(name)
            && let Some(note) = self.preview.as_deref()
            && let Some((label, body)) = reference.read(note)
        {
            self.compared_status = Card::read(&reference.name, &body).status;
            self.original = Some((label, body));
        }
    }

    fn compare_history(&mut self, folder: &Path, name: &str, previous: &str) {
        self.comparing = true;
        self.original = None;
        if self.predecessors.iter().any(|file| file == previous)
            && self.preview.is_some()
            && let Some(body) = read_note(&folder.join(previous), false)
        {
            let card = Card::read(previous, &body);
            if card.status == "deprecated" && card.replacement.as_deref() == Some(name) {
                self.compared_status = card.status;
                self.original = Some((previous.to_owned(), body));
            }
        }
    }

    fn ambiguous(&self, name: &str) -> bool {
        name.contains(".sync-conflict-") || self.collisions.contains(&name.to_lowercase())
    }

    // Only the exact, unambiguous siblings already enumerated by this scan
    // can become navigation targets. Never open a path from front matter.
    fn replacement(&self, name: &str) -> Option<&str> {
        let card = self.cards.get(name)?;
        let next = card.replacement.as_deref()?;
        (card.status == "deprecated"
            && next != name
            && !self.ambiguous(name)
            && !self.ambiguous(next)
            && self.cards.get(next).is_some())
        .then_some(next)
    }

    fn status(&self, file: &str) -> &str {
        self.cards
            .get(file)
            .filter(|_| !self.ambiguous(file))
            .map_or("", |card| card.status.as_str())
    }

    fn label(&self, name: &str) -> String {
        let label = if self.collisions.contains(&name.to_lowercase()) {
            format!("⚠ {} · {name}", tr("Case collision"))
        } else if name.contains(".sync-conflict-") {
            format!("⚠ {name}")
        } else {
            name.to_owned()
        };
        let mut label = label;
        if let Some(card) = self.cards.get(name) {
            if !self.ambiguous(name) && !card.status.is_empty() {
                label = format!("{} · {label}", lifecycle(&card.status));
            }
            if !card.title.is_empty() {
                label.push_str(" · ");
                label.push_str(&truncate(&card.title, 40));
            }
            for tag in card.tags.iter().take(4) {
                label.push_str("  #");
                label.push_str(&truncate(tag, 24));
            }
        }
        label
    }
}

fn lifecycle(status: &str) -> String {
    match status {
        "draft" => tr("Draft · Pending review").to_owned(),
        "stable" => tr("Stable · Ready").to_owned(),
        "deprecated" => tr("Deprecated · History").to_owned(),
        "" => String::new(),
        _ => format!("{} · {}", tr("Unknown status"), truncate(status, 40)),
    }
}

fn hints(status: &str, text: &str, now: chrono::DateTime<chrono::Utc>) -> String {
    let mut label = lifecycle(status);
    if let Some((_, true)) = metadata(text, now) {
        if !label.is_empty() {
            label.push_str(" · ");
        }
        label.push_str("⚠ stale_after");
    }
    label
}

fn metadata(text: &str, now: chrono::DateTime<chrono::Utc>) -> Option<(&str, bool)> {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return None;
    }
    let mut status = "";
    let mut review = false;
    for line in lines {
        if line == "---" {
            return Some((status, review));
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches(['\'', '"']);
        match key {
            "status" => status = value,
            "stale_after" => {
                review = if let Ok(at) = chrono::DateTime::parse_from_rfc3339(value) {
                    at < now
                } else {
                    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
                        .ok()
                        .is_none_or(|day| day < now.date_naive())
                };
            }
            _ => {}
        }
    }
    None
}

fn read_note(path: &Path, header_only: bool) -> Option<String> {
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(if header_only { 8192 } else { 65537 })
        .read_to_end(&mut bytes)
        .ok()?;
    if header_only {
        return Some(String::from_utf8_lossy(&bytes).into_owned());
    }
    if bytes.len() > 65536 {
        return None;
    }
    String::from_utf8(bytes).ok()
}

// Recognize the first sibling reference written by the desktop and phone.
// The value is only a lookup key into the regular files enumerated below.
fn sibling(text: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next()? != "---" {
        return None;
    }
    for line in lines.by_ref() {
        if line == "---" {
            return None;
        }
        if line == "sources:" {
            break;
        }
    }
    let value = lines.next()?.strip_prefix("  - resource: ")?.trim();
    let resource = links::resource(value)?;
    Some(resource.strip_prefix("./")?.to_owned())
}

pub(super) fn check_source(folder: &Path, name: &str, expected: &str) -> anyhow::Result<()> {
    let now = snapshot(folder, Some(name), false, false)?;
    anyhow::ensure!(
        !now.ambiguous(name) && now.preview.as_deref() == Some(expected),
        "{}",
        tr("Comparison changed. Review again.")
    );
    Ok(())
}

fn snapshot(
    folder: &Path,
    selected: Option<&str>,
    review: bool,
    discover: bool,
) -> std::io::Result<Snapshot> {
    let mut result = Snapshot {
        review_index: review.then(dashtext_core::collection::Catalog::default),
        ..Snapshot::default()
    };
    let mut candidates = std::collections::HashMap::new();
    let mut seen = std::collections::HashSet::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.')
            || !name.to_ascii_lowercase().ends_with(".md")
            || name.chars().any(char::is_control)
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        let key = name.to_lowercase();
        if !seen.insert(key.clone()) {
            result.collisions.insert(key);
        }
        if name != "index.md" && name != "log.md" {
            candidates.insert(name, entry.path());
        }
    }
    for (name, path) in &candidates {
        let active = selected == Some(name);
        let preview = if active { read_note(path, false) } else { None };
        if discover || review || active {
            let prefix = if preview.is_none() {
                read_note(path, true)
            } else {
                None
            };
            let text = preview.as_deref().or(prefix.as_deref()).unwrap_or_default();
            let mut card = Card::read(name, text);
            let meta = metadata(text, chrono::Utc::now());
            // Legacy untyped drafts still belong in Review. A missing type
            // or malformed header must never imply readiness.
            if card.status.is_empty()
                && let Some((status @ ("draft" | "deprecated"), _)) = meta
            {
                card.status.push_str(status);
            }
            let include = !review
                || result.ambiguous(name)
                || !matches!(card.status.as_str(), "" | "stable" | "deprecated")
                || matches!(meta, Some((_, true)));
            if include && let Some(index) = &mut result.review_index {
                // Review searches its own visible rows, including overdue
                // history and unknown statuses. Keep lifecycle metadata intact.
                index.insert(
                    name.clone(),
                    Card {
                        title: card.title.clone(),
                        tags: card.tags.clone(),
                        ..Card::default()
                    },
                );
            }
            result.cards.insert(name.clone(), card);
            if !include {
                continue;
            }
        }
        if active {
            result.preview = preview;
        }
        result.names.push(name.clone());
    }
    if review
        && let Some(active) = selected
        && !result.ambiguous(active)
        && let Some(name) = result.preview.as_deref().and_then(sibling)
        && name != active
        && !result.ambiguous(&name)
        && let Some(path) = candidates.get(&name)
        && let Some(body) = read_note(path, false)
    {
        result.original = Some((name, body));
    }
    if let Some(active) = selected
        && (review || discover)
    {
        result.predecessors = candidates
            .keys()
            .filter(|name| result.replacement(name) == Some(active))
            .cloned()
            .collect();
        result.predecessors.sort_unstable();
    }
    result.names.sort_unstable();
    Ok(result)
}

#[derive(Clone, Eq, PartialEq)]
enum Compare {
    Source(links::Citation),
    Previous(String),
}

pub(super) type Seen = Rc<RefCell<std::collections::HashMap<PathBuf, String>>>;

#[derive(Default)]
pub(super) struct Live {
    /// Originals as first shown, or as the user last confirmed them. A
    /// background refresh must never count as a review.
    seen: Seen,
    /// The same rule for a proposal and its source in Review, by filename.
    pairs: RefCell<std::collections::HashMap<String, dashtext_core::Comparison>>,
    problem: RefCell<Option<String>>,
    pub(super) filter: RefCell<String>,
    checking: Cell<bool>,
    wake: std::cell::OnceCell<async_channel::Sender<()>>,
    selected: RefCell<Option<String>>,
    citation: RefCell<Option<Compare>>,
    files: RefCell<Option<Result<Snapshot, ()>>>,
}

impl Live {
    pub(super) fn seen(seen: Seen) -> Self {
        Self {
            seen,
            ..Self::default()
        }
    }

    fn changed(&self, path: &Path, text: &str) -> bool {
        self.seen
            .borrow()
            .get(path)
            .is_some_and(|seen| seen != text)
    }

    fn review_again(inbox: &Rc<Inbox>, name: &str, text: &str) -> impl IntoElement + use<> {
        let owner = Rc::clone(inbox);
        let path = inbox.folder.join(name);
        // Confirm exactly the text on screen, not a later refresh.
        let shown = text.to_owned();
        Button::new("okf-reviewed")
            .small()
            .label(tr("Use the new version"))
            .on_click(move |_, w, _| {
                owner
                    .live
                    .seen
                    .borrow_mut()
                    .insert(path.clone(), shown.clone());
                owner.live.wake(w);
            })
    }

    fn wake(&self, w: &mut Window) {
        if let Some(wake) = self.wake.get() {
            _ = wake.try_send(());
        }
        w.refresh();
    }

    pub(super) fn start(inbox: &Rc<Inbox>, w: &mut Window, cx: &mut App) {
        let (wake, events) = async_channel::bounded(1);
        if inbox.live.wake.set(wake).is_err() {
            return;
        }
        let review = matches!(inbox.mode, Mode::Review);
        let discover = matches!(inbox.mode, Mode::Collections | Mode::Proposal(..));
        let citing = matches!(inbox.mode, Mode::Send(_) | Mode::Proposal(..));
        let weak = Rc::downgrade(inbox);
        w.spawn(cx, async move |cx| {
            while let Some((folder, selected, citation)) = weak.upgrade().map(|i| {
                (
                    i.folder.clone(),
                    i.live.selected.borrow().clone(),
                    i.live.citation.borrow().clone(),
                )
            }) {
                let query = selected.clone();
                let compare = citation.clone();
                let seen = weak.upgrade().filter(|_| citing).and_then(|i| {
                    let path = i.folder.join(selected.as_deref()?);
                    i.live.seen.borrow().get(&path).cloned()
                });
                let mut next = cx
                    .background_spawn(async move {
                        let mut data = snapshot(&folder, query.as_deref(), review, discover)
                            .map_err(|_error| ())?;
                        if let (Some(reference), Some(name)) = (compare, query) {
                            match reference {
                                Compare::Source(source) => data.compare(&name, &source),
                                Compare::Previous(previous) => {
                                    data.compare_history(&folder, &name, &previous);
                                }
                            }
                        }
                        if let (Some((_, before)), Some(after)) = (&data.original, &data.preview) {
                            data.changes = changes::Lines::between(before, after);
                        } else if let (Some(before), Some(after)) = (&seen, &data.preview) {
                            data.changes = changes::Lines::between(before, after);
                        }
                        Ok(data)
                    })
                    .await;
                if cx
                    .update(|w, c| {
                        let Some(inbox) = weak.upgrade() else { return };
                        let live = &inbox.live;
                        if let (Ok(data), Some(name)) = (&mut next, selected.as_deref())
                            && let Some(pair) = data.pair(&inbox.folder, name)
                        {
                            data.decision = Library::global(c).read(c).reviewed(&pair);
                            if selected == *live.selected.borrow()
                                && citation.is_none()
                                && citation == *live.citation.borrow()
                            {
                                live.pairs
                                    .borrow_mut()
                                    .entry(name.to_owned())
                                    .or_insert(pair);
                            }
                        }
                        if citing
                            && selected == *live.selected.borrow()
                            && let (Ok(data), Some(name)) = (&next, selected.as_deref())
                            && let Some(text) = &data.preview
                        {
                            live.seen
                                .borrow_mut()
                                .entry(inbox.folder.join(name))
                                .or_insert_with(|| text.clone());
                        }
                        if selected == *live.selected.borrow()
                            && citation == *live.citation.borrow()
                            && live.files.borrow().as_ref() != Some(&next)
                        {
                            live.files.replace(Some(next));
                            w.refresh();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                tokio::select! {
                    () = cx.background_executor().timer(Duration::from_secs(3)) => {},
                    event = events.recv() => if event.is_err() {break;},
                }
            }
        })
        .detach();
    }

    pub(super) fn suggestions(&self) -> Vec<dashtext_core::collection::Suggestion> {
        let state = self.files.borrow();
        let Some(Ok(snapshot)) = &*state else {
            return Vec::new();
        };
        snapshot.searchable().suggestions(&self.filter.borrow())
    }

    fn visible<'a>(&self, data: &'a Snapshot) -> Vec<&'a str> {
        let query = self.filter.borrow();
        if query.is_empty() {
            data.names.iter().map(String::as_str).collect()
        } else {
            data.searchable().search(&query)
        }
    }

    pub(super) fn step(&self, forward: bool, w: &mut Window) {
        let next = {
            let state = self.files.borrow();
            let Some(Ok(data)) = &*state else { return };
            let selected = self.selected.borrow();
            let names = self.visible(data);
            if names.is_empty() {
                return;
            }
            let index = names
                .iter()
                .position(|name| Some(*name) == selected.as_deref());
            let i = if forward {
                index.map_or(0, |i| (i + 1) % names.len())
            } else {
                index.unwrap_or(0).checked_sub(1).unwrap_or(names.len() - 1)
            };
            names[i].to_owned()
        };
        self.select(next, w);
    }

    fn compare_with(&self, choice: Option<Compare>, w: &mut Window) {
        self.citation.replace(choice);
        self.wake(w);
    }

    pub(super) fn select(&self, name: String, w: &mut Window) {
        self.selected.replace(Some(name));
        self.problem.replace(None);
        self.citation.replace(None);
        if let Some(wake) = self.wake.get() {
            _ = wake.try_send(());
        }
        if let Some(Ok(data)) = self.files.borrow_mut().as_mut() {
            data.preview = None;
            data.original = None;
        }
        w.refresh();
    }

    fn rows(
        inbox: &Rc<Inbox>,
        snapshot: &Snapshot,
        visible: &[&str],
        selected: Option<&str>,
    ) -> impl IntoElement + use<> {
        let rows = visible.iter().copied().map(|name| {
            let owner = Rc::clone(inbox);
            let file = name.to_owned();
            let label = snapshot.label(name);
            Button::new(SharedString::from(format!("note-{name}")))
                .ghost()
                .small()
                .flex_none()
                .selected(selected == Some(name))
                .label(label)
                .on_click(move |_, w, _| {
                    owner.live.select(file.clone(), w);
                })
        });
        v_flex()
            .id("okf-files")
            .max_h_32()
            .overflow_y_scroll()
            .children(rows)
    }

    fn replacement_link(
        inbox: &Rc<Inbox>,
        snapshot: &Snapshot,
        name: &str,
    ) -> impl IntoElement + use<> {
        if let Some(next) = snapshot.replacement(name) {
            let target = next.to_owned();
            let handler = Rc::clone(inbox);
            div().child(
                Button::new("okf-replacement")
                    .small()
                    .label(format!(
                        "{} · {}",
                        tr("Open replacement"),
                        snapshot.label(next)
                    ))
                    .on_click(move |_, w, c| {
                        if matches!(handler.mode, Mode::Review) {
                            w.close_dialog(c);
                            Inbox::show_selected(
                                handler.paths.clone(),
                                Mode::Collections,
                                handler.folder.clone(),
                                Some(target.clone()),
                                w,
                                c,
                            );
                        } else {
                            handler.live.select(target.clone(), w);
                        }
                    }),
            )
        } else {
            div().child(tr("Replacement unavailable or ambiguous"))
        }
    }

    pub(super) fn view(inbox: &Rc<Inbox>, folders: &Folders, cx: &App) -> impl IntoElement + use<> {
        let files = inbox.live.files.borrow();
        let view = v_flex().gap_1().text_sm();
        let Some(result) = &*files else {
            return view.child(tr("Reading folder…"));
        };
        let Ok(snapshot) = result else {
            return view.child(tr("Folder unavailable. Retrying…"));
        };
        let selected = inbox.live.selected.borrow();
        let visible = inbox.live.visible(snapshot);
        let view = view.child(Self::rows(inbox, snapshot, &visible, selected.as_deref()));
        if let Some(name) = selected.as_ref()
            && !snapshot.names.contains(name)
        {
            return view.child(format!("{} · {name}", tr("Selection no longer listed")));
        }
        if snapshot.names.is_empty() {
            return view.child(if matches!(inbox.mode, Mode::Review) {
                tr("No matching notes to review")
            } else {
                tr("No Markdown files")
            });
        }
        if visible.is_empty() {
            return view.child(tr("No matching files"));
        }
        let Some(name) = selected.as_ref() else {
            return view;
        };
        if !visible.contains(&name.as_str()) {
            return view;
        }
        let Some(text) = snapshot.preview.as_ref() else {
            return view.child(tr("Waiting for a readable note (up to 64 KiB)…"));
        };
        let citing = matches!(inbox.mode, Mode::Send(_) | Mode::Proposal(..));
        let changed = citing && inbox.live.changed(&inbox.folder.join(name), text);
        let note = preview(
            "okf-preview",
            name,
            text,
            citing && !changed,
            snapshot.status(name),
            snapshot.changes.added.paint(text, cx.theme().success),
        );
        let view = view.when(!citing && snapshot.status(name) == "deprecated", |v| {
            v.child(Self::replacement_link(inbox, snapshot, name))
        });
        let view = view.when(!citing, |v| {
            v.child(links::controls(inbox, snapshot, name, text, folders))
        });
        let view = view.when(changed, |v| v.child(snapshot.changes.summary()));
        let view = view.child(comparison(snapshot, note, cx));
        let view = if snapshot.ambiguous(name) {
            view.child(tr("Copy to recover separately. No file will be changed."))
        } else if snapshot.original.is_none()
            && (snapshot.comparing
                || (matches!(inbox.mode, Mode::Review) && sibling(text).is_some()))
        {
            view.child(tr("Source unavailable or ambiguous"))
        } else {
            view
        };
        view.when(!citing || snapshot.ambiguous(name), |view| {
            let copy = text.clone();
            view.child(
                Button::new("copy-note")
                    .small()
                    .label(tr("Copy Markdown"))
                    .on_click(move |_, w, c| navigation::copy_text(&copy, w, c)),
            )
        })
    }

    /// The choices for the note on screen. Dialogs show these in the footer,
    /// where a long file list or note cannot push them out of view.
    pub(super) fn choices(inbox: &Rc<Inbox>) -> Option<gpui_kit::AnyElement> {
        let files = inbox.live.files.borrow();
        let Some(Ok(snapshot)) = &*files else {
            return None;
        };
        let selected = inbox.live.selected.borrow();
        let name = selected.as_ref()?;
        let text = snapshot.preview.as_ref()?;
        if !inbox.live.visible(snapshot).contains(&name.as_str()) {
            return None;
        }
        if !matches!(inbox.mode, Mode::Send(_) | Mode::Proposal(..)) {
            let pair = snapshot
                .pair(&inbox.folder, name)
                .filter(|_| inbox.live.citation.borrow().is_none())?;
            return Some(review::controls(inbox, pair, snapshot.decision).into_any_element());
        }
        if inbox.live.changed(&inbox.folder.join(name), text) {
            return Some(
                v_flex()
                    .gap_1()
                    .items_start()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(tr(
                        "The original changed. Check the new version before saving.",
                    )))
                    .when(!snapshot.ambiguous(name), |v| {
                        v.child(Self::review_again(inbox, name, text))
                    })
                    .into_any_element(),
            );
        }
        if snapshot.ambiguous(name) {
            return None;
        }
        let owner = Rc::clone(inbox);
        let source = (name.clone(), text.clone());
        Some(
            Button::new("okf-propose")
                .small()
                .disabled(inbox.disabled("1"))
                .label(tr("Save outgoing text as a separate proposal"))
                .on_click(move |_, w, c| owner.publish(false, Some(source.clone()), w, c))
                .into_any_element(),
        )
    }
}

fn comparison(snapshot: &Snapshot, note: impl IntoElement, cx: &App) -> impl IntoElement {
    let row = h_flex().gap_3().items_start();
    if let Some((original, body)) = &snapshot.original {
        v_flex().gap_1().child(snapshot.changes.summary()).child(
            row.child(preview(
                "okf-original",
                &format!("{} · {original}", tr("Source")),
                body,
                false,
                if snapshot.comparing {
                    &snapshot.compared_status
                } else {
                    snapshot.status(original)
                },
                snapshot.changes.removed.paint(body, cx.theme().danger),
            ))
            .child(note),
        )
    } else {
        v_flex().child(note)
    }
}

fn preview(
    id: &'static str,
    name: &str,
    text: &str,
    compact: bool,
    status: &str,
    styled: gpui_kit::StyledText,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name.to_owned()),
        )
        .child(hints(status, text, chrono::Utc::now()))
        .child(
            div()
                .id(id)
                .when_else(
                    compact,
                    gpui_kit::Styled::max_h_32,
                    gpui_kit::Styled::max_h_64,
                )
                .overflow_y_scroll()
                .child(styled),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orphan_and_case_collisions_do_not_rebind_a_proposal() {
        let root = tempfile::tempdir().expect("folder");
        let folder = root.path();
        let copy = "Case.sync-conflict-20261219-ABC.md";
        let note = "---\nstatus: draft\nsources:\n  - resource: './Case.md'\n---\nreply";
        let read = |name| snapshot(folder, Some(name), true, false).expect("snapshot");
        fs::write(folder.join("reply.md"), note).expect("reply");
        fs::write(folder.join(copy), note).expect("conflict with its own sources");
        let source = folder.join("Case.md");
        fs::write(&source, "first").expect("canonical");
        assert!(read(copy).original.is_none());
        fs::write(&source, "merged").expect("peer edit");
        assert_eq!(read("reply.md").original.expect("source").1, "merged");
        let other = folder.join("case.md");
        if let Ok(mut file) = fs::File::create_new(&other) {
            std::io::Write::write_all(&mut file, b"other").expect("write");
            let result = read("Case.md");
            assert!(result.ambiguous("Case.md") && result.names.contains(&"case.md".to_owned()));
            assert!(read("reply.md").original.is_none());
            fs::remove_file(other).expect("remove fixture");
        }
        fs::rename(&source, folder.join("Renamed.md")).expect("rename");
        assert!(
            snapshot(folder, Some("Case.md"), false, true)
                .expect("list")
                .preview
                .is_none()
        );
        assert!(read("reply.md").original.is_none());
        assert_eq!(read(copy).preview.as_deref(), Some(note));
        assert!(!source.exists());
    }

    #[test]
    fn history_links_only_to_unambiguous_siblings_and_preserves_draft_status() {
        let root = tempfile::tempdir().expect("collection");
        let dir = root.path();
        let old = "---\ntype: Note\nstatus: deprecated\nsuperseded_by: ./next.md\nstale_after: 2000-01-01\n---\nold";
        let draft = "---\ntype: Note\nstatus: draft\n---\nproposal";
        fs::write(dir.join("old.md"), old).expect("history");
        let browse = || snapshot(dir, Some("old.md"), false, true).expect("browse");
        assert!(browse().replacement("old.md").is_none());
        fs::write(dir.join("next.md"), draft).expect("draft");
        fs::write(
            dir.join("odd.md"),
            "---\ntype: Note\nstatus: paused\n---\nother",
        )
        .expect("unknown");
        let mut view = browse();
        assert!(view.label("old.md").starts_with(tr("Deprecated · History")));
        assert!(
            view.label("odd.md")
                .starts_with(&format!("{} · paused", tr("Unknown status")))
        );
        assert_eq!(view.replacement("old.md"), Some("next.md"));
        assert!(
            view.label("next.md")
                .starts_with(tr("Draft · Pending review"))
        );
        assert_eq!(view.cards.search(""), ["next.md"]);
        assert_eq!(view.preview.as_deref(), Some(old));
        view.collisions.insert("next.md".into());
        assert!(view.replacement("old.md").is_none());
        let review = snapshot(dir, Some("old.md"), true, false).expect("review");
        assert_eq!(review.replacement("old.md"), Some("next.md"));
        assert_eq!(
            fs::read_to_string(dir.join("next.md")).expect("draft"),
            draft
        );
        assert_eq!(
            fs::read_to_string(dir.join("old.md")).expect("history"),
            old
        );
    }

    #[test]
    fn filter_uses_current_folder_metadata_and_preserves_plain_files() {
        let temp = tempfile::tempdir().expect("folder");
        let folder = temp.path();
        fs::write(
            folder.join("a.md"),
            "---\ntype: Note\ntitle: Pilot\ntags: [work/a]\n---\nbody",
        )
        .expect("note");
        fs::write(folder.join("b.md"), "Pilot").expect("plain");
        let live = Live::default();
        let files = snapshot(folder, None, false, true).expect("read");
        live.filter.replace("pilot #WORK".into());
        assert_eq!(live.visible(&files), ["a.md"]);
        live.filter.replace("b.md".into());
        assert_eq!(live.visible(&files), ["b.md"]);
        assert!(
            snapshot(folder, None, false, false)
                .expect("send")
                .cards
                .search("")
                .is_empty()
        );
    }

    #[gpui_kit::test]
    fn filter_and_confirm_a_proposal_then_review_only_eligible_sources(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        use crate::test_support;
        let dir = test_support::init(cx, &[]);
        let folder = dir.path().join("Inbox");
        fs::create_dir(&folder).expect("folder");
        let original =
            "---\ntype: Note\ntitle: Cedar\nstatus: stable\ntags: [Seeds]\n---\nSaturday";
        fs::write(folder.join("original.md"), original).expect("original");
        fs::write(folder.join("other.md"), "Cedar").expect("other");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let paths = Paths::in_dir(dir.path());
        let owner = cx
            .update_window(window.into(), |_, w, c| {
                let inbox = Inbox::watch(
                    paths.clone(),
                    Mode::Proposal("Seed swap Sunday".into(), Rc::default()),
                    folder.clone(),
                    None,
                    w,
                    c,
                );
                let (input, keep) = Inbox::filter(&inbox, w, c);
                let focus = input.focus_handle(c);
                let owner = Rc::clone(&inbox);
                w.show_dialog(c, move |dialog, _, c| {
                    let _keep = &keep;
                    dialog
                        .child(tag_filter::view(&owner, &input))
                        .child(Live::view(&owner, &Folders::default(), c))
                        .when_some(
                            Live::choices(&owner),
                            gpui_kit::component::dialog::Dialog::footer,
                        )
                });
                focus.focus(w, c);
                inbox
            })
            .expect("picker");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.input("Cedar #seeds", c))
            .expect("filter");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.press("down", c))
            .expect("select");
        cx.run_until_parked();
        let source = {
            let files = owner.live.files.borrow();
            let scan = files.as_ref().expect("ready").as_ref().expect("available");
            assert_eq!(owner.live.visible(scan), ["original.md"]);
            let name = owner.live.selected.borrow().clone().expect("selection");
            let body = scan.preview.clone().expect("preview");
            assert_eq!(body, original);
            (name, body)
        };
        assert_eq!(fs::read_dir(&folder).expect("untouched").count(), 2);
        cx.update_window(window.into(), |_, w, c| {
            owner.publish(false, Some(source), w, c);
        })
        .expect("explicit publish");
        cx.run_until_parked();
        let queue = snapshot(&folder, None, true, false).expect("review");
        assert_eq!(queue.names.len(), 1);
        assert!(queue.searchable().search("#seeds").is_empty());
        let name = &queue.names[0];
        let scan = snapshot(&folder, Some(name), true, false).expect("review");
        let pair = scan.pair(&folder, name).expect("source");
        assert_eq!(pair.original, original);
        assert!(pair.text.contains("Seed swap Sunday"));
        assert_eq!(
            fs::read_to_string(folder.join("original.md")).expect("unchanged"),
            original
        );
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
    }

    #[gpui_kit::test]
    fn long_lists_and_notes_keep_the_choices_in_view(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        use crate::test_support;
        let dir = test_support::init(cx, &[]);
        let folder = dir.path().join("Collection");
        fs::create_dir(&folder).expect("folder");
        let long = "A line of the note\n".repeat(200);
        fs::write(folder.join("source.md"), &long).expect("source");
        for i in 0..40 {
            let note =
                format!("---\nstatus: draft\nsources:\n  - resource: ./source.md\n---\n{long}{i}");
            fs::write(folder.join(format!("reply{i}.md")), note).expect("reply");
        }
        let (window, _) = test_support::open_sized(cx, 760., 520., |w, c| {
            c.new(|c| DraftsWindow::new(None, w, c))
        });
        cx.update(|c| c.set_reduce_motion(true));
        for (mode, button) in [
            (Mode::Review, "accept"),
            (Mode::Proposal("reply".into(), Rc::default()), "okf-propose"),
            (Mode::Send("reply".into()), "okf-propose"),
            (Mode::Send("reply".into()), "1"),
        ] {
            cx.update_window(window.into(), |_, w, c| {
                Inbox::show_selected(
                    Paths::in_dir(dir.path()),
                    mode,
                    folder.clone(),
                    Some("reply7.md".into()),
                    w,
                    c,
                );
            })
            .expect("open");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                w.render_frame(c);
                let found = w.try_find(button).expect(button);
                assert!(found.visible(), "{button} is hidden: {:?}", found.bounds());
                w.press("escape", c);
            })
            .expect("measure");
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn a_refresh_never_counts_as_reviewing_a_changed_original(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        use crate::test_support;
        let dir = test_support::init(cx, &[]);
        let folder = dir.path().join("Collection");
        fs::create_dir(&folder).expect("folder");
        let original = folder.join("original.md");
        fs::write(&original, "Saturday\n").expect("original");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        // The dialog slides in on the real clock. A click must not chase it.
        cx.update(|c| c.set_reduce_motion(true));
        let attempt = Rc::<Attempt>::default();
        let pick = |cx: &mut gpui_kit::TestAppContext| {
            cx.update_window(window.into(), |_, w, c| {
                Inbox::show_selected(
                    Paths::in_dir(dir.path()),
                    Mode::Proposal("reply".into(), Rc::clone(&attempt)),
                    folder.clone(),
                    Some("original.md".into()),
                    w,
                    c,
                );
            })
            .expect("picker");
            cx.run_until_parked();
        };
        let has = |cx: &mut gpui_kit::TestAppContext, id: &'static str| {
            cx.update_window(window.into(), |_, w, c| {
                w.render_frame(c);
                w.try_find(id).is_some()
            })
            .expect("find")
        };
        let click = |cx: &mut gpui_kit::TestAppContext, id: &'static str| {
            cx.update_window(window.into(), |_, w, c| w.click(id, c))
                .expect("click");
            cx.run_until_parked();
        };
        let refresh = |cx: &mut gpui_kit::TestAppContext| {
            cx.executor().advance_clock(Duration::from_secs(4));
            cx.run_until_parked();
        };
        let files = || fs::read_dir(&folder).expect("folder").count();

        pick(cx);
        refresh(cx);
        assert!(has(cx, "okf-propose") && !has(cx, "okf-reviewed"));
        fs::write(&original, "Sunday\n").expect("peer edit");
        refresh(cx);
        refresh(cx);
        assert!(!has(cx, "okf-propose") && has(cx, "okf-reviewed"));
        // Cancelling and choosing the same note again is not a review either.
        cx.update_window(window.into(), |_, w, c| w.press("escape", c))
            .expect("cancel");
        cx.run_until_parked();
        pick(cx);
        assert!(!has(cx, "okf-propose") && has(cx, "okf-reviewed"));
        assert_eq!(files(), 1);
        click(cx, "okf-reviewed");
        assert!(has(cx, "okf-propose") && !has(cx, "okf-reviewed"));
        click(cx, "okf-propose");
        assert_eq!(files(), 2);
        assert_eq!(fs::read_to_string(&original).expect("source"), "Sunday\n");
    }

    #[gpui_kit::test]
    fn timer_detects_peer_writes_and_reconnects(cx: &mut gpui_kit::TestAppContext) {
        use crate::test_support;
        let dir = test_support::init(cx, &["Private draft"]);
        let folder = dir.path().join("Inbox");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let inbox = Rc::new(Inbox {
            paths: Paths::in_dir(dir.path()),
            folder: folder.clone(),
            count: Cell::new(None),
            mode: Mode::Collections,
            live: Live::default(),
        });
        inbox.live.selected.replace(Some("peer.md".into()));
        cx.update_window(window.into(), |_, w, c| Live::start(&inbox, w, c))
            .expect("monitor");
        cx.run_until_parked();
        assert!(matches!(*inbox.live.files.borrow(), Some(Err(()))));
        fs::create_dir(&folder).expect("reconnect");
        for body in ["first", "changed"] {
            fs::write(folder.join("peer.md"), body).expect("peer write");
            cx.executor().advance_clock(Duration::from_secs(3));
            cx.run_until_parked();
            let files = inbox.live.files.borrow();
            let view = files.as_ref().expect("snapshot").as_ref().expect("online");
            assert_eq!(view.names, ["peer.md"]);
            assert_eq!(view.preview.as_deref(), Some(body));
        }
        let weak = Rc::downgrade(&inbox);
        drop(inbox);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn review_compares_only_visible_regular_siblings() {
        let root = tempfile::tempdir().expect("folder");
        let folder = root.path().join("Inbox");
        fs::create_dir(&folder).expect("create");
        fs::write(folder.join("one.md"), "original").expect("source");
        fs::write(root.path().join("private.md"), "outside").expect("private");
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path().join("private.md"), folder.join("link.md"))
            .expect("link");
        let compare = |value: &str| {
            fs::write(
                folder.join("draft.md"),
                format!("---\nstatus: draft\nsources:\n  - resource: {value}\n---\nreply"),
            )
            .expect("proposal");
            snapshot(&folder, Some("draft.md"), true, false)
                .expect("review")
                .original
        };
        for reference in ["'./one.md'", "\"./one.md\"", "./one.md"] {
            assert_eq!(
                compare(reference),
                Some(("one.md".into(), "original".into()))
            );
        }
        for reference in [
            "./../private.md",
            "./link.md",
            "./draft.md",
            "https://example.org/one.md",
        ] {
            assert_eq!(compare(reference), None);
        }
    }

    #[test]
    fn review_tracks_proposals_deadlines_and_conflicts_without_importing() {
        let root = tempfile::tempdir().expect("folder");
        let folder = root.path();
        let review = || snapshot(folder, Some("proposal.md"), true, false).expect("review");
        for (name, header) in [
            ("stable", "type: Note"),
            ("old", "status: deprecated"),
            ("late", "stale_after: 2000-01-01"),
            ("future", "stale_after: 2999-01-01"),
            ("proposal", "status: draft"),
            ("copy.sync-conflict-a", "status: stable"),
        ] {
            fs::write(
                folder.join(format!("{name}.md")),
                format!("---\n{header}\n---\nstatus: draft"),
            )
            .expect("note");
        }
        assert_eq!(
            review().names,
            ["copy.sync-conflict-a.md", "late.md", "proposal.md"]
        );
        assert!(review().preview.is_some());
        fs::write(folder.join("proposal.md"), "approved").expect("external edit");
        assert_eq!(review().names, ["copy.sync-conflict-a.md", "late.md"]);
        assert!(review().preview.is_none());
        assert_eq!(
            snapshot(folder, None, false, true)
                .expect("all")
                .names
                .len(),
            6
        );
    }

    #[test]
    fn unfamiliar_status_is_visible_for_review_without_approval() {
        let dir = tempfile::tempdir().expect("folder");
        let folder = dir.path();
        fs::write(folder.join("old.md"), "old").expect("original");
        fs::write(
            folder.join("proposal.md"),
            "---\ntype: Note\nstatus: pending\nsources:\n  - resource: ./old.md\n---\nnew",
        )
        .expect("note");
        let review = snapshot(folder, Some("proposal.md"), true, false).expect("review");
        assert_eq!(review.names, ["proposal.md"]);
        assert_eq!(review.status("proposal.md"), "pending");
        assert!(review.original.is_some());
        assert!(review.pair(folder, "proposal.md").is_none());
    }

    #[test]
    fn pilot_keeps_profiles_private_and_decisions_distinct() {
        let root = tempfile::tempdir().expect("pilot");
        let dir = root.path();
        let kit = "---\nstandard: PortableAI\ndocument_type: persona\nspec_version: \"0.3\"\ndocument_name: Kit\ntype: Persona\ntitle: Kit\nx-extra: untouched\n---\n# Notes\nPrivate purple umbrella";
        let decision = "Save locally. Explicitly tap Send after reconnecting.";
        let orchard = format!(
            "---\nstandard: PortableAI\ndocument_type: software-project\ndocument_name: Orchard\ntype: Project\ntags: [orchard, sync]\nstatus: stable\n---\n{decision}"
        );
        let old = "---\ntype: Note\nstatus: deprecated\nsuperseded_by: orchard.md\n---\nSend automatically";
        let trial = "---\ntype: Note\nstatus: draft\nstale_after: \"2026-12-18T00:00:00Z\"\n---\nEvaluate Syncthing";
        for (name, body) in [
            ("index.md", "---\nokf_version: \"0.3\"\n---"),
            ("log.md", "history"),
            ("kit.md", kit),
            ("old.md", old),
            ("orchard.md", &orchard),
            ("trial.md", trial),
        ] {
            fs::write(dir.join(name), body).expect("fixture");
        }
        let view = snapshot(dir, Some("kit.md"), false, true).expect("browse");
        assert_eq!(view.names, ["kit.md", "old.md", "orchard.md", "trial.md"]);
        assert_eq!(view.preview.as_deref(), Some(kit));
        let day = "2026-12-19T00:00:00Z".parse().expect("day");
        let hint = |name, text| hints(&view.cards.get(name).expect("card").status, text, day);
        assert_eq!(hint("kit.md", kit), tr("Stable · Ready"));
        assert_eq!(hint("orchard.md", &orchard), tr("Stable · Ready"));
        assert_eq!(hint("old.md", old), tr("Deprecated · History"));
        assert_eq!(
            hint("trial.md", trial),
            format!("{} · ⚠ stale_after", tr("Draft · Pending review"))
        );
        let input = format!("{kit}\n{decision}\n{old}");
        let start = input.find(decision).expect("selection");
        let selected = navigation::copy_source(&input, start..start + decision.len());
        let outgoing = okf::render(selected, &[], None, &[]).expect("handoff");
        assert_eq!(outgoing, format!("---\ntype: Note\n---\n{decision}"));
        assert_eq!(fs::read_to_string(dir.join("kit.md")).expect("kit"), kit);
        assert_eq!(
            fs::read_to_string(dir.join("orchard.md")).expect("project"),
            orchard
        );
    }

    #[test]
    fn shared_reply_survives_retry_and_review_without_duplicate_copies() {
        use dashtext_core::ReviewChoice;
        use dashtext_core::Scope;
        use dashtext_core::Store;

        let root = tempfile::tempdir().expect("private");
        let paths = Paths::in_dir(root.path());
        let folder = root.path().join("Collection");
        let original = "---\ntype: Note\nsources:\n  - resource: \"./calendar.md\"\n---\nPrivate line\nCedar seed swap 🌱";
        let start = original.find("Cedar").expect("selection");
        let selected = navigation::copy_source(original, start..original.len());
        // A synthetic plain-text response carries no trusted source identity.
        let reply = format!("Join us for the {selected}!  \n");
        assert_eq!(reply, "Join us for the Cedar seed swap 🌱!  \n");

        let err = okf::capture(&paths, &folder, &reply, Some("event.md")).expect_err("offline");
        assert!(err.is::<okf::Pending>());
        fs::create_dir(&folder).expect("online");
        let source = folder.join("event.md");
        fs::write(&source, original).expect("source");
        assert_eq!(okf::retry(&paths, &folder).expect("retry"), 1);
        assert_eq!(okf::retry(&paths, &folder).expect("repeat"), 0);

        let review = snapshot(&folder, None, true, false).expect("review");
        assert_eq!(review.names.len(), 1);
        let name = review.names.first().expect("proposal");
        let compare = || {
            snapshot(&folder, Some(name), true, false)
                .expect("review")
                .pair(&folder, name)
                .expect("linked proposal")
        };
        let pair = compare();
        assert_eq!(pair.source, "event.md");
        assert_eq!(pair.original, original);
        assert_eq!(
            pair.text,
            format!(
                "---\ntype: Note\nstatus: draft\nsources:\n  - resource: \"./event.md\"\n---\n{reply}"
            )
        );
        let store = Store::open(&paths.library()).expect("private library");
        assert_eq!(store.counts().expect("before").get(Scope::Inbox), 0);
        let copy = store
            .decide(&pair, ReviewChoice::Accept)
            .expect("accept")
            .expect("copy");
        assert_eq!(copy.content(), pair.text);
        drop(store);

        let reopened = Store::open(&paths.library()).expect("reopen");
        assert!(reopened.decide(&compare(), ReviewChoice::Accept).is_err());
        assert_eq!(reopened.counts().expect("after").get(Scope::Inbox), 1);
        let collection = snapshot(&folder, Some(name), false, true).expect("collection");
        assert_eq!(collection.names.len(), 2);
        assert_eq!(collection.preview.as_deref(), Some(pair.text.as_str()));
        assert_eq!(fs::read_to_string(source).expect("unchanged"), original);
    }

    #[test]
    fn live_view_is_isolated_and_proposals_leave_sources_alone() {
        let root = tempfile::tempdir().expect("private root");
        let paths = Paths::in_dir(root.path());
        let dir = root.path().join("Inbox");
        let source = dir.join("trial.md");
        let read = || snapshot(&dir, Some("trial.md"), false, true).expect("list folder");
        assert!(snapshot(&dir, None, false, true).is_err());
        fs::create_dir(&dir).expect("online");
        fs::write(root.path().join("private.md"), "outside").expect("private");
        fs::write(dir.join(".syncthing.trial.md"), "partial").expect("temporary");
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path().join("private.md"), dir.join("link.md"))
            .expect("link");
        assert!(read().names.is_empty());
        fs::write(&source, "old").expect("initial");
        assert_eq!(read().preview.as_deref(), Some("old"));
        let conflict = "trial.sync-conflict-20261219-120000-ABCD.md";
        fs::write(dir.join(conflict), "other").expect("conflict");
        let original = "---\ntype: Note\nunknown: true\n---\nnew";
        fs::write(&source, original).expect("remote");
        assert_eq!(read().preview.as_deref(), Some(original));
        assert_eq!(read().names, ["trial.md", conflict]);
        let proposal = okf::capture(&paths, &dir, "edited", Some("trial.md")).expect("proposal");
        assert_eq!(
            fs::read_to_string(dir.join(proposal)).expect("read"),
            "---\ntype: Note\nstatus: draft\nsources:\n  - resource: \"./trial.md\"\n---\nedited"
        );
        assert_eq!(read().preview.as_deref(), Some(original));
        assert_eq!(read().names.len(), 3);
        assert_eq!(
            fs::read_to_string(dir.join(conflict)).expect("conflict"),
            "other"
        );
        fs::remove_file(source).expect("delete");
        assert!(read().preview.is_none());
        assert_eq!(okf::pending(&paths, &dir).expect("pending"), 0);
    }
}
