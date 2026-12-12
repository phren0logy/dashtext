use std::io::IsTerminal as _;
use std::io::Read as _;

use anyhow::Context as _;
use anyhow::bail;
use clap::Parser;
use clap::Subcommand;
use dashtext_core::Folder;
use dashtext_core::Store;

use crate::instance;
use crate::instance::Request;
use crate::paths::Paths;

/// Quick capture for plain text.
///
/// Run without a command to open the drafts window. If Dashtext is already
/// running, the running instance handles the request.
#[derive(Debug, Parser)]
#[command(version, about)]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Save a verified SQLite snapshot, including history, Trash and settings.
    Backup { file: std::path::PathBuf },
    /// Check a snapshot or the current library on an isolated copy.
    Verify { file: Option<std::path::PathBuf> },
    /// Recover a trusted snapshot to a new library file. Never overwrite.
    Restore {
        file: std::path::PathBuf,
        /// Defaults to the active library location if it does not exist.
        #[arg(long)]
        to: Option<std::path::PathBuf>,
    },
    /// Manage the opt-in local capture API.
    #[command(subcommand)]
    Api(crate::api::Command),
    /// Manage portable JSON action definitions.
    #[cfg(unix)]
    #[command(subcommand)]
    Actions(crate::automation::Management),
    /// Open the drafts window (the default).
    Open,
    /// Open the drafts window and switch to the inbox.
    Inbox,
    /// Open the quick capture window.
    ///
    /// Bind this to a global shortcut in your desktop environment for
    /// system-wide capture.
    Capture,
    /// Save Wayland clipboard text directly to the inbox.
    #[cfg(target_os = "linux")]
    Clipboard {
        /// Use the primary selection instead of the regular clipboard.
        #[arg(long)]
        primary: bool,
        /// Flag the new draft.
        #[arg(long)]
        flag: bool,
        /// Comma-separated tags, including nested paths.
        #[arg(long, default_value = "")]
        tags: String,
    },
    /// Import a Markdown file or folder, recursively.
    Import {
        path: std::path::PathBuf,
        /// Show counts and conflicting IDs without saving drafts.
        #[arg(long)]
        preview: bool,
        /// How to handle an edited copy of a known draft.
        #[arg(long,default_value="abort",value_parser=["abort","skip","keep-both"])]
        conflicts: String,
    },
    /// Export non-trashed drafts to a new Markdown directory.
    Export {
        path: std::path::PathBuf,
        #[arg(long,default_value="all",value_parser=["all","inbox","archive","flagged"])]
        scope: String,
        /// Export only this draft.
        #[arg(long)]
        id: Option<dashtext_core::DraftId>,
    },
    /// Add a draft to the inbox without opening a window.
    New {
        /// The draft's text. Read from standard input when omitted.
        text: Vec<String>,
        /// Flag the new draft.
        #[arg(long)]
        flag: bool,
        /// Comma-separated tags, including nested paths.
        #[arg(long, default_value = "")]
        tags: String,
    },
}

pub enum Invocation {
    /// Start the GUI (or hand the request to a running instance).
    Gui(Request),
    /// The command ran to completion without the GUI.
    Done,
}

