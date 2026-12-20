//! Keyboard commands and their default bindings.
//!
//! Buttons, menus and key bindings dispatch these actions so each command is
//! implemented once, by the view that owns it.

use gpui_kit::App;
use gpui_kit::KeyBinding;

/// Key context of the drafts window.
pub const DRAFTS_CONTEXT: &str = "DraftsWindow";
/// Key context of the quick capture window.
pub const CAPTURE_CONTEXT: &str = "CaptureWindow";
/// Key context of the draft editor inside the drafts window.
pub const EDITOR_CONTEXT: &str = "DraftEditor";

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

fn bind_markdown_keys(cx: &mut App) {
    let file = Some("MarkdownFile");
    for context in [Some(EDITOR_CONTEXT), file] {
        cx.bind_keys([
            KeyBinding::new("secondary-shift-o", DraftOutline, context),
            KeyBinding::new("secondary-pageup", PreviousHeading, context),
            KeyBinding::new("secondary-pagedown", NextHeading, context),
            KeyBinding::new("secondary-shift-r", FindReplace, context),
        ]);
    }
    cx.bind_keys([
        KeyBinding::new("secondary-p", ToggleSplitPreview, file),
        KeyBinding::new("secondary-shift-m", ToggleSplitPreview, file),
        KeyBinding::new("secondary-s", SaveMarkdown, file),
    ]);
}

