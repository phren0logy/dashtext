//! Keyboard commands and their default bindings.
//!
//! Buttons, menus and key bindings dispatch these actions so each command is
//! implemented once, by the view that owns it.

use gpui_kit::Action;
use gpui_kit::App;
use gpui_kit::KeyBinding;
use gpui_kit::KeyBindingContextPredicate;
use gpui_kit::base::actions::ExtendSelectionDown;
use gpui_kit::base::actions::ExtendSelectionUp;

/// Key context of the drafts window.
pub const DRAFTS_CONTEXT: &str = "DraftsWindow";
/// Key context of the quick capture window.
pub const CAPTURE_CONTEXT: &str = "CaptureWindow";
/// Key context of the draft editor inside the drafts window.
pub const EDITOR_CONTEXT: &str = "DraftEditor";
/// Key context of the draft list, including its search field.
pub const LIST_CONTEXT: &str = "DraftList";

gpui_kit::actions!(
    dashtext,
    [
        /// Quit the application.
        Quit,
        KeyboardShortcuts,
        RunAction,
        TextActions,
        AssistText,
        SectionHandoff,
        ActionLog,
        BackupLibrary,
        RecoverLibrary,
        ImportFolder,
        ExportView,
        ExportWithFrontmatter,
        EditTags,
        EditSystemTags,
        History,
        NewWorkspace,
        EditWorkspace,
        DeleteWorkspace,
        Settings,
        CaptureClients,
        /// Close the focused window.
        CloseWindow,
        /// Open the quick capture window.
        QuickCapture,
        CaptureClipboard,
        SendTo,
        CopySelectionOrDraft,
        /// Start a new draft in the drafts window.
        NewDraft,
        SaveDraft,
        OpenMarkdown,
        RecentMarkdown,
        SaveMarkdown,
        MarkdownBold,
        MarkdownItalic,
        MarkdownCode,
        MarkdownHeading,
        DraftOutline,
        PreviousHeading,
        NextHeading,
        SelectSection,
        CheckWriting,
        NextWritingSuggestion,
        PreviousWritingSuggestion,
        ToggleChecklist,
        FindReplace,
        ToggleSplitPreview,
        ToggleFocusMode,
        ToggleTypewriter,
        ToggleParagraphFocus,
        ZoomTextIn,
        ZoomTextOut,
        ResetTextZoom,
        QuickOpen,
        TogglePin,
        CopyLink,
        LinkedDrafts,
        BulkEdit,
        /// Select every draft shown in the list.
        SelectAllDrafts,
        DailyNote,
        FromTemplate,
        /// Move focus to the search field of the draft list.
        FocusSearch,
        /// Move focus to the draft list.
        FocusList,
        ToggleLibrary,
        /// Flag or unflag the current draft.
        ToggleFlag,
        /// Archive the current draft, or return an archived draft to the inbox.
        ToggleArchive,
        /// Move the current draft to the trash, or restore it from the trash.
        ToggleTrash,
        /// Permanently delete the current draft (trash only).
        DeleteDraft,
        /// Permanently delete every draft in the trash.
        EmptyTrash,
        /// Show the inbox.
        ShowInbox,
        ShowCollections,
        ShowReview,
        /// Show flagged drafts.
        ShowFlagged,
        /// Show the archive.
        ShowArchive,
        /// Show every draft outside the trash.
        ShowAll,
        /// Show the trash.
        ShowTrash,
        /// Save the quick capture text to the inbox.
        SaveCapture,
        CaptureToday,
        CaptureWithTags,
        BrowseSystemTags,
        CaptureSuggestion,
        ProcessInbox,
        UndoMove,
        AppendCapture,
        PrependCapture,
        /// Hide the quick capture window, keeping its text.
        DismissCapture,
    ]
);

#[cfg(unix)]
gpui_kit::actions!(dashtext, [ManageActions]);

/// Bind a key, reading `secondary` as Command on Mac and Ctrl elsewhere.
fn key(cx: &App, keys: &'static str, action: impl Action, context: Option<&str>) -> KeyBinding {
    let context = context.map(|name| {
        #[expect(clippy::expect_used, reason = "a constant checked at every launch")]
        let context = KeyBindingContextPredicate::parse(name).expect("valid key context");
        std::rc::Rc::new(context)
    });
    #[expect(clippy::expect_used, reason = "a constant checked at every launch")]
    KeyBinding::load(keys, Box::new(action), context, false, None, cx).expect("valid shortcut")
}

