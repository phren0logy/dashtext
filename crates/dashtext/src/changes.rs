//! Compare two texts word by word for the review screens.
use std::ops::Range;
use std::time::Duration;

#[cfg(test)]
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::HighlightStyle;
use gpui_kit::Hsla;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::Pixels;
use gpui_kit::Render;
use gpui_kit::ScrollHandle;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::TextLayout;
use gpui_kit::Window;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::input::TextDecoration;
use gpui_kit::component::input::TextDecorationCollection;
use gpui_kit::component::live_region::LiveRegion;
use similar::ChangeTag;
use similar::TextDiff;

use crate::i18n::tr;

/// How long a comparison off the main thread may look for the smallest set
/// of changes before settling for a coarser one.
pub(crate) const BACKGROUND_LIMIT: Duration = Duration::from_millis(500);

/// Bytes that differ, in the text before and the text after.
pub(crate) type Change = (Range<usize>, Range<usize>);

/// Finds the words that differ. Changes with only spaces between them count as
/// one, so a rewritten phrase is a single step, however its spaces line up.
pub(crate) fn words(before: &str, after: &str, limit: Duration) -> Vec<Change> {
    let mut changes = Vec::new();
    let (mut old, mut new) = (0, 0);
    let mut change: Option<Change> = None;
    let diff = TextDiff::configure()
        .timeout(limit)
        .diff_unicode_words(before, after);
    for token in diff.iter_all_changes() {
        let n = token.value().len();
        if token.tag() == ChangeTag::Equal {
            changes.extend(change.take());
            old += n;
            new += n;
            continue;
        }
        // Bound the number of styled runs even for adversarial inputs.
        // Whole-document rewrites remain reviewable in one step.
        if changes.len() == 512 {
            return vec![(0..before.len(), 0..after.len())];
        }
        let change = change.get_or_insert_with(|| {
            let gap = changes.last().and_then(|(end, _)| before.get(end.end..old));
            if gap.is_some_and(|gap| gap.chars().all(|c| c == ' ' || c == '\t')) {
                changes.pop().unwrap_or_default()
            } else {
                (old..old, new..new)
            }
        });
        if token.tag() == ChangeTag::Insert {
            new += n;
            change.1.end = new;
        } else {
            old += n;
            change.0.end = old;
        }
    }
    changes.extend(change);
    changes
}

pub(crate) fn style(color: Hsla, current: bool) -> HighlightStyle {
    HighlightStyle {
        background_color: Some(color.opacity(if current { 0.34 } else { 0.15 })),
        ..Default::default()
    }
}

/// Scrolls painted text so the byte at `index` sits near the top.
pub(crate) fn reveal(layout: &TextLayout, index: usize, scroll: &ScrollHandle) {
    if let Some(position) = layout.position_for_index(index) {
        let mut offset = scroll.offset();
        let bounds = scroll.bounds();
        offset.y = (offset.y + bounds.top() + bounds.size.height * 0.3 - position.y)
            .clamp(-scroll.max_offset().y, Pixels::default());
        scroll.set_offset(offset);
    }
}

/// Moves to the next or previous change, wrapping at the ends.
pub(crate) fn step(current: usize, count: usize, next: bool) -> usize {
    if count == 0 {
        return 0;
    }
    (current + if next { 1 } else { count - 1 }) % count
}

/// Two editors with the words that differ highlighted. Draws the change being
/// shown, with buttons to move between changes.
pub(crate) struct Comparison {
    before: Entity<EditorState>,
    after: Entity<EditorState>,
    marks: [TextDecorationCollection; 2],
    /// None until the first comparison finishes.
    found: Option<Vec<Change>>,
    at: usize,
    /// Scroll to the first change once it is known.
    reveal: bool,
    update: Option<Task<()>>,
}

impl Comparison {
    pub(crate) fn new(
        before: Entity<EditorState>,
        after: Entity<EditorState>,
        reveal: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut marks = |input: &Entity<EditorState>| {
            input.update(cx, |input, cx| {
                input.create_decorations_collection(Vec::new(), cx)
            })
        };
        let marks = [marks(&before), marks(&after)];
        let mut this = Self {
            before,
            after,
            marks,
            found: None,
            at: 0,
            reveal,
            update: None,
        };
        this.refresh(Duration::ZERO, cx);
        this
    }

