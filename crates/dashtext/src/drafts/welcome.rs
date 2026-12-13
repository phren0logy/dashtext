//! A non-modal welcome leaves the editor focused and the library untouched.
use gpui_kit::component::Icon;

use super::*;
use crate::i18n::tr;

const EXAMPLES: &[&str] = &[
    "# Saturday market\n\n- [ ] Bread from the bakery\n- [ ] Flowers for the table\n- [ ] Pick up coffee beans",
    "# The early train\n\nTake the **7:30 train** for a quiet walk along the coast.\n\n## On the way back\n\nBring a notebook and leave time for *one more stop*.",
];

impl DraftsWindow {
    /// Opening a drafts window creates its default workspace, even if the
    /// user dismisses this panel and closes without typing.
    pub(super) fn first_visit(library: &Library) -> bool {
        let counts = library.counts();
        counts.get(Scope::All) == 0
            && counts.get(Scope::Trash) == 0
            && library.workspaces().is_ok_and(|items| items.is_empty())
    }

    fn add_examples(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_pending(cx) {
            return;
        }
        match self
            .library
            .update(cx, |library, cx| library.add_examples(EXAMPLES, cx))
        {
            Ok(()) => {
                self.welcome = false;
                self.show_scope(Scope::Inbox, window, cx);
                self.open_first(window, cx);
                self.focus_editor(window, cx);
            }
            Err(error) => report(window, cx, tr("Couldn’t add examples."), &error),
        }
    }

    pub(super) fn welcome_panel(cx: &mut Context<Self>) -> impl IntoElement {
        let start = Button::new("start-writing")
            .small()
            .primary()
            .label(tr("Start writing"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.welcome = false;
                this.focus_editor(window, cx);
            }));
        let examples = Button::new("add-examples")
            .small()
            .ghost()
            .label(tr("Add two examples"))
            .on_click(cx.listener(|this, _, window, cx| this.add_examples(window, cx)));
        let theme = cx.theme();
        let heading = h_flex()
            .gap_2()
            .child(Icon::new(IconName::Zap).small().text_color(theme.primary))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("Welcome to Dashtext")),
            );
        let hint = div().text_sm().text_color(theme.muted_foreground).child(tr(
            "Start typing below. Your first line becomes the title and every draft saves locally.",
        ));
        v_flex()
            .flex_none()
            .bg(theme.sidebar)
            .border_b_1()
            .border_color(theme.border)
            .p_4()
            .gap_2()
            .child(heading)
            .child(hint)
            .child(h_flex().gap_2().flex_wrap().child(start).child(examples))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn examples_only_on_request_and_only_once(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (handle, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update(|c| assert!(drafts.read(c).welcome));
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
        cx.update_window(handle.into(), |_, w, c| {
            drafts.update(c, |this, c| this.add_examples(w, c));
        })
        .expect("open window");
        cx.run_until_parked();
        assert_eq!(test_support::contents(cx, Scope::Inbox).len(), 2);
        cx.update(|c| assert!(!drafts.read(c).welcome));
    }

    #[gpui_kit::test]
    fn no_welcome_over_existing_library(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Keep me"]);
        let (_, drafts) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update(|c| assert!(!drafts.read(c).welcome));
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Keep me"]);
    }
}