fn bind_markdown_keys(cx: &mut App) {
    let file = Some("MarkdownFile");
    for context in [Some(EDITOR_CONTEXT), file] {
        cx.bind_keys([
            key(cx, "secondary-shift-o", DraftOutline, context),
            key(cx, "secondary-pageup", PreviousHeading, context),
            key(cx, "secondary-pagedown", NextHeading, context),
            key(cx, "secondary-shift-r", FindReplace, context),
        ]);
    }
    cx.bind_keys([
        key(cx, "secondary-p", ToggleSplitPreview, file),
        key(cx, "secondary-shift-m", ToggleSplitPreview, file),
        key(cx, "secondary-s", SaveMarkdown, file),
    ]);
}

/// Focusing the list focuses its search field, which would otherwise take
/// these keys.
fn bind_list_keys(cx: &mut App) {
    let search = Some("DraftList > Input");
    cx.bind_keys([
        key(cx, "secondary-a", SelectAllDrafts, search),
        key(cx, "secondary-a", SelectAllDrafts, Some(LIST_CONTEXT)),
        key(cx, "shift-up", ExtendSelectionUp, search),
        key(cx, "shift-down", ExtendSelectionDown, search),
    ]);
}

pub fn bind_keys(cx: &mut App) {
    bind_markdown_keys(cx);
    bind_list_keys(cx);
    let drafts = Some(DRAFTS_CONTEXT);
    let capture = Some(CAPTURE_CONTEXT);
    let editor = Some(EDITOR_CONTEXT);

    // GPUI Component's debug inspector shadows Process Inbox on Mac and
    // Import Folder elsewhere. Remove only its binding, leaving both commands intact.
    #[cfg(debug_assertions)]
    cx.bind_keys([key(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-alt-i"
        } else {
            "ctrl-shift-i"
        },
        gpui_kit::Unbind("inspector::ToggleInspector".into()),
        None,
    )]);

    cx.bind_keys([
        // Dialog Confirm runs before raw key events. Let the result picker
        // discard repeated Enter events before dispatching Confirm itself.
        key(cx, "enter", gpui_kit::NoAction, Some("ReviewResult")),
        key(cx, "secondary-b", MarkdownBold, editor),
        key(cx, "secondary-i", MarkdownItalic, editor),
        key(cx, "secondary-e", MarkdownCode, editor),
        key(cx, "secondary-alt-h", MarkdownHeading, editor),
        key(cx, "secondary-shift-x", ToggleChecklist, editor),
        key(cx, "f7", CheckWriting, editor),
        key(cx, "f8", NextWritingSuggestion, editor),
        key(cx, "shift-f8", PreviousWritingSuggestion, editor),
        key(cx, "secondary-shift-m", ToggleSplitPreview, editor),
        key(cx, "secondary-shift-f", ToggleFocusMode, editor),
        key(cx, "secondary-=", ZoomTextIn, editor),
        key(cx, "secondary-+", ZoomTextIn, editor),
        key(cx, "secondary--", ZoomTextOut, editor),
        key(cx, "secondary-0", ResetTextZoom, editor),
        key(cx, "secondary-o", QuickOpen, drafts),
        key(cx, "secondary-alt-p", TogglePin, drafts),
        key(cx, "secondary-alt-c", CopyLink, drafts),
        key(cx, "secondary-alt-k", LinkedDrafts, drafts),
        key(cx, "secondary-shift-u", BulkEdit, drafts),
        key(cx, "secondary-alt-d", DailyNote, drafts),
        key(cx, "secondary-alt-i", ProcessInbox, drafts),
        key(cx, "secondary-alt-z", UndoMove, drafts),
        key(cx, "secondary-alt-d", CaptureToday, capture),
        key(cx, "secondary-alt-t", CaptureWithTags, capture),
        key(cx, "secondary-alt-y", BrowseSystemTags, drafts),
        key(cx, "secondary-alt-t", FromTemplate, drafts),
        key(cx, "f1", KeyboardShortcuts, None),
        key(cx, "secondary-q", Quit, None),
        key(cx, "secondary-w", CloseWindow, None),
        key(cx, "secondary-shift-n", QuickCapture, None),
        key(cx, "secondary-n", NewDraft, drafts),
        key(cx, "secondary-s", SaveDraft, drafts),
        key(cx, "secondary-shift-p", RunAction, drafts),
        key(cx, "secondary-alt-shift-p", TextActions, drafts),
        key(cx, "secondary-j", AssistText, drafts),
        key(cx, "secondary-j", AssistText, capture),
        key(cx, "secondary-alt-l", ActionLog, drafts),
        key(cx, "secondary-alt-n", NewWorkspace, drafts),
        key(cx, "secondary-shift-i", ImportFolder, drafts),
        key(cx, "secondary-shift-d", SendTo, drafts),
        key(cx, "secondary-shift-d", SendTo, capture),
        key(cx, "secondary-shift-d", SendTo, Some("ReviewResult")),
        key(cx, "secondary-shift-e", ExportView, drafts),
        key(cx, "secondary-shift-t", EditTags, drafts),
        key(cx, "secondary-alt-shift-t", EditSystemTags, drafts),
        key(cx, "secondary-shift-t", EditTags, capture),
        key(cx, "secondary-p", ToggleSplitPreview, drafts),
        key(cx, "secondary-shift-h", History, drafts),
        key(cx, "secondary-,", Settings, drafts),
        key(cx, "secondary-f", FocusSearch, drafts),
        key(cx, "secondary-shift-b", ToggleLibrary, drafts),
        key(cx, "secondary-shift-l", ToggleFlag, drafts),
        key(cx, "secondary-shift-a", ToggleArchive, drafts),
        key(cx, "secondary-shift-backspace", ToggleTrash, drafts),
        key(cx, "secondary-shift-delete", DeleteDraft, drafts),
        key(cx, "secondary-1", ShowInbox, drafts),
        key(cx, "secondary-2", ShowFlagged, drafts),
        key(cx, "secondary-3", ShowArchive, drafts),
        key(cx, "secondary-4", ShowAll, drafts),
        key(cx, "secondary-5", ShowTrash, drafts),
        key(cx, "secondary-6", ShowCollections, drafts),
        key(cx, "secondary-7", ShowReview, drafts),
        key(cx, "escape", FocusList, editor),
        key(cx, "escape", CloseWindow, Some("Scratchpad")),
        key(cx, "secondary-s", SaveDraft, Some("Scratchpad")),
        key(cx, "secondary-enter", SaveCapture, Some("Scratchpad")),
        key(cx, "secondary-shift-l", ToggleFlag, capture),
        key(cx, "escape", DismissCapture, capture),
        key(cx, "secondary-shift-a", AppendCapture, capture),
        key(cx, "secondary-shift-p", PrependCapture, capture),
        // The text field binds `secondary-enter` itself (to insert a line and
        // report it). Binding in the same context but later takes precedence;
        // where no view handles `SaveCapture`, dispatch falls through to the
        // field's own binding.
        key(cx, "secondary-enter", SaveCapture, Some("Input")),
        key(cx, "secondary-enter", SaveCapture, capture),
    ]);
}

#[cfg(test)]
mod tests {
    use gpui_kit::Action;
    use gpui_kit::KeyContext;
    use gpui_kit::Keystroke;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn inbox_and_import_win_over_developer_shortcuts(cx: &mut TestAppContext) {
        let _dir = crate::test_support::init(cx, &[]);
        cx.update(|cx| {
            let contexts = [super::DRAFTS_CONTEXT, super::EDITOR_CONTEXT, "Input"]
                .map(|context| KeyContext::parse(context).expect("key context"));
            for (key, action) in [
                ("secondary-alt-i", super::ProcessInbox.name()),
                ("secondary-shift-i", super::ImportFolder.name()),
            ] {
                let key = Keystroke::parse_with_os(key, cx.platform_info().os).expect("shortcut");
                let (bindings, _) = cx
                    .key_bindings()
                    .borrow()
                    .bindings_for_input(&[key], &contexts);
                assert_eq!(bindings.first().expect("binding").action().name(), action);
            }
        });
    }
}
