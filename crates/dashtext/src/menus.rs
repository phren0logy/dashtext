//! The application menus: native on macOS, drawn in the title bar elsewhere.

use dashtext_core::Folder;
use gpui_kit::App;
use gpui_kit::Entity;
use gpui_kit::Menu;
use gpui_kit::MenuItem;
use gpui_kit::component::GlobalState;
use gpui_kit::component::input;
use gpui_kit::component::menu::AppMenuBar;

use crate::commands;
use crate::i18n::tr;

#[cfg(any(target_os = "macos", test))]
pub(crate) mod panel;

/// What the menus need to know to label and enable draft commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuState {
    /// The folder and flag of the open draft, if it is saved.
    pub draft: Option<(Folder, bool)>,
    pub trash_is_empty: bool,
}

/// Installs the menus for `state` and refreshes `menu_bar` to show them.
pub fn install(state: MenuState, menu_bar: &Entity<AppMenuBar>, cx: &mut App) {
    // Bindings must exist before `set_menus` so each item shows its shortcut.
    #[cfg(target_os = "macos")]
    panel::install_library(state, cx);
    #[cfg(not(target_os = "macos"))]
    cx.set_menus(build(state));
    GlobalState::global_mut(cx).set_app_menus(build(state).into_iter().map(Menu::owned).collect());
    menu_bar.update(cx, AppMenuBar::reload);
}

/// Native menus must also work when Dashtext starts with only a capture panel.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn install_mac(cx: &mut App) {
    panel::init(cx);
    cx.set_menus(native_menus(MenuState {
        draft: None,
        trash_is_empty: true,
    }));
    cx.set_dock_menu(vec![
        MenuItem::action(tr("Quick Capture…"), commands::QuickCapture),
        clipboard_item(),
        MenuItem::separator(),
        MenuItem::action(tr("Search"), commands::FocusSearch),
    ]);
}

// AppKit validates menu items each time the menu opens. GPUI checks only
// whether a handler exists, so the initial disabled flag alone is lost.
// Keep the labels but withhold disabled actions from the native menu only.
#[cfg(any(target_os = "macos", test))]
fn native_menus(state: MenuState) -> Vec<Menu> {
    let mut menus = build(state);
    for item in menus.iter_mut().flat_map(|menu| &mut menu.items) {
        if let MenuItem::Action {
            action,
            disabled: true,
            ..
        } = item
        {
            *action = Box::new(gpui_kit::NoAction);
        }
    }
    menus
}

fn clipboard_item() -> MenuItem {
    MenuItem::action(tr("Capture from Clipboard…"), commands::CaptureClipboard)
}

