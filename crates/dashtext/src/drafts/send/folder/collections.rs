//! Device-local browsing choices. The first entry is the active collection.
//! Neither labels nor switching have any effect on sharing or the outbox.
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::menu::PopupMenuItem;
use serde::Deserialize;
use serde::Serialize;

use super::*;

const LIST: &str = "collection.folders.v1";

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
enum Label {
    #[default]
    None,
    Personal,
    Project,
    Shared,
}

impl Label {
    fn title(self) -> &'static str {
        match self {
            Self::None => tr("No label"),
            Self::Personal => tr("Personal"),
            Self::Project => tr("Project"),
            Self::Shared => tr("Shared"),
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Entry {
    path: PathBuf,
    label: Label,
}

#[derive(Default)]
pub(super) struct Folders(Vec<Entry>);

impl Folders {
    pub(super) fn for_mode(mode: &Mode, cx: &App) -> Self {
        if matches!(mode, Mode::Send(_)) {
            Self::default()
        } else {
            Self::load(cx).unwrap_or_default()
        }
    }

    pub(super) fn load(cx: &App) -> anyhow::Result<Self> {
        if let Some(value) = Library::global(cx).read(cx).setting(LIST) {
            let entries: Vec<Entry> = serde_json::from_str(&value)?;
            anyhow::ensure!(
                entries.iter().all(|e| e.path.is_absolute()),
                "Invalid collection path"
            );
            return Ok(Self(entries));
        }
        let mut folders = Self::default();
        if let Some(folder) = saved_folder(COLLECTION, cx) {
            folders.select(&folder);
        }
        Ok(folders)
    }

    pub(super) fn current(&self) -> Option<PathBuf> {
        self.0.first().map(|e| e.path.clone())
    }

    pub(super) fn sibling(&self, current: &Path, name: &str) -> Option<PathBuf> {
        let parent = current.parent()?;
        self.0
            .iter()
            .find(|entry| {
                entry.path != current
                    && entry.path.parent() == Some(parent)
                    && entry.path.file_name().and_then(|file| file.to_str()) == Some(name)
            })
            .map(|entry| entry.path.clone())
    }

    pub(super) fn select(&mut self, path: &Path) {
        if let Some(index) = self.0.iter().position(|e| e.path == path) {
            self.0[..=index].rotate_right(1);
        } else {
            self.0.insert(
                0,
                Entry {
                    path: path.to_owned(),
                    label: Label::None,
                },
            );
        }
    }

    fn save(&self, cx: &App) -> anyhow::Result<()> {
        let library = Library::global(cx);
        let library = library.read(cx);
        library.set_setting(LIST, &serde_json::to_string(&self.0)?)?;
        // An empty list is meaningful. Never revive a forgotten legacy entry.
        if library
            .setting(COLLECTION)
            .is_some_and(|path| !path.is_empty())
        {
            library.set_setting(COLLECTION, "")?;
        }
        Ok(())
    }

    pub(super) fn remember(path: &Path, cx: &App) -> anyhow::Result<()> {
        let mut folders = Self::load(cx)?;
        folders.select(path);
        folders.save(cx)
    }
}

enum Change {
    Select(PathBuf),
    Label(Label),
    Forget,
}

fn change(inbox: &Inbox, action: Change, w: &mut Window, cx: &mut App) {
    let result = Folders::load(cx).and_then(|mut folders| {
        match action {
            Change::Select(path) => folders.select(&path),
            Change::Label(label) => {
                folders.select(&inbox.folder);
                if let Some(current) = folders.0.first_mut() {
                    current.label = label;
                }
            }
            Change::Forget => folders.0.retain(|e| e.path != inbox.folder),
        }
        folders.save(cx)?;
        Ok(folders.current())
    });
    match result {
        Ok(folder) => {
            w.close_dialog(cx);
            if let Some(folder) = folder {
                Inbox::show(inbox.paths.clone(), inbox.mode.clone(), folder, w, cx);
            }
        }
        Err(error) => report(w, cx, tr("Couldn’t open OKF inbox."), &error),
    }
}

pub(super) fn controls(inbox: &Rc<Inbox>, folders: &Folders) -> impl IntoElement {
    let switch = Rc::clone(inbox);
    let edit = Rc::clone(inbox);
    let current = folders.0.first().map_or(Label::None, |e| e.label);
    let switcher = Button::new("collection-picker")
        .small()
        .label(tr("Switch collection ▾"))
        .dropdown_menu(move |menu, _, cx| {
            let mut menu = menu.scrollable(true);
            if let Ok(saved) = Folders::load(cx) {
                for entry in saved.0 {
                    let owner = Rc::clone(&switch);
                    let title = format!("{} · {}", entry.label.title(), entry.path.display());
                    let checked = entry.path == switch.folder;
                    menu = menu.item(PopupMenuItem::new(title).checked(checked).on_click(
                        move |_, w, c| change(&owner, Change::Select(entry.path.clone()), w, c),
                    ));
                }
            }
            let add = Rc::clone(&switch);
            let forget = Rc::clone(&switch);
            menu.separator()
                .item(
                    PopupMenuItem::new(tr("Add folder…"))
                        .on_click(move |_, w, c| add.act("3", w, c)),
                )
                .item(
                    PopupMenuItem::new(tr("Forget folder"))
                        .on_click(move |_, w, c| change(&forget, Change::Forget, w, c)),
                )
        });
    let labels = Button::new("collection-label")
        .small()
        .label(format!("{} · {} ▾", tr("Local label"), current.title()))
        .dropdown_menu(move |menu, _, _| {
            let mut menu = menu.label(tr("Labels don’t change sharing"));
            for label in [Label::None, Label::Personal, Label::Project, Label::Shared] {
                let owner = Rc::clone(&edit);
                menu = menu.item(
                    PopupMenuItem::new(label.title())
                        .checked(label == current)
                        .on_click(move |_, w, c| change(&owner, Change::Label(label), w, c)),
                );
            }
            menu
        });
    h_flex().gap_1().child(switcher).child(labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn legacy_folder_and_labels_survive_switches_but_not_forget(cx: &mut gpui_kit::TestAppContext) {
        let dir = crate::test_support::init(cx, &[]);
        let old = dir.path().join("First").join("Inbox");
        let new = dir.path().join("Second").join("Inbox");
        cx.update(|c| {
            let lib = Library::global(c);
            lib.read(c)
                .set_setting(COLLECTION, old.to_str().expect("path"))
                .expect("legacy");
            lib.read(c).set_setting(INBOX, "outbox").expect("send");
            Folders::remember(&new, c).expect("add");
            let mut list = Folders::load(c).expect("load");
            assert_eq!(list.current(), Some(new.clone()));
            assert_eq!(list.0.len(), 2);
            list.0.first_mut().expect("entry").label = Label::Project;
            list.save(c).expect("save");
            for folder in [&old, &new, &new] {
                Folders::remember(folder, c).expect("switch");
            }
            let list = Folders::load(c).expect("reload");
            assert_eq!(list.0.len(), 2);
            assert!(list.0.first().is_some_and(|e| e.label == Label::Project));
            Folders::default().save(c).expect("forget");
            assert!(Folders::load(c).expect("empty").current().is_none());
            assert_eq!(lib.read(c).setting(INBOX).as_deref(), Some("outbox"));
        });
    }
}
