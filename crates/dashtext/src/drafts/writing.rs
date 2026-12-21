//! Editor actions operate on UTF-8 byte ranges. Keep each change in the
//! editor's native undo stack and let the normal change event autosave it.
#[path = "table.rs"]
mod table;

use std::ops::Range;

use gpui_kit::Context;
use gpui_kit::Div;
use gpui_kit::EntityInputHandler as _;
use gpui_kit::Focusable as _;
use gpui_kit::InteractiveElement as _;
use gpui_kit::MouseButton;
use gpui_kit::MouseUpEvent;
use gpui_kit::Window;
use gpui_kit::component::input::Enter;
use gpui_kit::component::input::Indent;
use gpui_kit::component::input::IndentInline;
use gpui_kit::component::input::OutdentInline;
use gpui_kit::component::input::Paste;
use gpui_kit::component::input::Rope;
use gpui_kit::component::input::RopeExt as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;

use super::DraftEditor;
use super::Folder;
use crate::commands;

impl DraftEditor {
    pub fn focus_mode(&self) -> bool {
        self.focused_writing
    }

    pub fn split_preview(&self) -> bool {
        self.preview.as_ref().is_some_and(|preview| preview.visible)
    }

    pub fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.split_preview() {
            self.close_preview();
        } else {
            self.open_preview(self.input.read(cx).value(), cx);
        }
        self.focused_writing = false;
        self.writing_layout_changed(window, cx);
    }

    fn close_preview(&mut self) {
        if let Some(preview) = &mut self.preview {
            preview.hide();
        }
    }

    pub fn leave_writing_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focused_writing || self.split_preview() {
            self.focused_writing = false;
            self.close_preview();
            self.writing_layout_changed(window, cx);
        }
    }

    pub(super) fn writing_commands(cx: &mut Context<Self>) -> Div {
        v_flex()
            .key_context(commands::EDITOR_CONTEXT)
            .on_mouse_up(MouseButton::Left, cx.listener(Self::click_task))
            .capture_action(cx.listener(Self::continue_list))
            .capture_action(cx.listener(Self::paste_list))
            .capture_action(cx.listener(|this, _: &IndentInline, w, c| {
                this.markdown_tab(true, w, c);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, w, c| {
                this.markdown_tab(false, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::MarkdownBold, w, c| {
                this.format(Format::Inline("**"), w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::MarkdownItalic, w, c| {
                this.format(Format::Inline("_"), w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::MarkdownCode, w, c| {
                this.format(Format::Inline("`"), w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::MarkdownHeading, w, c| {
                this.format(Format::Heading, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::ToggleChecklist, w, c| {
                this.format(Format::Task, w, c);
            }))
            .map(|div| Self::mode_commands(div, cx))
            .map(|div| Self::writing_review_commands(div, cx))
            .on_action(cx.listener(|this, _: &commands::SelectSection, w, c| {
                crate::file_editor::select_section(&this.input, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::PreviousHeading, w, c| {
                crate::drafts::jump_heading(&this.input, false, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::NextHeading, w, c| {
                crate::drafts::jump_heading(&this.input, true, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::DraftOutline, w, c| {
                this.outline(w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::FindReplace, _, c| {
                this.input.update(c, |input, c| {
                    // Enable GPUI's own panel for this invocation only. Ctrl+F
                    // remains the app's library search, even while editing.
                    input.set_searchable(true, c);
                    input.open_search(true, c);
                    input.set_searchable(false, c);
                });
            }))
            .on_action(cx.listener(|this, _: &commands::ToggleSplitPreview, w, c| {
                this.toggle_preview(w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::ToggleFocusMode, w, c| {
                this.focused_writing = !this.focused_writing;
                this.close_preview();
                this.writing_layout_changed(w, c);
            }))
    }

    fn markdown_tab(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.input.focus_handle(cx).is_focused(window)
            || self.draft().is_some_and(|d| d.folder() == Folder::Trash)
        {
            return;
        }
        self.input.update(cx, |input, c| {
            let selection = input.selected_range();
            let text = input.text();
            let row = text.offset_to_point(selection.start).row;
            let line = text.line_start_offset(row)..text.line_end_offset(row);
            if input.marked_text_range(window, c).is_some() {
                return;
            }
            if !selection.is_empty()
                && text.slice(line.clone()).bytes().any(|b| b == b'>')
                && let Some(edit) = quoted_indent(&input.value(), selection.clone(), forward)
            {
                c.stop_propagation();
                if text.slice(edit.range.clone()) == edit.replacement.as_str() {
                    return;
                }
                let range = text.offset_to_offset_utf16(edit.range.start)
                    ..text.offset_to_offset_utf16(edit.range.end);
                input.replace_text_in_range(Some(range), &edit.replacement, window, c);
                input.set_selected_range(edit.selection, c);
                return;
            }
            if selection.end > line.end {
                return;
            }
            if text.slice(line.clone()).bytes().any(|b| b == b'|')
                && let Some(step) = table::navigate(&input.value(), selection.clone(), forward)
            {
                c.stop_propagation();
                if let Some((end, row)) = step.insert {
                    input.set_selected_range(end..end, c);
                    input.replace(row, window, c);
                }
                input.set_selected_range(step.selection, c);
            } else if selection.is_empty()
                && let Some(item) = marker_line(text, line.clone())
            {
                let (quote, body) = split_quote(&item);
                if list_prefix(body).is_none() || !in_list_context(text, line.start, &item) {
                    return;
                }
                let width = ordered_indent(text, row, &item, forward);
                if quote.is_empty() && !forward && width.is_none() {
                    return;
                }
                c.stop_propagation();
                if quote.is_empty() && width.is_none() {
                    // Native block indent preserves the caret and undo history.
                    window.dispatch_action(Box::new(Indent), c);
                    return;
                }
                // Leave quote markers in place. Ordered lists need enough
                // spaces to align children with the parent's content.
                let start = line.start + quote.len();
                let spaces = " ".repeat(width.unwrap_or(2));
                let (remove, insert) = if forward {
                    (0, spaces.as_str())
                } else if width.is_some() {
                    (spaces.len(), "")
                } else if body.starts_with("  ") {
                    (2, "")
                } else if body.starts_with([' ', '\t']) {
                    (1, "")
                } else {
                    return;
                };
                let at = text.offset_to_offset_utf16(start);
                let caret = if selection.start < start {
                    selection.start
                } else {
                    selection.start.saturating_sub(remove).max(start) + insert.len()
                };
                input.replace_text_in_range(Some(at..at + remove), insert, window, c);
                input.set_selected_range(caret..caret, c);
            }
        });
    }

    // A list copied into a freshly continued item already includes its
    // marker. Keep the clipboard verbatim by reusing the identical prefix.
    fn paste_list(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if !self.input.focus_handle(cx).is_focused(window)
            || self.draft().is_some_and(|d| d.folder() == Folder::Trash)
        {
            return;
        }
        self.input.update(cx, |input, c| {
            if !input.is_editable()
                || !input.selected_range().is_empty()
                || input.marked_text_range(window, c).is_some()
            {
                return;
            }
            let text = input.text();
            let cursor = input.cursor();
            let row = text.offset_to_point(cursor).row;
            let start = text.line_start_offset(row);
            if cursor != text.line_end_offset(row) || cursor - start > 32 {
                return;
            }
            let Some(marker) = marker_line(text, start..cursor) else {
                return;
            };
            if list_prefix(split_quote(&marker).1).as_deref() != Some("")
                || !in_list_context(text, start, &marker)
            {
                return;
            }
            if let Some(clipboard) = c.read_from_clipboard().and_then(|item| item.text())
                && let Some(suffix) = list_paste_suffix(&marker, &clipboard)
            {
                c.stop_propagation();
                input.replace(suffix, window, c);
            }
        });
    }

    fn continue_list(&mut self, action: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if action.secondary
            || action.shift
            || !self.input.focus_handle(cx).is_focused(window)
            || self
                .draft()
                .is_some_and(|draft| draft.folder() == Folder::Trash)
        {
            return;
        }
        self.input.update(cx, |input, c| {
            let selection = input.selected_range();
            if !selection.is_empty() || input.marked_text_range(window, c).is_some() {
                return;
            }
            // Leave splitting lines and replacing selections to the editor.
            let cursor = selection.start;
            let text = input.text();
            let row = text.offset_to_point(cursor).row;
            if cursor != text.line_end_offset(row) {
                return;
            }
            let start = text.line_start_offset(row);
            let Some(line) = marker_line(text, start..cursor) else {
                return;
            };
            let Some(next) = next_item(&line) else {
                return;
            };
            if !in_list_context(text, start, &line) {
                return;
            }
            c.stop_propagation();
            if next.starts_with('\n') {
                input.replace(next, window, c);
            } else {
                // Return to the nearest enclosing list before leaving it.
                let next = parent_item(text, row, &line).unwrap_or(next);
                // Keep the original caret in the undo record when removing an empty item.
                let range = text.offset_to_offset_utf16(start)..text.offset_to_offset_utf16(cursor);
                input.replace_text_in_range(Some(range), &next, window, c);
            }
        });
    }

    fn click_task(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        if event.click_count != 1
            || event.modifiers != gpui_kit::Modifiers::default()
            || !input.selected_range().is_empty()
        {
            return;
        }
        let text = input.text();
        let row = text.offset_to_point(input.cursor()).row;
        let start = text.line_start_offset(row);
        let line = text.slice(start..text.line_end_offset(row));
        // Ordinary clicks should not copy the entire draft. Only inspect
        // preceding fences when the pointer actually hits a checkbox.
        if !line.bytes().any(|b| b == b'[') {
            return;
        }
        let line = line.to_string();
        let Some(offset) = task_offset(&line) else {
            return;
        };
        let bracket = start + offset;
        if input
            .range_to_bounds(&(bracket..bracket + 3))
            .is_some_and(|bounds| bounds.contains(&event.position))
            && in_list_context(text, start, &line)
        {
            self.format(Format::Task, window, cx);
        }
    }

    fn format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft().is_some_and(|d| d.folder() == Folder::Trash) {
            return;
        }
        self.input.update(cx, |input, cx| {
            let source = input.value();
            let range = input.selected_range();
            let edit = match format {
                Format::Inline(marker) => inline(&source, range, marker),
                Format::Heading | Format::Task => lines(&source, range, format),
            };
            if source[edit.range.clone()] == edit.replacement {
                return;
            }
            if edit.range == input.selected_range() {
                input.replace(edit.replacement, window, cx);
            } else {
                let text = input.text();
                let target = text.offset_to_offset_utf16(edit.range.start)
                    ..text.offset_to_offset_utf16(edit.range.end);
                input.replace_text_in_range(Some(target), &edit.replacement, window, cx);
            }
            input.set_selected_range(edit.selection, cx);
        });
    }
}

#[derive(Clone, Copy)]
enum Format {
    Inline(&'static str),
    Heading,
    Task,
}

struct Edit {
    range: Range<usize>,
    replacement: String,
    selection: Range<usize>,
}

// Keep structural Markdown outside emphasis. Only parse on an explicit
// multiline command. Each paragraph or heading contributes its inline
// content, so list markers, checkboxes and fenced examples stay intact.
fn block_emphasis(source: &str, range: Range<usize>, marker: &str) -> Edit {
    use markdown::mdast::Node;

    let mut spans = Vec::new();
    if let Ok(root) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) {
        let mut stack = vec![&root];
        while let Some(node) = stack.pop() {
            let Some(children) = node.children() else {
                continue;
            };
            if !matches!(node, Node::Paragraph(_) | Node::Heading(_)) {
                stack.extend(children.iter().rev());
                continue;
            }
            if let Some(first) = children.first().and_then(Node::position)
                && let Some(last) = children.last().and_then(Node::position)
            {
                let start = first.start.offset.max(range.start);
                let end = last.end.offset.min(range.end);
                if start < end {
                    let selected = &source[start..end];
                    let body = selected.trim();
                    if !body.is_empty() {
                        let offset = start + selected.len() - selected.trim_start().len();
                        spans.push(offset..offset + body.len());
                    }
                }
            }
        }
    }
    let remove = spans
        .iter()
        .all(|span| unwrap_span(&source[span.clone()], marker).is_some());
    let mut replacement = String::new();
    let mut cursor = range.start;
    for span in spans {
        replacement.push_str(&source[cursor..span.start]);
        let body = &source[span.clone()];
        match unwrap_span(body, marker) {
            Some(inner) if remove => replacement.push_str(inner),
            Some(_) => replacement.push_str(body),
            None => {
                replacement.push_str(marker);
                replacement.push_str(body);
                replacement.push_str(marker);
            }
        }
        cursor = span.end;
    }
    replacement.push_str(&source[cursor..range.end]);
    Edit {
        selection: range.start..range.start + replacement.len(),
        range,
        replacement,
    }
}

fn inline(source: &str, mut range: Range<usize>, marker: &str) -> Edit {
    if marker != "`" && !range.is_empty() {
        let selected = &source[range.clone()];
        if selected.contains('\n') {
            return block_emphasis(source, range, marker);
        }
        // Delimiters next to whitespace do not open or close emphasis.
        let trimmed = selected.trim();
        if trimmed.is_empty() {
            return Edit {
                selection: range.clone(),
                range,
                replacement: selected.to_owned(),
            };
        }
        range.start += selected.len() - selected.trim_start().len();
        range.end = range.start + trimmed.len();
    }
    let selected = &source[range.clone()];
    let ticks;
    let (open, close) = if marker == "`" && !selected.is_empty() {
        ticks = code_markers(selected, &source[..range.start], &source[range.end..]);
        (ticks.0.as_str(), ticks.1.as_str())
    } else {
        (marker, marker)
    };
    let (replacement, offset) =
        if source[..range.start].ends_with(open) && source[range.end..].starts_with(close) {
            range.start -= open.len();
            range.end += close.len();
            (selected.to_owned(), 0)
        } else if let Some(inner) = unwrap_span(selected, marker) {
            (inner.to_owned(), 0)
        } else {
            (format!("{open}{selected}{close}"), open.len())
        };
    let selection = range.start + offset..range.start + replacement.len() - offset;
    Edit {
        range,
        replacement,
        selection,
    }
}

// Use a longer delimiter than any literal backticks. When toggling an
// existing span, match its full delimiter even if it is longer than needed.
fn code_markers(text: &str, before: &str, after: &str) -> (String, String) {
    let minimum = text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0) + 1;
    // Markdown strips one symmetric padding space unless the span is all spaces.
    let pad = text.starts_with('`')
        || text.ends_with('`')
        || (text.starts_with(' ') && text.ends_with(' ') && !text.trim_matches(' ').is_empty());
    let space = if pad { " " } else { "" };
    let left = before.strip_suffix(space).unwrap_or_default();
    let right = after.strip_prefix(space).unwrap_or_default();
    let opening = left.len() - left.trim_end_matches('`').len();
    let closing = right.len() - right.trim_start_matches('`').len();
    let width = if opening == closing {
        opening.max(minimum)
    } else {
        minimum
    };
    let delimiter = "`".repeat(width);
    (format!("{delimiter}{space}"), format!("{space}{delimiter}"))
}

fn unwrap_span<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    if marker != "`" {
        return text.strip_prefix(marker)?.strip_suffix(marker);
    }
    let width = text.len() - text.trim_start_matches('`').len();
    if width == 0 || width != text.len() - text.trim_end_matches('`').len() {
        return None;
    }
    let inner = text.get(width..text.len() - width)?;
    if inner.split(|ch| ch != '`').any(|run| run.len() == width) {
        return None; // Multiple separate spans.
    }
    Some(if inner.trim_matches(' ').is_empty() {
        inner
    } else {
        inner
            .strip_prefix(' ')
            .and_then(|s| s.strip_suffix(' '))
            .unwrap_or(inner)
    })
}

/// Exclude a trailing newline so selecting a whole line doesn't affect the next.
fn line_range(source: &str, selection: Range<usize>) -> Range<usize> {
    let start = source[..selection.start]
        .rfind('\n')
        .map_or(0, |pos| pos + 1);
    let end = if !selection.is_empty() && source[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        source[selection.end..]
            .find('\n')
            .map_or(source.len(), |pos| selection.end + pos)
    };
    start..end
}

// A Markdown ordered list marker accepts up to nine digits and either delimiter.
fn list_text(body: &str) -> Option<&str> {
    let rest = if let Some(rest) = body.strip_prefix(['-', '*', '+']) {
        rest
    } else {
        let after = body.trim_start_matches(|ch: char| ch.is_ascii_digit());
        if !(1..=9).contains(&(body.len() - after.len())) {
            return None;
        }
        after.strip_prefix(['.', ')'])?
    };
    rest.strip_prefix([' ', '\t'])
        .map(|s| s.trim_start_matches([' ', '\t']))
}

// Keep the original spelling of nested quotes. Each marker consumes at
// most one following space, so list indentation stays inside the quote.
fn split_quote(line: &str) -> (&str, &str) {
    let mut body = line;
    loop {
        let marker = body.trim_start_matches(' ');
        if body.len() - marker.len() > 3 || !marker.starts_with('>') {
            return line.split_at(line.len() - body.len());
        }
        let rest = &marker[1..];
        body = rest.strip_prefix([' ', '\t']).unwrap_or(rest);
    }
}

// Block indentation would push the quote markers into an indented code
// block. Only take over Tab when the entire selection consists of quoted items.
fn quoted_indent(source: &str, selected: Range<usize>, forward: bool) -> Option<Edit> {
    let range = line_range(source, selected);
    let block = &source[range.clone()];
    let first = block.lines().next()?;
    if !list_context(&source[..range.start], first) {
        return None;
    }
    let mut replacement = String::new();
    for line in block.split_inclusive('\n') {
        let (quote, body) = split_quote(line.trim_end_matches(['\r', '\n']));
        if quote.is_empty() || list_prefix(body).is_none() {
            return None;
        }
        replacement.push_str(quote);
        let body = &line[quote.len()..];
        if forward {
            replacement.push_str("  ");
            replacement.push_str(body);
        } else {
            replacement.push_str(
                body.strip_prefix("  ")
                    .or_else(|| body.strip_prefix([' ', '\t']))
                    .unwrap_or(body),
            );
        }
    }
    Some(Edit {
        selection: range.start..range.start + replacement.len(),
        range,
        replacement,
    })
}

fn task_offset(line: &str) -> Option<usize> {
    let body = split_quote(line).1.trim_start_matches([' ', '\t']);
    let task = list_text(body)?;
    let rest = task
        .strip_prefix("[ ]")
        .or_else(|| task.strip_prefix("[x]"))
        .or_else(|| task.strip_prefix("[X]"))?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then_some(line.len() - task.len())
}

fn marker_line(text: &Rope, range: Range<usize>) -> Option<String> {
    let current = text.slice(range);
    // A paragraph can be many kilobytes long. Check the first
    // non-indent byte before allocating even the current line.
    let marker = current.bytes().find(|b| !matches!(b, b' ' | b'\t'));
    matches!(marker, Some(b'-' | b'+' | b'*' | b'0'..=b'9' | b'>')).then(|| current.to_string())
}

fn in_list_context(text: &Rope, start: usize, line: &str) -> bool {
    let before = text.slice(..start);
    // Ordinary lists need no copy or line-by-line scan of the preceding
    // draft when it cannot contain a fence. Indented code needs its parent.
    let body = split_quote(line).1;
    if !code_indent(body) && !before.chunks().any(|s| s.contains('`') || s.contains('~')) {
        return true;
    }
    list_context(&before.to_string(), line)
}

fn code_indent(line: &str) -> bool {
    line.starts_with("    ") || line.trim_start_matches(' ').starts_with('\t')
}

// Reuse the empty marker and carry its quote and indentation to each sibling.
// Leave single items, prefixed clipboard blocks and mixed prose to native paste.
fn list_paste_suffix(marker: &str, clipboard: &str) -> Option<String> {
    let item = split_quote(marker).1.trim_start_matches([' ', '\t']);
    let prefix = &marker[..marker.len() - item.len()];
    let suffix = clipboard.strip_prefix(item)?;
    clipboard.lines().nth(1)?;
    if !clipboard
        .lines()
        .all(|line| list_prefix(line).is_some_and(|prefix| !prefix.is_empty()))
    {
        return None;
    }
    if prefix.is_empty() {
        return Some(suffix.to_owned());
    }
    let mut result = String::with_capacity(suffix.len());
    for (index, line) in suffix.split_inclusive('\n').enumerate() {
        if index > 0 {
            result.push_str(prefix);
        }
        result.push_str(line);
    }
    Some(result)
}

fn ordered_indent(text: &Rope, row: usize, line: &str, forward: bool) -> Option<usize> {
    let current = split_quote(line).1;
    let previous = preceding_item(text, row, line, forward)?;
    let body = split_quote(&previous).1;
    let marker = body.trim_start_matches(' ');
    if !marker.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let content = list_text(marker)?;
    let width = marker.len() - content.len();
    let offset = body.len() - marker.len();
    // Let the editor handle tabs and indented code after the delimiter.
    if marker[..width].contains('\t') || marker[..width].ends_with("     ") {
        return None;
    }
    let expected = if forward { offset } else { offset + width };
    (current.len() - current.trim_start_matches(' ').len() == expected).then_some(width)
}

fn parent_item(text: &Rope, row: usize, line: &str) -> Option<String> {
    let previous = preceding_item(text, row, line, false)?;
    let (quote, body) = split_quote(&previous);
    let parent = list_prefix(body)?;
    (!parent.is_empty()).then(|| format!("{quote}{parent}"))
}

// Tab nests beneath the preceding sibling. Shift+Tab and Enter on a
// blank item look past siblings to the first less-indented line.
fn preceding_item(text: &Rope, row: usize, line: &str, sibling: bool) -> Option<String> {
    let (quote, body) = split_quote(line);
    let indent = body.len() - body.trim_start_matches([' ', '\t']).len();
    if (!sibling && indent == 0) || body.trim().is_empty() {
        return None;
    }
    for previous in (0..row).rev() {
        let previous = text.slice_line(previous).to_string();
        let (prefix, rest) = split_quote(&previous);
        if prefix != quote || rest.trim().is_empty() {
            return None;
        }
        let offset = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        if offset < indent || (sibling && offset == indent) {
            return Some(previous);
        }
    }
    None
}

// A newline continues the current line. Otherwise replace the empty
// marker, retaining the enclosing quote when leaving a list.
fn next_item(line: &str) -> Option<String> {
    let (quote, body) = split_quote(line);
    if !quote.is_empty() && body.trim().is_empty() {
        let parent = &quote[..quote.rfind('>')?];
        return Some(if parent.contains('>') {
            parent.to_owned()
        } else {
            String::new()
        });
    }
    match list_prefix(body) {
        Some(prefix) if prefix.is_empty() => Some(quote.to_owned()),
        Some(prefix) => Some(format!("\n{quote}{prefix}")),
        None if !quote.is_empty() => Some(format!("\n{quote}")),
        None => None,
    }
}

fn list_prefix(line: &str) -> Option<String> {
    let body = line.trim_start_matches([' ', '\t']);
    let text = list_text(body)?;
    let marker = body.chars().next()?;
    if matches!(marker, '-' | '*')
        && body
            .chars()
            .all(|ch| ch == marker || matches!(ch, ' ' | '\t'))
        && body.matches(marker).count() >= 3
    {
        return None; // Thematic break.
    }
    let task = task_offset(line).is_some();
    let content = if task { &text[3..] } else { text };
    if content.starts_with("```") || content.starts_with("~~~") {
        return None;
    }
    if content.trim().is_empty() {
        return Some(String::new());
    }

    let mut prefix = line[..line.len() - text.len()].to_owned();
    if marker.is_ascii_digit() {
        let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let next = body[..digits].parse::<u32>().ok()? + 1;
        if next > 999_999_999 {
            return None;
        }
        let start = line.len() - body.len();
        prefix.replace_range(start..start + digits, &format!("{next:0digits$}"));
    }
    if task {
        prefix.push_str("[ ]");
        prefix.push_str(&content[..content.len() - content.trim_start_matches([' ', '\t']).len()]);
    }
    Some(prefix)
}

// Scan only on likely list items. Parsing the entire Markdown document on
// each keystroke would block typing in large drafts.
fn list_context(before: &str, line: &str) -> bool {
    let mut fence = None;
    for previous in before.lines() {
        let (prefix, rest) = split_quote(previous);
        let depth = prefix.matches('>').count();
        // Leaving the blockquote implicitly closes a fence opened in it.
        if let Some((_, _, opening_depth)) = fence {
            if depth > opening_depth {
                continue;
            }
            if depth < opening_depth {
                fence = None;
            }
        }
        let body = rest.trim_start_matches([' ', '\t']);
        let body = if fence.is_none() {
            list_text(body).unwrap_or(body)
        } else {
            body
        };
        if let Some(ch @ ('`' | '~')) = body.chars().next() {
            let rest = body.trim_start_matches(ch);
            let len = body.len() - rest.len();
            if let Some((open, width, _)) = fence {
                if open == ch && len >= width && rest.trim().is_empty() {
                    fence = None;
                }
            } else if len >= 3 && (ch == '~' || !rest.contains('`')) {
                fence = Some((ch, len, depth));
            }
        }
    }
    let (prefix, line) = split_quote(line);
    if fence.is_some_and(|(_, _, depth)| depth <= prefix.matches('>').count()) {
        return false;
    }
    // Four columns at the top level are indented code. Continue deeper
    // indentation only inside a list.
    if code_indent(line) {
        return before
            .lines()
            .rev()
            .take_while(|s| !s.trim().is_empty())
            .any(|s| {
                let (parent, s) = split_quote(s);
                parent == prefix && !code_indent(s) && list_text(s.trim_start()).is_some()
            });
    }
    true
}

fn format_line(line: &str, format: Format) -> String {
    let body = split_quote(line).1.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - body.len()];
    if matches!(format, Format::Heading) {
        let rest = body.trim_start_matches('#');
        if (1..=6).contains(&(body.len() - rest.len()))
            && let Some(title) = rest.strip_prefix(' ')
        {
            return format!("{indent}{title}");
        }
        return format!("{indent}# {body}");
    }
    if let Some(offset) = task_offset(line) {
        let mut changed = line.to_owned();
        changed.replace_range(
            offset + 1..offset + 2,
            if line[offset..].starts_with("[ ]") {
                "x"
            } else {
                " "
            },
        );
        return changed;
    }
    if let Some(text) = list_text(body) {
        return format!("{}[ ] {text}", &line[..line.len() - text.len()]);
    }
    format!("{indent}- [ ] {body}")
}

// Parse once for a block command, never for ordinary typing. A selection
// can begin inside a fence whose opening line is outside the selection.
fn checklist_literals(source: &str) -> std::collections::HashSet<usize> {
    use markdown::mdast::Node;

    let mut literal = std::collections::HashSet::new();
    if let Ok(root) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) {
        let mut stack = vec![&root];
        while let Some(node) = stack.pop() {
            if matches!(node, Node::Code(_) | Node::ThematicBreak(_)) {
                if let Some(position) = node.position() {
                    literal.extend(position.start.line..=position.end.line);
                }
            } else if let Some(children) = node.children() {
                stack.extend(children);
            }
        }
    }
    literal
}

fn lines(source: &str, selected: Range<usize>, format: Format) -> Edit {
    let range = line_range(source, selected.clone());
    let block = &source[range.clone()];
    let batch = matches!(format, Format::Task) && block.contains('\n');
    let protected = batch.then(|| {
        (
            source[..range.start]
                .bytes()
                .filter(|&b| b == b'\n')
                .count()
                + 1,
            checklist_literals(source),
        )
    });
    let replacement = block
        .split('\n')
        .enumerate()
        .map(|(index, line)| {
            if protected.as_ref().is_some_and(|(first, literal)| {
                split_quote(line).1.trim().is_empty() || literal.contains(&(first + index))
            }) {
                return line.to_owned();
            }
            format_line(line, format)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let end = range.start + replacement.len();
    let selection = if selected.is_empty() {
        let cursor = end
            .saturating_sub(range.end - selected.end)
            .max(range.start);
        let cursor = replacement.floor_char_boundary(cursor - range.start) + range.start;
        cursor..cursor
    } else {
        range.start..end
    };
    Edit {
        range,
        replacement,
        selection,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dashtext_core::Scope;
    use gpui_kit::AppContext as _;
    use gpui_kit::Entity;
    use gpui_kit::TestAppContext;
    use gpui_kit::WindowHandle;
    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::library::Library;
    use crate::test_support;

    fn render_edit(source: &str, edit: Edit) -> (String, Range<usize>) {
        let mut text = source.to_owned();
        text.replace_range(edit.range, &edit.replacement);
        (text, edit.selection)
    }

    #[test]
    fn wrapping_is_reversible_for_a_cursor_selection_or_complete_span() {
        let source = "🧐 café";
        let (wrapped, selected) = render_edit(source, inline(source, 5..10, "**"));
        assert_eq!(wrapped, "🧐 **café**");
        assert_eq!(&wrapped[selected.clone()], "café");
        assert_eq!(
            render_edit(&wrapped, inline(&wrapped, selected, "**")),
            (source.to_owned(), 5..10)
        );
        assert_eq!(
            render_edit(&wrapped, inline(&wrapped, 5..14, "**")),
            (source.to_owned(), 5..10)
        );
        assert_eq!(
            render_edit(source, inline(source, 4..4, "_")),
            ("🧐__ café".into(), 5..5)
        );
    }

    #[test]
    fn emphasis_leaves_selected_whitespace_outside_the_marks() {
        let source = "  café\t";
        for marker in ["**", "_"] {
            let (result, selected) = render_edit(source, inline(source, 0..source.len(), marker));
            assert_eq!(result, format!("  {marker}café{marker}\t"));
            assert_eq!(&result[selected.clone()], "café");
            assert_eq!(
                render_edit(&result, inline(&result, selected, marker)).0,
                source
            );
            assert_eq!(render_edit("  ", inline("  ", 0..2, marker)).0, "  ");
        }
    }

    #[test]
    fn partial_block_emphasis_respects_selection_edges_and_fences() {
        let source = "Before café  \n\n~~~\nexample\n~~~\n\nNext after";
        let range = "Before ".len()..source.len() - " after".len();
        let (text, selected) = render_edit(source, inline(source, range.clone(), "_"));
        assert_eq!(text, "Before _café_  \n\n~~~\nexample\n~~~\n\n_Next_ after");
        assert_eq!(
            render_edit(&text, inline(&text, selected, "_")),
            (source.to_owned(), range)
        );
    }

    #[gpui_kit::test]
    fn emphasis_across_blocks_preserves_structure_and_undo(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        let text = "# Café\n\n> - [ ] Tea\n> - **Milk**\n\n~~~\nexample\n~~~";
        let bold = "# **Café**\n\n> - [ ] **Tea**\n> - **Milk**\n\n~~~\nexample\n~~~";
        keys(
            cx,
            window,
            &[&format!("text:{text}"), "secondary-a", "secondary-b"],
        );
        assert_eq!(test_support::contents(cx, Scope::Inbox), [bold]);
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [text]);
        keys(cx, window, &["secondary-a", "secondary-b", "secondary-b"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [text.replace("**Milk**", "Milk")]
        );
    }

    #[test]
    fn inline_code_keeps_literal_ticks_and_significant_spaces() {
        for text in ["café `x`", "`", "a``b", " café ", "   ", "`a` and `b`"] {
            let range = 0..text.len();
            let (wrapped, selected) = render_edit(text, inline(text, range.clone(), "`"));
            assert_eq!(&wrapped[selected.clone()], text);
            assert_eq!(
                markdown::to_html(&wrapped),
                format!("<p><code>{text}</code></p>")
            );
            for selection in [selected, 0..wrapped.len()] {
                assert_eq!(
                    render_edit(&wrapped, inline(&wrapped, selection, "`")),
                    (text.to_owned(), range.clone())
                );
            }
        }
    }

    #[test]
    fn inline_code_unwraps_the_full_surrounding_delimiter() {
        let source = "See ``abc``.";
        assert_eq!(
            render_edit(source, inline(source, 6..9, "`")),
            ("See abc.".into(), 4..7)
        );
    }

    #[gpui_kit::test]
    fn inline_code_with_literal_ticks_is_one_undo_step(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        keys(cx, window, &["text:Use `x`", "secondary-a", "secondary-e"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["`` Use `x` ``"]);
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Use `x`"]);
    }

    #[test]
    fn line_commands_preserve_indentation_and_exclude_the_next_line() {
        let source = "  * bread\n  - [X] tea\ncoffee";
        let selection = 0..source.find("coffee").expect("third line");
        let (tasks, selected) = render_edit(source, lines(source, selection, Format::Task));
        assert_eq!(tasks, "  * [ ] bread\n  - [ ] tea\ncoffee");
        assert_eq!(&tasks[selected], "  * [ ] bread\n  - [ ] tea");
        assert!(task_offset("- [x]link").is_none());
        assert!(task_offset("not a task [ ]").is_none());
        assert_eq!(
            render_edit("éclair", lines("éclair", 2..2, Format::Heading)),
            ("# éclair".into(), 4..4)
        );
        assert_eq!(
            render_edit("## 文", lines("## 文", 0..0, Format::Heading)),
            ("文".into(), 0..0)
        );
    }

    fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<DraftEditor>) {
        let (window, editor) = test_support::open(cx, |window, cx| {
            cx.new(|cx| DraftEditor::new(Library::global(cx), window, cx))
        });
        cx.update_window(window.into(), |_, window, cx| {
            editor
                .read(cx)
                .input
                .clone()
                .update(cx, |state, cx| state.focus(window, cx));
        })
        .expect("open");
        cx.run_until_parked();
        (window, editor)
    }

    fn keys(cx: &mut TestAppContext, window: WindowHandle<Root>, keys: &[&str]) {
        for key in keys {
            cx.update_window(window.into(), |_, window, cx| {
                if let Some(text) = key.strip_prefix("text:") {
                    window.input(text, cx);
                } else {
                    window.press(key, cx);
                }
            })
            .expect("editor");
            cx.run_until_parked();
        }
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn tab_in_fenced_table_keeps_native_indent(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _editor) = open(cx);
        let code = "```md\n| x | y |\n| - | - |\n| a | b |";
        keys(cx, window, &[&format!("text:{code}"), "tab", "text:x"]);
        let drafts = test_support::contents(cx, Scope::Inbox);
        let indent = drafts[0]
            .strip_prefix(code)
            .and_then(|s| s.strip_suffix('x'))
            .expect("indent");
        assert!(!indent.is_empty() && indent.chars().all(|c| matches!(c, ' ' | '\t')));
    }

    #[gpui_kit::test]
    fn table_keys_select_cells_append_and_undo(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let table = "| Item | Cost |\n| :-- | --: |\n| 茶 | 3 |";
        keys(cx, window, &[&format!("text:{table}")]);
        let selection =
            |cx: &mut TestAppContext| cx.update(|c| editor.read(c).input.read(c).selected_range());
        keys(cx, window, &["shift-tab"]);
        assert_eq!(&table[selection(cx)], "茶");
        keys(cx, window, &["shift-tab"]);
        assert_eq!(&table[selection(cx)], "Cost");
        keys(cx, window, &["tab", "tab"]);
        assert_eq!(&table[selection(cx)], "3");
        assert_eq!(test_support::contents(cx, Scope::Inbox), [table]);
        keys(cx, window, &["tab"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{table}\n|  |  |")]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [table]);
        keys(
            cx,
            window,
            &["secondary-end", "tab", "text:咖啡", "tab", "text:5"],
        );
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{table}\n| 咖啡 | 5 |")]
        );
    }

    #[test]
    fn ordered_tasks_preserve_markers_and_whitespace() {
        for (source, changed) in [
            ("  16.  [ ] label", "  16.  [x] label"),
            ("2)\t[X] 日", "2)\t[ ] 日"),
            ("  03. text", "  03. [ ] text"),
        ] {
            assert_eq!(format_line(source, Format::Task), changed);
        }
        assert!(task_offset("1234567890. [ ] no").is_none());
        assert!(task_offset("3.[ ] no").is_none());
    }

    #[gpui_kit::test]
    fn section_selection_in_a_draft_is_undoable_after_replacement(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let text = "# A\n## Café\nbody\n### Child\nmore\n# B";
        keys(cx, window, &[&format!("text:{text}")]);
        cx.update_window(window.into(), |_, w, c| {
            editor
                .read(c)
                .input
                .clone()
                .update(c, |input, c| input.set_selected_range(14..14, c));
            w.dispatch_action(Box::new(crate::commands::SelectSection), c);
        })
        .expect("section");
        cx.run_until_parked();
        let selected = cx.update(|c| editor.read(c).input.read(c).selected_range());
        assert_eq!(&text[selected], "## Café\nbody\n### Child\nmore\n");
        // One paste, not a sequence of individual keystrokes.
        cx.update_window(window.into(), |_, w, c| {
            editor
                .read(c)
                .input
                .clone()
                .update(c, |input, c| input.replace("## New\n", w, c));
        })
        .expect("replace section");
        keys(cx, window, &[]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["# A\n## New\n# B"]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [text]);
    }

    #[gpui_kit::test]
    fn outline_keys_skip_code_and_stop_at_document_edges(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let text = "# First\n\n~~~md\n## Example\n~~~\n\nRésumé\n---\n\n# Last";
        keys(cx, window, &[&format!("text:{text}")]);
        let middle = text.find("Résumé").expect("middle");
        let last = text.rfind('#').expect("last");
        for (key, offset) in [
            ("secondary-pageup", last),
            ("secondary-pageup", middle),
            ("secondary-pageup", 0),
            ("secondary-pageup", 0),
            ("secondary-pagedown", middle),
            ("secondary-pagedown", last),
            ("secondary-pagedown", last),
        ] {
            keys(cx, window, &[key]);
            assert_eq!(cx.update(|c| editor.read(c).input.read(c).cursor()), offset);
        }
        assert_eq!(test_support::contents(cx, Scope::Inbox), [text]);
    }

    #[gpui_kit::test]
    fn outline_jumps_to_duplicate_heading_in_live_text(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let text = "# First\n\n## Résumé\n\n### Résumé\n\n# Last";
        cx.update_window(window.into(), |_, w, c| {
            w.input(text, c);
            w.press("secondary-shift-o", c);
        })
        .expect("outline");
        cx.run_until_parked();
        keys(cx, window, &["text:RÉSUMÉ", "down", "enter"]);
        let offset = text.find("###").expect("heading");
        assert_eq!(
            cx.update(|c| editor.read(c).input.read(c).selected_range()),
            offset..offset
        );
        keys(cx, window, &["text:here "]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [text.replace("###", "here ###")]
        );
    }

    #[gpui_kit::test]
    fn outline_scrolls_to_distant_section(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let body = "body\n".repeat(120);
        let source = format!("# Start\n{body}## Middle\n{body}# End");
        let offset = source.find("## Middle").expect("section");
        cx.update_window(window.into(), |_, w, c| {
            editor
                .read(c)
                .input
                .clone()
                .update(c, |state, c| state.replace(source, w, c));
            w.render_frame(c);
        })
        .expect("long draft");
        keys(cx, window, &["secondary-shift-o", "text:Middle", "enter"]);
        cx.update_window(window.into(), |_, w, c| {
            w.render_frame(c);
            let input = editor.read(c).input.read(c);
            assert_eq!(input.selected_range(), offset..offset);
            let bounds = input
                .range_to_bounds(&(offset..offset + 1))
                .expect("visible heading");
            assert!(bounds.center().y >= gpui_kit::Pixels::default());
            assert!(bounds.center().y < w.viewport_size().height);
        })
        .expect("scroll to heading");
    }

    #[gpui_kit::test]
    fn outline_rejects_obsolete_offsets(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        keys(
            cx,
            window,
            &["text:# One", "enter", "text:# Two", "secondary-shift-o"],
        );
        cx.update_window(window.into(), |_, w, c| {
            editor.read(c).input.clone().update(c, |state, c| {
                state.set_selected_range(0..state.value().len(), c);
                state.replace("replaced", w, c);
                state.set_selected_range(2..2, c);
            });
        })
        .expect("replace");
        keys(cx, window, &["enter"]);
        assert_eq!(
            cx.update(|c| editor.read(c).input.read(c).selected_range()),
            2..2
        );
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["replaced"]);
    }

    #[test]
    fn continue_lists_without_treating_code_or_rules_as_items() {
        for (line, next) in [
            ("+ a", "\n+ "),
            ("  > ", ""),
            ("> > ", "> "),
            (">   - [ ] ", "> "),
            (">   - [x] item", "\n>   - [ ] "),
            ("  09.  [X] кофе", "\n  10.  [ ] "),
            ("  2)\t日", "\n  3)\t"),
            ("- [x]link", "\n- "),
            ("  * [ ] ", ""),
            ("7) ", ""),
        ] {
            assert_eq!(next_item(line).as_deref(), Some(next));
        }
        for line in ["plain text", "-1", "3.14", "- - -", "* * *", "999999999. a"] {
            assert_eq!(next_item(line), None);
        }
        assert!(!list_context("~~~md\n", "- code"));
        assert_eq!(next_item("- ~~~md"), None);
        assert!(!list_context("- ~~~md\n", "  - code"));
        assert!(!list_context("````\n```\n", "- code"));
        assert!(list_context("````\n````\n", "- list"));
        assert!(!list_context("", "    - code"));
        assert!(list_context("- list\n", "    - nested"));
    }

    #[gpui_kit::test]
    fn tab_indents_list_item_and_undo_restores_the_caret(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let source = "- [x] café 🍵\n- [ ] ";
        keys(cx, window, &["text:- [x] café 🍵", "enter", "tab"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["- [x] café 🍵\n  - [ ] "]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [source]);
        assert_eq!(
            cx.update(|c| editor.read(c).input.read(c).selected_range()),
            source.len()..source.len()
        );
        keys(cx, window, &["tab", "text:茶", "shift-tab"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{source}茶")]
        );
    }

    #[gpui_kit::test]
    fn quoted_task_indent_keeps_the_quote_and_caret(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let original = "> > - [x] café 🍵\n> > - [ ] 茶";
        let nested = "> > - [x] café 🍵\n> >   - [ ] 茶";
        keys(cx, window, &[&format!("text:{original}"), "left", "tab"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [nested]);
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [original]);
        let caret = original.len() - "茶".len();
        assert_eq!(
            cx.update(|c| editor.read(c).input.read(c).selected_range()),
            caret..caret
        );
        keys(cx, window, &["tab", "shift-tab", "text:緑"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["> > - [x] café 🍵\n> > - [ ] 緑茶"]
        );
    }

    #[gpui_kit::test]
    fn checklist_selection_preserves_separators_and_literal_examples(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        let source = "Todo\n\n    - [ ] example\n\n---\n> \n> - [ ] 茶\n\n~~~md\n- [x] demo\n~~~";
        keys(
            cx,
            window,
            &[
                &format!("text:{source}"),
                "secondary-a",
                "secondary-shift-x",
            ],
        );
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["- [ ] Todo\n\n    - [ ] example\n\n---\n> \n> - [x] 茶\n\n~~~md\n- [x] demo\n~~~"]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [source]);
    }

    #[gpui_kit::test]
    fn selected_quoted_items_indent_inside_markers_and_undo(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let original = "🌿\n> - [x] café\n> 2) 茶\nNext";
        let selected = original.find("café").expect("start")..original.find("Next").expect("end");
        keys(cx, window, &[&format!("text:{original}")]);
        cx.update(|c| {
            editor
                .read(c)
                .input
                .clone()
                .update(c, |input, c| input.set_selected_range(selected.clone(), c));
        });
        keys(cx, window, &["tab"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["🌿\n>   - [x] café\n>   2) 茶\nNext"]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [original]);
        assert_eq!(
            cx.update(|c| editor.read(c).input.read(c).selected_range()),
            selected
        );
        keys(cx, window, &["tab", "shift-tab"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [original]);
    }

    #[gpui_kit::test]
    fn undo_restores_caret_after_task_toggle_and_empty_list_exit(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let source = "- [x] café 🍵";
        keys(
            cx,
            window,
            &[
                &format!("text:{source}"),
                "left",
                "secondary-shift-x",
                "secondary-z",
            ],
        );
        let at = source.len() - "🍵".len();
        assert_eq!(
            cx.update(|c| editor.read(c).input.read(c).selected_range()),
            at..at
        );
        keys(cx, window, &["end", "enter", "enter", "secondary-z"]);
        let at = source.len() + "\n- [ ] ".len();
        assert_eq!(
            cx.update(|c| editor.read(c).input.read(c).selected_range()),
            at..at
        );
        keys(cx, window, &["text:tea"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{source}\n- [ ] tea")]
        );
    }

    #[gpui_kit::test]
    fn tab_keeps_native_inline_spacing_outside_lists(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        for source in [
            "Notes",
            "```md\n- [ ] example",
            "> ~~~md\n> - [ ] example",
            "> plain quote",
            "    - example",
            "- - -",
        ] {
            keys(
                cx,
                window,
                &["secondary-a", &format!("text:{source}"), "tab", "text:x"],
            );
            assert_eq!(
                test_support::contents(cx, Scope::Inbox),
                [format!("{source}  x")]
            );
        }
    }

    #[gpui_kit::test]
    fn list_enter_continues_exits_and_undoes_as_one_edit(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        keys(cx, window, &["text:  9) [x] café 🍵", "enter"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["  9) [x] café 🍵\n  10) [ ] "]
        );
        keys(cx, window, &["enter", "secondary-z"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["  9) [x] café 🍵\n  10) [ ] "]
        );
        keys(cx, window, &["end", "enter", "text:Notes"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["  9) [x] café 🍵\nNotes"]
        );
        keys(
            cx,
            window,
            &["secondary-a", "text:* 水", "enter", "secondary-z"],
        );
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["* 水"]);
        keys(cx, window, &["shift-enter", "text:Next"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["* 水\nNext"]);
    }

    #[gpui_kit::test]
    fn tab_aligns_with_numbered_parent_and_shift_tab_reverses_it(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        for quote in ["", "> "] {
            let parent = format!("{quote}10. [x] café 🍵");
            let flat = format!("{parent}\n{quote}11. [ ] tea");
            let nested = format!("{parent}\n{quote}    11. [ ] tea");
            keys(cx, window, &["secondary-a", &format!("text:{flat}"), "tab"]);
            assert_eq!(test_support::contents(cx, Scope::Inbox), [nested.as_str()]);
            keys(cx, window, &["shift-tab"]);
            assert_eq!(test_support::contents(cx, Scope::Inbox), [flat.as_str()]);
            keys(cx, window, &["secondary-z"]);
            assert_eq!(test_support::contents(cx, Scope::Inbox), [nested.as_str()]);
        }
    }

    #[gpui_kit::test]
    fn nested_enter_returns_to_the_parent_numbering_and_is_undoable(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        let source = "> 09) [x] café 🍵\n>     * [x] tea\n>       + child";
        keys(cx, window, &[&format!("text:{source}"), "enter", "enter"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{source}\n>     * [ ] ")]
        );
        keys(cx, window, &["enter"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{source}\n> 10) [ ] ")]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{source}\n>     * [ ] ")]
        );
    }

    #[gpui_kit::test]
    fn pasting_a_list_reuses_only_an_identical_empty_marker(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        let pasted = "- [ ] café\n  - [x] 🍵\n- [ ] tea";
        cx.update(|c| c.write_to_clipboard(gpui_kit::ClipboardItem::new_string(pasted.into())));
        keys(cx, window, &["text:- [x] start", "enter", "secondary-v"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("- [x] start\n{pasted}")]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["- [x] start\n- [ ] "]
        );
        for other in ["- single\n", "- first\nparagraph", "* a\n* b", "- a\n- - -"] {
            assert!(list_paste_suffix("- ", other).is_none());
        }
    }

    #[gpui_kit::test]
    fn paste_keeps_tasks_inside_their_quoted_parent_and_undo_restores_marker(
        cx: &mut TestAppContext,
    ) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        let source = "> 10. café\n>     - [ ] ";
        let pasted = "- [ ] tea\n  * [x] 🍵\n- [x] milk";
        cx.update(|c| c.write_to_clipboard(gpui_kit::ClipboardItem::new_string(pasted.into())));
        keys(cx, window, &[&format!("text:{source}")]);
        keys(cx, window, &["secondary-v"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{source}tea\n>       * [x] 🍵\n>     - [x] milk")]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [source]);
    }

    #[test]
    fn paste_preserves_line_endings_without_adding_a_trailing_prefix() {
        assert_eq!(
            list_paste_suffix("  - ", "- one\r\n- two\r\n").as_deref(),
            Some("one\r\n  - two\r\n")
        );
        assert!(list_paste_suffix("> - ", "> - one\n> - two").is_none());
        assert!(list_paste_suffix("  - ", "  - one\n  - two").is_none());
        assert!(list_paste_suffix("  - [ ] ", "- [x] one\n- two").is_none());
    }

    #[gpui_kit::test]
    fn pasted_nested_quote_continues_and_exits_one_level_per_enter(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        let pasted = "> Notes\n> > 09. [x] café 🍵";
        cx.update(|c| c.write_to_clipboard(gpui_kit::ClipboardItem::new_string(pasted.into())));
        keys(cx, window, &["secondary-v"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [pasted]);
        keys(cx, window, &["enter"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{pasted}\n> > 10. [ ] ")]
        );
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [pasted]);
        keys(
            cx,
            window,
            &[
                "end",
                "enter",
                "enter",
                "enter",
                "text:quote",
                "enter",
                "text:more",
            ],
        );
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            [format!("{pasted}\n> quote\n> more")]
        );
    }

    #[test]
    fn quote_markers_stay_outside_tasks_headings_and_code() {
        assert_eq!(
            format_line(">   - [X] item", Format::Task),
            ">   - [ ] item"
        );
        assert_eq!(format_line(">> title", Format::Heading), ">> # title");
        assert!(!list_context("> ~~~\n", "> - code"));
        assert!(list_context("> ~~~\n", "- outside"));
        assert!(!list_context("~~~\n> ~~~\n", "- still code"));
        assert!(!list_context("> text\n", ">     - code"));
        assert!(list_context("> - parent\n", ">     - nested"));
    }

    #[gpui_kit::test]
    fn enter_in_code_and_inside_a_list_line_keeps_native_behavior(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        keys(cx, window, &["text:```md\n- example", "enter", "text:more"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["```md\n- example\nmore"]
        );
        keys(cx, window, &["secondary-a", "text:- abc", "left", "enter"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["- ab\nc"]);
    }

    #[gpui_kit::test]
    fn keyboard_formatting_and_undo_reach_storage(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _) = open(cx);
        keys(cx, window, &["text:Pack", "secondary-a", "secondary-b"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["**Pack**"]);
        keys(cx, window, &["secondary-z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Pack"]);
        for (key, expected) in [
            ("secondary-i", "_Pack_"),
            ("secondary-e", "`Pack`"),
            ("secondary-alt-h", "# Pack"),
        ] {
            keys(cx, window, &["secondary-a", key]);
            assert_eq!(test_support::contents(cx, Scope::Inbox), [expected]);
            keys(cx, window, &[key]);
            assert_eq!(test_support::contents(cx, Scope::Inbox), ["Pack"]);
        }
        keys(cx, window, &["secondary-shift-x"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["- [ ] Pack"]);
        keys(cx, window, &["secondary-shift-x"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["- [x] Pack"]);
    }

    #[gpui_kit::test]
    fn refresh_applies_an_append_but_preserves_pending_input(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        keys(cx, window, &["text:Original"]);
        let id = cx.update(|cx| editor.read(cx).draft_id().expect("id"));
        let external = dashtext_core::Store::open(&dir.path().join("library.db")).expect("db");
        external
            .extend_draft(id, "First", false)
            .expect("first append");
        cx.update_window(window.into(), |_, window, cx| {
            editor.update(cx, |editor, cx| editor.refresh(window, cx));
        })
        .expect("window");
        assert_eq!(
            cx.update(|cx| editor.read(cx).action_text(cx)),
            "Original\nFirst"
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.input(" pending", cx);
            external
                .extend_draft(id, "Second", false)
                .expect("second append");
            editor.update(cx, |editor, cx| {
                editor.refresh(window, cx);
                assert_eq!(editor.action_text(cx), "Original\nFirst pending");
                editor.save(cx);
                assert!(editor.draft().expect("copy").has_tag("conflict"));
            });
        })
        .expect("window");
        assert_eq!(
            external
                .draft(id)
                .expect("read")
                .expect("original")
                .content(),
            "Original\nFirst\nSecond"
        );
    }

    #[gpui_kit::test]
    fn trash_allows_search_but_not_formatting_or_replacement(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let store = dashtext_core::Store::open(&dir.path().join("library.db")).expect("db");
        let trashed = store
            .create_draft("Tea", Folder::Trash, false)
            .expect("draft");
        cx.update_window(window.into(), |_, window, cx| {
            editor.update(cx, |editor, cx| editor.open(trashed, window, cx));
        })
        .expect("window");
        keys(
            cx,
            window,
            &[
                "secondary-a",
                "secondary-b",
                "secondary-shift-x",
                "secondary-shift-r",
            ],
        );
        cx.update(|cx| {
            let editor = editor.read(cx);
            assert_eq!(editor.action_text(cx), "Tea");
            let search = editor.input.read(cx).search_session();
            assert!(search.open && !search.replace_mode);
        });
    }

    #[gpui_kit::test]
    fn clicking_brackets_toggles_only_the_clicked_task(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        keys(cx, window, &["text:- [ ] tea\n- [x] bread"]);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let position = editor
                .read(cx)
                .input
                .read(cx)
                .range_to_bounds(&(2..5))
                .expect("checkbox bounds")
                .center();
            window.drag(position, position, cx);
        })
        .expect("open");
        keys(cx, window, &[]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["- [x] tea\n- [x] bread"]
        );
    }

    #[gpui_kit::test]
    fn clicking_task_examples_inside_code_leaves_them_alone(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let text = "```md\n- [ ] example\n```\n\n    - [ ] literal";
        keys(cx, window, &[&format!("text:{text}")]);
        for (offset, _) in text.match_indices("[ ]") {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                let position = editor
                    .read(cx)
                    .input
                    .read(cx)
                    .range_to_bounds(&(offset..offset + 3))
                    .expect("literal")
                    .center();
                window.drag(position, position, cx);
            })
            .expect("click literal");
            keys(cx, window, &[]);
            assert_eq!(test_support::contents(cx, Scope::Inbox), [text]);
        }
    }

    #[gpui_kit::test]
    fn writing_modes_and_native_replace_include_pending_edits(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        keys(cx, window, &["text:tea tea", "secondary-shift-m"]);
        assert!(cx.update(|cx| editor.read(cx).split_preview()));
        keys(cx, window, &["secondary-shift-f"]);
        assert!(cx.update(|cx| editor.read(cx).focus_mode() && !editor.read(cx).split_preview()));
        keys(cx, window, &["secondary-shift-f", "secondary-shift-r"]);
        cx.update_window(window.into(), |_, window, cx| {
            editor.read(cx).input.clone().update(cx, |input, cx| {
                assert!(input.search_session().open && input.search_session().replace_mode);
                input.set_search_query("tea", false, cx);
                assert_eq!(input.replace_all_search_matches("coffee", window, cx), 2);
            });
        })
        .expect("editor");
        keys(cx, window, &["escape"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["coffee coffee"]);
    }

    #[gpui_kit::test]
    fn long_preview_follows_autosave_and_short_notes_update_immediately(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        keys(cx, window, &["text:Note", "secondary-shift-m"]);
        let body = "A short paragraph of text.\n\n".repeat(1220);
        assert!(body.len() > super::super::LIVE_UPDATE_LIMIT);
        cx.update_window(window.into(), |_, w, c| {
            editor.read(c).input.clone().update(c, |input, c| {
                input.replace(body.clone(), w, c);
            });
        })
        .expect("paste");
        cx.run_until_parked();
        cx.update(|c| {
            assert_eq!(
                editor
                    .read(c)
                    .preview
                    .as_ref()
                    .expect("open preview")
                    .source
                    .as_ref(),
                "Note"
            );
        });
        keys(cx, window, &[]);
        let expected = format!("Note{body}");
        cx.update(|c| {
            let preview = editor.read(c).preview.as_ref().expect("open preview");
            assert_eq!(preview.source.as_ref(), expected.as_str());
            assert_eq!(
                preview.state.read(c).rendered_text().source(),
                expected.as_str()
            );
            assert_eq!(
                editor.read(c).stats(),
                dashtext_core::TextStats::of(&expected)
            );
        });
        cx.update_window(window.into(), |_, w, c| {
            w.press("secondary-a", c);
            w.input("New", c);
        })
        .expect("shorten");
        cx.run_until_parked();
        cx.update(|c| {
            assert_eq!(
                editor
                    .read(c)
                    .preview
                    .as_ref()
                    .expect("open preview")
                    .source
                    .as_ref(),
                "New"
            );
        });
        keys(cx, window, &[]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["New"]);
        cx.update_window(window.into(), |_, w, c| {
            editor.update(c, |editor, c| editor.restore("Restored".into(), w, c));
            assert_eq!(
                editor
                    .read(c)
                    .preview
                    .as_ref()
                    .expect("open preview")
                    .source
                    .as_ref(),
                "Restored"
            );
            assert_eq!(editor.read(c).stats().characters(), 8);
        })
        .expect("restore");
    }

    #[gpui_kit::test]
    fn reopening_preview_reuses_only_the_current_drafts_parse(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let toggle = "secondary-shift-m";
        keys(cx, window, &["text:Original", toggle]);
        let state = cx.update(|c| {
            editor
                .read(c)
                .preview
                .as_ref()
                .expect("open preview")
                .state
                .clone()
        });
        keys(cx, window, &[toggle, toggle]);
        cx.update(|c| {
            assert_eq!(
                editor
                    .read(c)
                    .preview
                    .as_ref()
                    .expect("open preview")
                    .state
                    .entity_id(),
                state.entity_id()
            );
        });

        keys(cx, window, &[toggle, "text: revised", toggle]);
        let revised = cx.update(|c| {
            let preview = editor.read(c).preview.as_ref().expect("open preview");
            assert_eq!(
                preview.state.read(c).rendered_text().source(),
                "Original revised"
            );
            assert_ne!(preview.state.entity_id(), state.entity_id());
            preview.state.entity_id()
        });

        cx.update_window(window.into(), |_, w, c| {
            editor.update(c, |editor, c| editor.new_draft(w, c));
            let preview = editor.read(c).preview.as_ref().expect("open preview");
            assert_ne!(preview.state.entity_id(), revised);
            assert!(preview.state.read(c).rendered_text().is_empty());
        })
        .expect("new draft");
    }

    #[gpui_kit::test]
    fn idle_preview_only_reuses_the_current_long_draft(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        keys(cx, window, &["text:Short"]);
        assert!(cx.update(|c| editor.read(c).preview.is_none()));
        let source = "# Notes\n\nA paragraph about café menus.\n\n".repeat(1024);
        cx.update_window(window.into(), |_, w, c| {
            editor.read(c).input.clone().update(c, |input, c| {
                input.set_selected_range(0..input.text().len(), c);
                input.replace(source.clone(), w, c);
            });
        })
        .expect("seed long draft");
        cx.run_until_parked();
        keys(cx, window, &[]);
        keys(cx, window, &[]);
        let prepared = cx.update(|c| {
            let preview = editor.read(c).preview.as_ref().expect("idle parse");
            assert!(!preview.visible);
            assert_eq!(preview.state.read(c).rendered_text().source(), source);
            preview.state.entity_id()
        });
        keys(cx, window, &["secondary-shift-m"]);
        cx.update(|c| {
            let preview = editor.read(c).preview.as_ref().expect("open preview");
            assert!(preview.visible);
            assert_eq!(preview.state.entity_id(), prepared);
        });
        keys(cx, window, &["secondary-shift-m"]);
        cx.update_window(window.into(), |_, w, c| {
            editor.update(c, |editor, c| editor.new_draft(w, c));
        })
        .expect("switch");
        keys(cx, window, &[]);
        assert!(cx.update(|c| editor.read(c).preview.is_none()));
    }

    #[gpui_kit::test]
    fn reopening_long_preview_extends_only_safe_appends(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let toggle = "secondary-shift-m";
        let source = format!("[name][id]\n\n{}End", "words ".repeat(6000));
        cx.update_window(window.into(), |_, w, c| {
            editor.read(c).input.clone().update(c, |input, c| {
                input.replace(source, w, c);
            });
        })
        .expect("seed long draft");
        keys(cx, window, &[toggle]);
        let state = |cx: &mut TestAppContext| {
            cx.update(|c| {
                let preview = editor.read(c).preview.as_ref().expect("preview");
                assert_eq!(
                    preview.state.read(c).rendered_text().source(),
                    preview.source.as_ref()
                );
                preview.state.entity_id()
            })
        };
        let initial = state(cx);
        keys(cx, window, &[toggle, "text: **more**", toggle]);
        assert_eq!(initial, state(cx));
        keys(
            cx,
            window,
            &[toggle, "text:\n\n[id]: https://example.com", toggle],
        );
        let with_link = state(cx);
        assert_ne!(initial, with_link);
        keys(cx, window, &[toggle, "secondary-a", "text:Changed", toggle]);
        assert_ne!(state(cx), with_link);
    }

    #[gpui_kit::test]
    #[ignore = "manual Markdown preview benchmark"]
    fn markdown_reopen_benchmark(cx: &mut TestAppContext) {
        use std::time::Instant;

        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        let toggle = "secondary-shift-m";
        for repeats in [4, 1024] {
            let text = "# Notes\n\n- [ ] Follow up with café staff about next week’s menu.\n\n"
                .repeat(repeats);
            cx.update_window(window.into(), |_, w, c| {
                editor.read(c).input.clone().update(c, |input, c| {
                    input.set_selected_range(0..input.text().len(), c);
                    input.replace(text.clone(), w, c);
                });
            })
            .expect("seed draft");
            keys(cx, window, &[toggle, toggle]);
            let mut reopen = Vec::new();
            let mut cold = Vec::new();
            for _ in 0..7 {
                keys(cx, window, &["text:More **notes**.\n\n"]);
                // Same source in both trials. Drop the cache for the second
                // open to reproduce the previous full parse after a hidden edit.
                let mut rendered = None;
                for (reset, times) in [(false, &mut reopen), (true, &mut cold)] {
                    if reset {
                        cx.update(|c| editor.update(c, |editor, _| editor.preview = None));
                    }
                    let start = Instant::now();
                    keys(cx, window, &[toggle]);
                    cx.update_window(window.into(), |_, w, c| w.render_frame(c))
                        .expect("preview frame");
                    cx.run_until_parked();
                    times.push(start.elapsed());
                    let result = cx.update(|c| {
                        let preview = editor.read(c).preview.as_ref().expect("preview");
                        let parsed = preview.state.read(c).rendered_text();
                        assert_eq!(parsed.source(), preview.source.as_ref());
                        parsed.as_str().to_owned()
                    });
                    if let Some(previous) = rendered.replace(result.clone()) {
                        assert_eq!(previous, result);
                    }
                    keys(cx, window, &[toggle]);
                }
            }
            reopen.sort_unstable();
            cold.sort_unstable();
            eprintln!(
                "{} bytes hidden append reopen median normal={:?} cold={:?}",
                text.len(),
                reopen[3],
                cold[3]
            );
        }
    }

    // Call right after a save. A middle edit replaces the preview, so the first
    // value covers a full parse and a frame that measures every block. GPUI
    // releases those layout nodes at the end of the following frame. Draw that
    // frame here, or the first Page Up is charged for the cleanup.
    fn measure_refresh(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
    ) -> (Duration, Duration) {
        use std::time::Instant;
        let start = Instant::now();
        cx.run_until_parked();
        let refresh = start.elapsed();
        let start = Instant::now();
        cx.update_window(window.into(), |_, w, c| w.render_frame(c))
            .expect("frame after refresh");
        (refresh, start.elapsed())
    }

    fn measure_paging(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
    ) -> (Duration, Duration, Duration) {
        use std::time::Instant;
        let key = gpui_kit::Keystroke::parse("pageup").expect("key");
        // Unlike press, this draws no frame before the key.
        let mut page = || {
            let start = Instant::now();
            cx.update_window(window.into(), |_, w, c| {
                w.dispatch_keystroke(key.clone(), c);
            })
            .expect("scroll");
            cx.run_until_parked();
            start.elapsed()
        };
        let page_up = page();
        // Drain the delayed preview follow once, as when the reader
        // releases the key.
        let mut pages: [Duration; 5] = std::array::from_fn(|_| page());
        pages.sort_unstable();
        let paging = pages[2];
        let start = Instant::now();
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.render_frame(c))
            .expect("render after scrolling");
        let follow = start.elapsed();
        (page_up, paging, follow)
    }

    // Run with --ignored --nocapture. These are GPUI test frames, not GPU timings.
    #[gpui_kit::test]
    #[ignore = "manual Markdown editor benchmark"]
    fn markdown_editor_benchmark(cx: &mut TestAppContext) {
        use std::time::Instant;

        let _dir = test_support::init(cx, &[]);
        let (window, editor) = open(cx);
        for repeats in [16, 1024, 4096] {
            let text = "# Notes\n\n- [ ] Follow up with café staff about next week’s menu.\n\n"
                .repeat(repeats);
            // Start each size with an empty preview cache, like a fresh draft.
            cx.update(|c| editor.update(c, |e, _| e.preview = None));
            cx.update_window(window.into(), |_, w, c| {
                editor.read(c).input.clone().update(c, |input, c| {
                    input.set_selected_range(0..input.text().len(), c);
                    input.replace(text.clone(), w, c);
                });
            })
            .expect("seed draft");
            keys(cx, window, &[]);
            // Page Up moves the caret. Position it explicitly for each case so
            // the preview's incremental append path is measured separately.
            for (preview, append) in [(false, false), (true, false), (true, true)] {
                let mut expected = test_support::contents(cx, Scope::Inbox).remove(0);
                let at = if append {
                    expected.len()
                } else {
                    text.len() / 2
                };
                cx.update(|c| {
                    editor.read(c).input.clone().update(c, |input, c| {
                        input.set_selected_range(at..at, c);
                    });
                });
                expected.insert_str(at, "xxxxxxxxxxx");
                if preview {
                    // Let the idle timer run after autosave before timing the toggle.
                    keys(cx, window, &[]);
                    let start = Instant::now();
                    keys(cx, window, &["secondary-shift-m"]);
                    cx.update_window(window.into(), |_, w, c| w.render_frame(c))
                        .expect("preview frame");
                    cx.run_until_parked();
                    eprintln!(
                        "{} bytes append={append} open_preview={:?}",
                        text.len(),
                        start.elapsed()
                    );
                    keys(cx, window, &["secondary-shift-m"]);
                    let start = Instant::now();
                    keys(cx, window, &["secondary-shift-m"]);
                    cx.update_window(window.into(), |_, w, c| w.render_frame(c))
                        .expect("reopened preview frame");
                    cx.run_until_parked();
                    eprintln!(
                        "{} bytes append={append} reopen_preview={:?}",
                        text.len(),
                        start.elapsed()
                    );
                }
                assert_eq!(cx.update(|cx| editor.read(cx).split_preview()), preview);
                let mut typing = Vec::new();
                for _ in 0..11 {
                    let start = Instant::now();
                    cx.update_window(window.into(), |_, w, c| w.input("x", c))
                        .expect("type");
                    cx.run_until_parked();
                    cx.update_window(window.into(), |_, w, c| w.render_frame(c))
                        .expect("frame");
                    typing.push(start.elapsed());
                }
                typing.sort_unstable();
                let start = Instant::now();
                cx.executor().advance_clock(Duration::from_secs(1));
                cx.run_until_parked();
                let settled = start.elapsed();
                assert_eq!(test_support::contents(cx, Scope::Inbox), [expected]);
                // The deterministic executor also drains the background Markdown
                // parser. Time the synchronous save body on another edit separately.
                cx.update_window(window.into(), |_, w, c| w.input("y", c))
                    .expect("edit before explicit save");
                cx.run_until_parked();
                let save = cx.update(|c| {
                    editor.update(c, |editor, c| {
                        let start = Instant::now();
                        editor.save(c);
                        start.elapsed()
                    })
                });
                let (refresh, next_frame) = measure_refresh(cx, window);
                let (page_up, paging, follow) = measure_paging(cx, window);
                eprintln!(
                    "{} bytes preview={preview} append={append} type={:?} settled={settled:?} save={save:?} refresh={refresh:?} next_frame={next_frame:?} pageup={page_up:?} paging={paging:?} follow={follow:?}",
                    text.len(),
                    typing[5]
                );
                if preview {
                    keys(cx, window, &["secondary-shift-m"]);
                }
            }
        }
    }
}