pub(crate) fn build(state: MenuState) -> Vec<Menu> {
    let folder = state.draft.map(|(folder, _)| folder);
    let flagged = state.draft.is_some_and(|(_, flagged)| flagged);
    let no_draft = state.draft.is_none();
    let in_trash = folder == Some(Folder::Trash);

    vec![
        #[cfg(target_os = "macos")]
        application_menu(),
        file_menu(),
        edit_menu(),
        format_menu(!no_draft && !in_trash),
        Menu::new(tr("Library")).items([
            MenuItem::action(tr("Quick Open…"), commands::QuickOpen),
            MenuItem::action(tr("Pin or Unpin"), commands::TogglePin),
            MenuItem::action(tr("Copy Draft Link"), commands::CopyLink),
            MenuItem::action(tr("Links and Backlinks…"), commands::LinkedDrafts),
            MenuItem::action(tr("Select Drafts…"), commands::BulkEdit),
            MenuItem::action(tr("Process Inbox"), commands::ProcessInbox),
            MenuItem::action(tr("Undo Last Move"), commands::UndoMove),
            MenuItem::action(tr("Today’s Note"), commands::DailyNote),
            MenuItem::action(tr("New from Template…"), commands::FromTemplate),
        ]),
        Menu::new(tr("Draft")).items([
            MenuItem::action(tr("Section Actions…"), commands::SectionHandoff).disabled(in_trash),
            MenuItem::action(tr("Send To…"), commands::SendTo).disabled(no_draft),
            MenuItem::action(tr("Tags…"), commands::EditTags).disabled(no_draft || in_trash),
            MenuItem::action(tr("Edit in Heddly…"), commands::EditSystemTags)
                .disabled(no_draft || in_trash),
            MenuItem::action(tr("Browse Heddly"), commands::BrowseSystemTags),
            MenuItem::action(tr("Markdown Preview"), commands::ToggleSplitPreview),
            MenuItem::action(tr("Version History…"), commands::History)
                .disabled(no_draft || in_trash),
            MenuItem::action(tr("Run Action…"), commands::RunAction).disabled(in_trash),
            MenuItem::action(tr("Edit with AI…"), commands::AssistText)
                .disabled(no_draft || in_trash),
            MenuItem::action(tr("Text Actions…"), commands::TextActions),
            MenuItem::action(tr("Action Log…"), commands::ActionLog).disabled(no_draft || in_trash),
            #[cfg(unix)]
            MenuItem::action(tr("Manage Actions…"), commands::ManageActions),
            MenuItem::action(
                if flagged { tr("Unflag") } else { tr("Flag") },
                commands::ToggleFlag,
            )
            .disabled(no_draft || in_trash),
            MenuItem::action(
                if folder == Some(Folder::Inbox) {
                    tr("Archive")
                } else {
                    tr("Move to Inbox")
                },
                commands::ToggleArchive,
            )
            .disabled(no_draft || in_trash),
            MenuItem::action(
                if in_trash {
                    tr("Restore")
                } else {
                    tr("Move to Trash")
                },
                commands::ToggleTrash,
            )
            .disabled(no_draft),
            MenuItem::separator(),
            MenuItem::action(tr("Delete…"), commands::DeleteDraft).disabled(!in_trash),
            MenuItem::action(tr("Empty Trash…"), commands::EmptyTrash)
                .disabled(state.trash_is_empty),
        ]),
        Menu::new(tr("Workspace")).items([
            MenuItem::action(tr("New Workspace…"), commands::NewWorkspace),
            MenuItem::action(tr("Edit Workspace…"), commands::EditWorkspace),
            MenuItem::action(tr("Delete Workspace…"), commands::DeleteWorkspace),
        ]),
        Menu::new(tr("View")).items([
            MenuItem::action(tr("Inbox"), commands::ShowInbox),
            MenuItem::action(tr("Collections"), commands::ShowCollections),
            MenuItem::action(tr("Review"), commands::ShowReview),
            MenuItem::action(tr("Flagged"), commands::ShowFlagged),
            MenuItem::action(tr("Archive folder"), commands::ShowArchive),
            MenuItem::action(tr("All"), commands::ShowAll),
            MenuItem::action(tr("Trash"), commands::ShowTrash),
            MenuItem::separator(),
            MenuItem::action(tr("Toggle Library"), commands::ToggleLibrary),
            MenuItem::action(tr("Search"), commands::FocusSearch),
        ]),
    ]
}

#[cfg(target_os = "macos")]
fn application_menu() -> Menu {
    Menu::new("Dashtext").items([
        MenuItem::action(tr("Settings…"), commands::Settings),
        MenuItem::separator(),
        MenuItem::action(tr("Quit"), commands::Quit),
    ])
}

fn format_menu(writable: bool) -> Menu {
    Menu::new(tr("Format")).items([
        MenuItem::action(tr("Bold"), commands::MarkdownBold),
        MenuItem::action(tr("Italic"), commands::MarkdownItalic),
        MenuItem::action(tr("Inline Code"), commands::MarkdownCode),
        MenuItem::action(tr("Heading"), commands::MarkdownHeading),
        MenuItem::action(tr("Toggle Checklist"), commands::ToggleChecklist),
        MenuItem::action(tr("Find and Replace"), commands::FindReplace),
        MenuItem::action(tr("Check Writing…"), commands::CheckWriting).disabled(!writable),
        MenuItem::action(
            tr("Next writing suggestion"),
            commands::NextWritingSuggestion,
        )
        .disabled(!writable),
        MenuItem::action(
            tr("Previous writing suggestion"),
            commands::PreviousWritingSuggestion,
        )
        .disabled(!writable),
        MenuItem::action(tr("Draft Outline…"), commands::DraftOutline),
        MenuItem::action(tr("Previous Heading"), commands::PreviousHeading),
        MenuItem::action(tr("Next Heading"), commands::NextHeading),
        MenuItem::action(tr("Select Section"), commands::SelectSection),
        MenuItem::action(tr("Focus Mode"), commands::ToggleFocusMode),
        MenuItem::action(tr("Typewriter Mode"), commands::ToggleTypewriter),
        MenuItem::action(tr("Paragraph Focus"), commands::ToggleParagraphFocus),
        MenuItem::action(tr("Increase Text Size"), commands::ZoomTextIn),
        MenuItem::action(tr("Decrease Text Size"), commands::ZoomTextOut),
        MenuItem::action(tr("Reset Text Size"), commands::ResetTextZoom),
    ])
}