impl Cli {
    pub fn run(self, paths: &Paths) -> anyhow::Result<Invocation> {
        match self.command.unwrap_or(Command::Open) {
            Command::Backup { file } => {
                let report = Store::backup_library(&paths.library(), &file)?;
                println!("Saved {report} to {}", file.display());
                Ok(Invocation::Done)
            }
            Command::Verify { file } => {
                let source = file.unwrap_or_else(|| paths.library());
                let report = Store::verify_library(&source)?;
                println!("Verified {report} in {}", source.display());
                Ok(Invocation::Done)
            }
            Command::Restore { file, to } => {
                let destination = to.unwrap_or_else(|| paths.library());
                let report = Store::backup_library(&file, &destination)?;
                println!("Restored {report} to {}", destination.display());
                Ok(Invocation::Done)
            }
            Command::Api(command) => {
                command.execute(paths)?;
                Ok(Invocation::Done)
            }
            #[cfg(unix)]
            Command::Actions(command) => {
                command.execute(&Paths::actions()?)?;
                Ok(Invocation::Done)
            }
            Command::Open => Ok(Invocation::Gui(Request::Open)),
            Command::Inbox => Ok(Invocation::Gui(Request::Inbox)),
            Command::Capture => Ok(Invocation::Gui(Request::Capture)),
            #[cfg(target_os = "linux")]
            Command::Clipboard {
                primary,
                flag,
                tags,
            } => {
                let content = read_clipboard(primary)?;
                save_draft(paths, &content, flag, &tags)?;
                Ok(Invocation::Done)
            }
            Command::Import {
                path,
                preview,
                conflicts,
            } => {
                use dashtext_core::ConflictPolicy;
                let drafts = dashtext_core::read_markdown(&path)
                    .with_context(|| format!("could not read {}", path.display()))?;
                let store = Store::open(&paths.library())?;
                if preview {
                    let summary = store.preview_import(&drafts)?;
                    println!("{summary}");
                    for id in summary.conflicts {
                        println!("Conflict {id}");
                    }
                    return Ok(Invocation::Done);
                }
                let policy = match conflicts.as_str() {
                    "skip" => ConflictPolicy::Skip,
                    "keep-both" => ConflictPolicy::KeepBoth,
                    _ => ConflictPolicy::Abort,
                };
                let count = store.import_with_policy(&drafts, policy)?;
                if count > 0 {
                    instance::notify(paths, Request::Reload);
                }
                println!("Imported {count} of {} drafts", drafts.len());
                Ok(Invocation::Done)
            }
            Command::Export { path, scope, id } => {
                use dashtext_core::Scope;
                let scope = match scope.as_str() {
                    "inbox" => Scope::Inbox,
                    "archive" => Scope::Archive,
                    "flagged" => Scope::Flagged,
                    _ => Scope::All,
                };
                let mut drafts =
                    Store::open(&paths.library())?.drafts(scope, dashtext_core::Sort::default())?;
                if let Some(id) = id {
                    drafts.retain(|d| d.id() == id);
                    if drafts.is_empty() {
                        bail!("draft {id} not found in selected scope");
                    }
                }
                dashtext_core::export_markdown(&path, &drafts)
                    .with_context(|| format!("could not export to {}", path.display()))?;
                println!("Exported {} drafts", drafts.len());
                Ok(Invocation::Done)
            }
            Command::New { text, flag, tags } => {
                new_draft(paths, &text, flag, &tags)?;
                Ok(Invocation::Done)
            }
        }
    }
}

fn new_draft(paths: &Paths, text: &[String], flag: bool, tags: &str) -> anyhow::Result<()> {
    let content = if text.is_empty() {
        let mut stdin = std::io::stdin();
        if stdin.is_terminal() {
            bail!("provide the draft text as arguments or on standard input");
        }
        let mut content = String::new();
        stdin
            .read_to_string(&mut content)
            .context("could not read standard input")?;
        content.trim_end().to_owned()
    } else {
        text.join(" ")
    };

    save_draft(paths, &content, flag, tags)
}

#[cfg(target_os = "linux")]
fn read_clipboard(primary: bool) -> anyhow::Result<String> {
    let mut paste = std::process::Command::new("wl-paste");
    if primary {
        paste.arg("--primary");
    }
    let output = paste
        .args(["--no-newline", "--type", "text"])
        .output()
        .context("could not start wl-paste (install wl-clipboard)")?;
    if !output.status.success() {
        bail!("no text available from wl-paste ({})", output.status);
    }
    String::from_utf8(output.stdout).context("clipboard text is not UTF-8")
}

fn save_draft(paths: &Paths, content: &str, flag: bool, tags: &str) -> anyhow::Result<()> {
    if content.trim().is_empty() {
        bail!("the draft is empty");
    }

    let store = Store::open(&paths.library()).context("could not open the draft library")?;
    let draft = store.create_tagged(content, Folder::Inbox, flag, tags)?;
    println!("{}", draft.id());

    // Let a running instance show the new draft; nothing to do otherwise.
    instance::notify(paths, Request::Reload);
    Ok(())
}

#[cfg(test)]
mod tests {
    use dashtext_core::Scope;
    use dashtext_core::Sort;

    use super::*;

    #[test]
    fn capture_preserves_text_and_flag_and_rejects_blanks() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = Paths::in_dir(dir.path());
        let text = "  first  \nβ\n";
        assert!(save_draft(&paths, "  \t\n", false, "").is_err());
        save_draft(&paths, text, true, "Work").expect("capture");
        let drafts = Store::open(&paths.library())
            .expect("open")
            .drafts(Scope::Inbox, Sort::default())
            .expect("inbox");
        assert_eq!(drafts.len(), 1);
        let draft = drafts.first().expect("saved draft");
        assert_eq!(draft.content(), text);
        assert!(draft.is_flagged());
        assert!(draft.has_tag("work"));
    }
}