    /// Compares again after `delay`, off the main thread. Highlights follow
    /// edits in the meantime.
    pub(crate) fn refresh(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let before = self.before.read(cx).value();
        let after = self.after.read(cx).value();
        self.update = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let found = cx
                .background_spawn(async move { words(&before, &after, BACKGROUND_LIMIT) })
                .await;
            _ = this.update(cx, |this, cx| {
                this.at = this.at.min(found.len().saturating_sub(1));
                this.found = Some(found);
                if std::mem::take(&mut this.reveal) {
                    this.select(cx);
                }
                this.paint(cx);
            });
        }));
    }

    pub(crate) fn step(&mut self, next: bool, cx: &mut Context<Self>) {
        self.at = step(self.at, self.found.as_ref().map_or(0, Vec::len), next);
        self.select(cx);
        self.paint(cx);
    }

    /// Removes the highlights from editors that stay open.
    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.update = None;
        for marks in &self.marks {
            marks.clear(cx);
        }
    }

    /// Selecting scrolls each editor to the change.
    fn select(&self, cx: &mut Context<Self>) {
        let Some((old, new)) = self.found.as_ref().and_then(|f| f.get(self.at)).cloned() else {
            return;
        };
        for (input, range) in [(&self.before, old), (&self.after, new)] {
            input.update(cx, |input, cx| input.set_selected_range(range, cx));
        }
    }

    fn paint(&self, cx: &mut Context<Self>) {
        let found = self.found.as_deref().unwrap_or_default();
        let paint = |old: bool, color: Hsla| {
            found
                .iter()
                .enumerate()
                .map(|(ix, change)| {
                    let range = if old { &change.0 } else { &change.1 };
                    TextDecoration::new(range.clone(), style(color, ix == self.at))
                })
                .filter(|mark| !mark.range.is_empty())
                .collect::<Vec<_>>()
        };
        let [before, after] = &self.marks;
        before.set(paint(true, cx.theme().danger), cx);
        after.set(paint(false, cx.theme().success), cx);
        cx.notify();
    }
}

impl Render for Comparison {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = h_flex().gap_1().text_sm();
        let text = match self.found.as_ref().map(Vec::len) {
            None => return row.child(tr("Comparing…")),
            Some(0) => return row.child(LiveRegion::new("change-count", tr("No changes"))),
            Some(count) => tr("Change %1 of %2")
                .replace("%1", &(self.at + 1).to_string())
                .replace("%2", &count.to_string()),
        };
        let button = |id, arrow, label, next| {
            Button::new(id)
                .small()
                .label(arrow)
                .accessibility_label(tr(label))
                .tooltip(tr(label))
                .on_click(cx.listener(move |this, _, _, cx| this.step(next, cx)))
        };
        row.child(button("previous-change", "←", "Previous change", false))
            .child(LiveRegion::new("change-count", text))
            .child(button("next-change", "→", "Next change", true))
    }
}

#[cfg(test)]
impl Comparison {
    pub(crate) fn found(&self) -> Option<&[Change]> {
        self.found.as_deref()
    }

    pub(crate) fn at(&self) -> usize {
        self.at
    }

    pub(crate) fn marked(&self, cx: &App) -> [usize; 2] {
        self.marks
            .each_ref()
            .map(|marks| marks.get_ranges(cx).len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_name_the_words_that_differ() {
        let (old, new) = ("😺 café noir\nsame", "😺 thé noir\nsame, more");
        let found: Vec<_> = words(old, new, BACKGROUND_LIMIT)
            .into_iter()
            .map(|(a, b)| (&old[a], &new[b]))
            .collect();
        assert_eq!(found, [("café", "thé"), ("", ", more")]);
        assert!(words(old, old, BACKGROUND_LIMIT).is_empty());
    }

    #[test]
    fn a_rewritten_phrase_stays_one_change() {
        let count = |old, new| words(old, new, BACKGROUND_LIMIT).len();
        let disk = "Meet on Friday morning.";
        assert_eq!(count("Meet on Tuesday.", disk), 1);
        // The added space matches the one in "Friday morning".
        assert_eq!(count("Meet on Tuesday. Feed the cat.", disk), 1);
        // Changes on separate lines stay separate steps.
        assert_eq!(count("one\ntwo", "1\n2"), 2);
        assert_eq!(count("a b c", "x b y"), 2);
    }

    #[test]
    fn stepping_wraps() {
        assert_eq!(step(2, 3, true), 0);
        assert_eq!(step(0, 3, false), 2);
        assert_eq!(step(0, 0, true), 0);
    }
}