fn edit_menu() -> Menu {
    Menu::new(tr("Edit")).items([
        MenuItem::action(tr("Undo"), input::Undo),
        MenuItem::action(tr("Redo"), input::Redo),
        MenuItem::separator(),
        MenuItem::action(tr("Cut"), input::Cut),
        MenuItem::action(tr("Copy"), input::Copy),
        MenuItem::action(
            tr("Copy Selection or Draft"),
            commands::CopySelectionOrDraft,
        ),
        MenuItem::action(tr("Paste"), input::Paste),
        MenuItem::separator(),
        MenuItem::action(tr("Select All"), input::SelectAll),
    ])
}

fn file_menu() -> Menu {
    Menu::new(tr("File")).items([
        MenuItem::action(tr("New Draft"), commands::NewDraft),
        MenuItem::action(tr("Save Draft"), commands::SaveDraft),
        MenuItem::action(tr("Open Markdown…"), commands::OpenMarkdown),
        MenuItem::action(tr("Recent Markdown…"), commands::RecentMarkdown),
        MenuItem::action(tr("Save Markdown"), commands::SaveMarkdown),
        MenuItem::action(tr("Quick Capture…"), commands::QuickCapture),
        clipboard_item(),
        MenuItem::separator(),
        MenuItem::action(tr("Back Up Library…"), commands::BackupLibrary),
        MenuItem::action(tr("Recover from Backup…"), commands::RecoverLibrary),
        MenuItem::action(tr("Import Markdown Folder…"), commands::ImportFolder),
        MenuItem::action(tr("Export Visible Drafts…"), commands::ExportView),
        MenuItem::action(
            tr("Export Visible Drafts with Frontmatter…"),
            commands::ExportWithFrontmatter,
        ),
        MenuItem::action(tr("Keyboard shortcuts"), commands::KeyboardShortcuts),
        #[cfg(not(target_os = "macos"))]
        MenuItem::action(tr("Settings…"), commands::Settings),
        MenuItem::action(tr("Capture API…"), commands::CaptureClients),
        MenuItem::action(tr("Close Window"), commands::CloseWindow),
        #[cfg(not(target_os = "macos"))]
        MenuItem::action(tr("Quit"), commands::Quit),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_validation_cannot_reenable_disabled_commands() {
        for (folder, trash_is_empty) in [
            (None, true),
            (Some(Folder::Inbox), false),
            (Some(Folder::Trash), false),
        ] {
            let state = MenuState {
                draft: folder.map(|f| (f, false)),
                trash_is_empty,
            };
            let menus = native_menus(state);
            let action_for = |label: &str| {
                menus
                    .iter()
                    .flat_map(|menu| &menu.items)
                    .find_map(|item| {
                        let MenuItem::Action { name, action, .. } = item else {
                            return None;
                        };
                        (name.as_ref() == label).then(|| action.as_any())
                    })
                    .expect("draft menu item")
            };
            let delete = action_for(tr("Delete…"));
            let empty = action_for(tr("Empty Trash…"));
            assert_eq!(
                delete.is::<commands::DeleteDraft>(),
                folder == Some(Folder::Trash)
            );
            assert_eq!(empty.is::<commands::EmptyTrash>(), !trash_is_empty);
            assert_eq!(
                delete.is::<gpui_kit::NoAction>(),
                folder != Some(Folder::Trash)
            );
            assert_eq!(empty.is::<gpui_kit::NoAction>(), trash_is_empty);
        }
    }
}