pub fn bind_keys(cx: &mut App) {
    bind_markdown_keys(cx);
    let drafts = Some(DRAFTS_CONTEXT);
    let capture = Some(CAPTURE_CONTEXT);
    let editor = Some(EDITOR_CONTEXT);

    // GPUI Component's debug inspector shadows Process Inbox on Mac and
    // Import Folder elsewhere. Remove only its binding, leaving both commands intact.
    #[cfg(debug_assertions)]
    cx.bind_keys([KeyBinding::new(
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
        KeyBinding::new("enter", gpui_kit::NoAction, Some("ReviewResult")),
        KeyBinding::new("secondary-b", MarkdownBold, editor),
        KeyBinding::new("secondary-i", MarkdownItalic, editor),
        KeyBinding::new("secondary-e", MarkdownCode, editor),
        KeyBinding::new("secondary-alt-h", MarkdownHeading, editor),
        KeyBinding::new("secondary-shift-x", ToggleChecklist, editor),
        KeyBinding::new("f7", CheckWriting, editor),
        KeyBinding::new("f8", NextWritingSuggestion, editor),
        KeyBinding::new("shift-f8", PreviousWritingSuggestion, editor),
        KeyBinding::new("secondary-shift-m", ToggleSplitPreview, editor),
        KeyBinding::new("secondary-shift-f", ToggleFocusMode, editor),
        KeyBinding::new("secondary-=", ZoomTextIn, editor),
        KeyBinding::new("secondary-+", ZoomTextIn, editor),
        KeyBinding::new("secondary--", ZoomTextOut, editor),
        KeyBinding::new("secondary-0", ResetTextZoom, editor),
        KeyBinding::new("secondary-o", QuickOpen, drafts),
        KeyBinding::new("secondary-alt-p", TogglePin, drafts),
        KeyBinding::new("secondary-alt-c", CopyLink, drafts),
        KeyBinding::new("secondary-alt-k", LinkedDrafts, drafts),
        KeyBinding::new("secondary-shift-u", BulkEdit, drafts),
        KeyBinding::new("secondary-alt-d", DailyNote, drafts),
        KeyBinding::new("secondary-alt-i", ProcessInbox, drafts),
        KeyBinding::new("secondary-alt-z", UndoMove, drafts),
        KeyBinding::new("secondary-alt-d", CaptureToday, capture),
        KeyBinding::new("secondary-alt-t", CaptureWithTags, capture),
        KeyBinding::new("secondary-alt-y", BrowseSystemTags, drafts),
        KeyBinding::new("secondary-alt-t", FromTemplate, drafts),
        KeyBinding::new("f1", KeyboardShortcuts, None),
        KeyBinding::new("secondary-q", Quit, None),
        KeyBinding::new("secondary-w", CloseWindow, None),
        KeyBinding::new("secondary-shift-n", QuickCapture, None),
        KeyBinding::new("secondary-n", NewDraft, drafts),
        KeyBinding::new("secondary-s", SaveDraft, drafts),
        KeyBinding::new("secondary-shift-p", RunAction, drafts),
        KeyBinding::new("secondary-alt-shift-p", TextActions, drafts),
        KeyBinding::new("secondary-j", AssistText, drafts),
        KeyBinding::new("secondary-j", AssistText, capture),
        KeyBinding::new("secondary-alt-l", ActionLog, drafts),
        KeyBinding::new("secondary-alt-n", NewWorkspace, drafts),
        KeyBinding::new("secondary-shift-i", ImportFolder, drafts),
        KeyBinding::new("secondary-shift-d", SendTo, drafts),
        KeyBinding::new("secondary-shift-d", SendTo, capture),
        KeyBinding::new("secondary-shift-d", SendTo, Some("ReviewResult")),
        KeyBinding::new("secondary-shift-e", ExportView, drafts),
        KeyBinding::new("secondary-shift-t", EditTags, drafts),
        KeyBinding::new("secondary-alt-shift-t", EditSystemTags, drafts),
        KeyBinding::new("secondary-shift-t", EditTags, capture),
        KeyBinding::new("secondary-p", ToggleSplitPreview, drafts),
        KeyBinding::new("secondary-shift-h", History, drafts),
        KeyBinding::new("secondary-,", Settings, drafts),
        KeyBinding::new("secondary-f", FocusSearch, drafts),
        KeyBinding::new("secondary-shift-b", ToggleLibrary, drafts),
        KeyBinding::new("secondary-shift-l", ToggleFlag, drafts),
        KeyBinding::new("secondary-shift-a", ToggleArchive, drafts),
        KeyBinding::new("secondary-shift-backspace", ToggleTrash, drafts),
        KeyBinding::new("secondary-shift-delete", DeleteDraft, drafts),
        KeyBinding::new("secondary-1", ShowInbox, drafts),
        KeyBinding::new("secondary-2", ShowFlagged, drafts),
        KeyBinding::new("secondary-3", ShowArchive, drafts),
        KeyBinding::new("secondary-4", ShowAll, drafts),
        KeyBinding::new("secondary-5", ShowTrash, drafts),
        KeyBinding::new("secondary-6", ShowCollections, drafts),
        KeyBinding::new("secondary-7", ShowReview, drafts),
        KeyBinding::new("escape", FocusList, editor),
        KeyBinding::new("escape", CloseWindow, Some("Scratchpad")),
        KeyBinding::new("secondary-s", SaveDraft, Some("Scratchpad")),
        KeyBinding::new("secondary-enter", SaveCapture, Some("Scratchpad")),
        KeyBinding::new("secondary-shift-l", ToggleFlag, capture),
        KeyBinding::new("escape", DismissCapture, capture),
        KeyBinding::new("secondary-shift-a", AppendCapture, capture),
        KeyBinding::new("secondary-shift-p", PrependCapture, capture),
        // The text field binds `secondary-enter` itself (to insert a line and
        // report it). Binding in the same context but later takes precedence;
        // where no view handles `SaveCapture`, dispatch falls through to the
        // field's own binding.
        KeyBinding::new("secondary-enter", SaveCapture, Some("Input")),
        KeyBinding::new("secondary-enter", SaveCapture, capture),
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
                let key = Keystroke::parse(key).expect("shortcut");
                let (bindings, _) = cx
                    .key_bindings()
                    .borrow()
                    .bindings_for_input(&[key], &contexts);
                assert_eq!(bindings.first().expect("binding").action().name(), action);
            }
        });
    }
}
