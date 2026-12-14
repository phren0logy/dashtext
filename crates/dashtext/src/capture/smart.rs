//! Local suggestions only. Never read the clipboard, change text or apply a
//! tag until the user explicitly chooses the corresponding action.
use gpui_kit::EntityInputHandler as _;

use super::*;
use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Suggestion {
    Paste,
    Tag(&'static str),
    Checklist,
}

fn suggestion(text: &str, tags: &str) -> Option<Suggestion> {
    let text = text.trim();
    if text.is_empty() {
        return Some(Suggestion::Paste);
    }
    let tag = if text.len() <= 8192
        && !text.contains(char::is_whitespace)
        && url::Url::parse(text)
            .is_ok_and(|url| matches!(url.scheme(), "https" | "http") && url.has_host())
    {
        "link"
    } else {
        let mut bullets = 0;
        for line in text.lines().take(64) {
            let line = line.trim();
            let Some(item) = bullet(line) else { continue };
            if ["[ ] ", "[x] ", "[X] "]
                .iter()
                .any(|prefix| item.starts_with(prefix))
            {
                return (!dashtext_core::parse_tags(tags)
                    .iter()
                    .any(|tag| tag == "checklist"))
                .then_some(Suggestion::Tag("checklist"));
            }
            bullets += 1;
        }
        return (bullets >= 2).then_some(Suggestion::Checklist);
    };
    (!dashtext_core::parse_tags(tags).iter().any(|t| t == tag)).then_some(Suggestion::Tag(tag))
}

fn bullet(line: &str) -> Option<&str> {
    line.strip_prefix(['-', '*', '+'])?.strip_prefix(' ')
}

fn checklist(text: &str) -> String {
    let mut converted = String::new();
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(item) = bullet(trimmed)
            && !item.starts_with('[')
        {
            converted.push_str(&line[..line.len() - item.len()]);
            converted.push_str("[ ] ");
            converted.push_str(item);
        } else {
            converted.push_str(line);
        }
    }
    converted
}

impl CaptureWindow {
    fn suggestion(&self, cx: &gpui_kit::App) -> Option<Suggestion> {
        suggestion(&self.input.read(cx).value(), &self.tags.read(cx).value())
    }

    pub(super) fn suggestion_button(
        &self,
        text: &str,
        narrow: bool,
        cx: &gpui_kit::App,
    ) -> Option<Button> {
        let tags: Cow<'_, str> = self.tags.read(cx).text().into();
        let suggested = suggestion(text, &tags)?;
        let (label, tip) = match suggested {
            Suggestion::Paste => (tr("Paste"), tr("Paste text from the clipboard")),
            Suggestion::Tag("link") => ("+ #link", tr("Tag this URL as a link")),
            Suggestion::Tag(_) => ("+ #checklist", tr("Tag this checklist")),
            Suggestion::Checklist => (tr("Make checklist"), tr("Add checkboxes to list items")),
        };
        Some(
            Button::new("capture-suggestion")
                .ghost()
                .small()
                .accessibility_label(tip)
                .map(|button| {
                    if narrow && matches!(suggested, Suggestion::Tag(_)) {
                        button.icon(IconName::Tags)
                    } else {
                        button.label(label)
                    }
                })
                .tooltip(tip)
                .on_click(|_, w, c| {
                    w.dispatch_action(commands::CaptureSuggestion.boxed_clone(), c);
                }),
        )
    }

    pub(super) fn apply_suggestion(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.suggestion(cx) {
            Some(Suggestion::Paste) => self.append_clipboard(window, cx),
            Some(Suggestion::Tag(tag)) => {
                self.tags.update(cx, |state, cx| {
                    let value = state.value();
                    let end = value.len();
                    let separator = if value.trim().is_empty() || value.trim_end().ends_with(',') {
                        ""
                    } else {
                        ", "
                    };
                    state.set_selected_range(end..end, cx);
                    state.replace_text_in_range(None, &format!("{separator}{tag}"), window, cx);
                });
                self.focus_input(window, cx);
            }
            Some(Suggestion::Checklist) => {
                self.input.update(cx, |input, cx| {
                    let value = input.value();
                    input.set_selected_range(0..value.len(), cx);
                    input.replace_text_in_range(None, &checklist(&value), window, cx);
                    input.focus(window, cx);
                });
            }
            None => {}
        }
    }

    pub(crate) fn append_clipboard(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .filter(|text| !text.trim().is_empty())
        {
            self.append_text(&text, true, window, cx);
        } else {
            window.push_notification(Notification::info(tr("No text on the clipboard.")), cx);
        }
    }

    pub(crate) fn append(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.append_text(text, false, window, cx);
    }

    pub(super) fn append_text(
        &self,
        text: &str,
        select: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.update(cx, |input, cx| {
            let value = input.value();
            let end = value.len();
            input.set_selected_range(end..end, cx);
            let separator = if value.trim().is_empty() { "" } else { "\n\n" };
            input.replace_text_in_range(None, &format!("{separator}{text}"), window, cx);
            // An external append must not divert dialog keystrokes into the capture.
            if !window.has_active_dialog(cx) {
                input.focus(window, cx);
            }
            // Scope the next edit to the clipboard, excluding any pending capture.
            if select {
                let start = end + separator.len();
                input.set_selected_range(start..start + text.len(), cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn paste_suggestion_selects_clipboard_text_verbatim(cx: &mut gpui_kit::TestAppContext) {
        let _library = crate::test_support::init(cx, &[]);
        let (window, view) =
            crate::test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        let text = "  café 🇫🇷\n\t二  \n";
        cx.update_window(window.into(), |_, w, c| {
            c.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.into()));
            w.dispatch_action(Box::new(commands::CaptureSuggestion), c);
        })
        .expect("paste suggestion");
        cx.run_until_parked();
        cx.update(|c| {
            let input = view.read(c).input.read(c);
            assert_eq!(input.value().as_ref(), text);
            assert_eq!(input.selected_range(), 0..text.len());
        });
    }

    #[test]
    fn detects_links_and_lists_without_changing_existing_tags() {
        assert_eq!(suggestion("", ""), Some(Suggestion::Paste));
        assert_eq!(
            suggestion(" https://example.com/a?x=1 ", "work"),
            Some(Suggestion::Tag("link"))
        );
        assert_eq!(suggestion("https://example.com", "work,#link"), None);
        assert_eq!(suggestion("see https://example.com", ""), None);
        assert_eq!(suggestion("file:///tmp/foo", ""), None);
        assert_eq!(
            suggestion("* first\n- second", ""),
            Some(Suggestion::Checklist)
        );
        assert_eq!(
            suggestion("## List\n* [x] first", ""),
            Some(Suggestion::Tag("checklist"))
        );
        assert_eq!(
            checklist("  - café  \n+ one\n* [x] done\n"),
            "  - [ ] café  \n+ [ ] one\n* [x] done\n"
        );
    }
}
