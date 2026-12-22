//! Index the live editor on demand, without adding work to the autosave path.
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Focusable as _;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::WeakEntity;
use gpui_kit::Window;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::list::List;
use gpui_kit::component::list::ListDelegate;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::list::ListState;
use gpui_kit::component::notification::Notification;
use gpui_kit::div;
use markdown::mdast::Node;

use super::DraftEditor;
use crate::dialogs::Dialogs as _;
use crate::i18n::tr;

struct Heading {
    depth: u8,
    line: usize,
    offset: usize,
    title: String,
}

fn headings(source: &str) -> Vec<Heading> {
    let Ok(root) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) else {
        return Vec::new();
    };
    let mut results = Vec::new();
    let mut stack = vec![&root];
    while let Some(node) = stack.pop() {
        if let Node::Heading(h) = node
            && let Some(pos) = &h.position
        {
            let title = node
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            results.push(Heading {
                depth: h.depth,
                line: pos.start.line,
                offset: pos.start.offset,
                title: if title.is_empty() {
                    tr("Untitled heading").into()
                } else {
                    title
                },
            });
        } else if let Some(children) = node.children() {
            stack.extend(children.iter().rev());
        }
    }
    results
}

struct Outline {
    input: WeakEntity<EditorState>,
    source: SharedString,
    headings: Vec<Heading>,
    matches: Vec<usize>,
    selected: Option<IndexPath>,
}

impl DraftEditor {
    pub(super) fn outline(&self, window: &mut Window, cx: &mut Context<Self>) {
        open_outline(&self.input, window, cx);
    }
}

pub(crate) fn open_outline(
    editor: &gpui_kit::Entity<EditorState>,
    window: &mut Window,
    cx: &mut App,
) {
    request_outline(editor, None, window, cx);
}

pub(crate) fn jump_heading(
    editor: &gpui_kit::Entity<EditorState>,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) {
    request_outline(editor, Some(forward), window, cx);
}

fn request_outline(
    editor: &gpui_kit::Entity<EditorState>,
    direction: Option<bool>,
    window: &mut Window,
    cx: &mut App,
) {
    editor.focus_handle(cx).focus(window, cx);
    let selection = editor.read(cx).selected_range();
    let input = editor.downgrade();
    let source = editor.read(cx).value();
    window
        .spawn(cx, async move |cx| {
            let text = source.clone();
            let headings = cx.background_spawn(async move { headings(&text) }).await;
            _ = cx.update(|w, c| {
                let Some(editor) = input.upgrade() else {
                    return;
                };
                if editor.read(c).text() != source.as_ref() || !editor.focus_handle(c).is_focused(w)
                {
                    return;
                }
                if headings.is_empty() {
                    w.push_notification(
                        Notification::info(tr("No Markdown headings in this draft.")),
                        c,
                    );
                    return;
                }
                if let Some(forward) = direction {
                    // Ignore a late parse after the user has moved elsewhere.
                    if editor.read(c).selected_range() != selection {
                        return;
                    }
                    let target = if forward {
                        headings.iter().find(|h| h.offset > selection.start)
                    } else {
                        headings.iter().rev().find(|h| h.offset < selection.start)
                    };
                    if let Some(h) = target {
                        editor.update(c, |s, c| s.set_selected_range(h.offset..h.offset, c));
                    }
                    return;
                }
                let cursor = editor.read(c).selected_range().start;
                let index = headings
                    .partition_point(|heading| heading.offset <= cursor)
                    .saturating_sub(1);
                let outline = Outline {
                    input,
                    source,
                    matches: (0..headings.len()).collect(),
                    headings,
                    selected: None,
                };
                let list = c.new(|c| {
                    let mut state = ListState::new(outline, w, c).searchable(true);
                    state.set_selected_index(Some(IndexPath::new(index)), w, c);
                    state.scroll_to_selected_item(w, c);
                    state
                });
                let focus = list.focus_handle(c);
                w.show_dialog(c, move |dialog, _, _| {
                    dialog.title(tr("Draft Outline")).child(
                        List::new(&list)
                            .search_placeholder(tr("Search headings…"))
                            .h_56(),
                    )
                });
                focus.focus(w, c);
            });
        })
        .detach();
}

impl Outline {
    fn heading(&self, index: IndexPath) -> Option<&Heading> {
        self.headings.get(*self.matches.get(index.row)?)
    }
}

impl ListDelegate for Outline {
    type Item = ListItem;
    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matches.len()
    }
    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        let query = query.trim().to_lowercase();
        self.matches = self
            .headings
            .iter()
            .enumerate()
            .filter_map(|(ix, h)| h.title.to_lowercase().contains(&query).then_some(ix))
            .collect();
        let list = cx.weak_entity();
        window.defer(cx, move |w, c| {
            _ = list.update(c, |list, c| {
                let selected = (!list.delegate().matches.is_empty()).then_some(IndexPath::new(0));
                list.set_selected_index(selected, w, c);
                list.scroll_to_selected_item(w, c);
                c.notify();
            });
        });
        cx.notify();
        Task::ready(())
    }
    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div().p_4().child(tr("No matching headings"))
    }
    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let h = self.heading(ix)?;
        let muted = cx.theme().muted_foreground;
        Some(
            ListItem::new(("heading", h.offset)).py_2().child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("H{}", h.depth)),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(h.title.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr("Line %1").replace("%1", &h.line.to_string())),
                    ),
            ),
        )
    }
    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }
    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(offset) = self
            .selected
            .and_then(|ix| self.heading(ix))
            .map(|h| h.offset)
        else {
            return;
        };
        let input = self.input.clone();
        let source = self.source.clone();
        window.close_dialog(cx);
        window.defer(cx, move |w, c| {
            _ = input.update(c, |input, c| {
                if input.value() != source {
                    w.push_notification(
                        Notification::info(tr("The draft changed. Reopen the outline.")),
                        c,
                    );
                    return;
                }
                input.focus(w, c);
                input.set_selected_range(offset..offset, c);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markdown_offsets_skip_examples_and_preserve_duplicate_sections() {
        let source = "📎 café\r\n\r\n# **Résumé**\r\n\r\n~~~md\r\n## Example\r\n~~~\r\n\r\nRésumé\r\n---\r\n\r\n    # indented code\r\n";
        let sections = headings(source);
        assert_eq!(
            sections
                .iter()
                .map(|h| (h.depth, h.title.as_str(), h.line))
                .collect::<Vec<_>>(),
            vec![(1, "Résumé", 3), (2, "Résumé", 9)]
        );
        assert_eq!(sections[0].offset, source.find('#').expect("first"));
        assert_eq!(sections[1].offset, source.rfind("Résumé").expect("second"));
    }
}
