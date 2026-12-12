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
    },
    /// Add a draft to the inbox without opening a window.
    New {
        /// The draft's text. Read from standard input when omitted.
        text: Vec<String>,
        /// Flag the new draft.
        #[arg(long)]
        flag: bool,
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
            Command::Open => Ok(Invocation::Gui(Request::Open)),
            Command::Inbox => Ok(Invocation::Gui(Request::Inbox)),
            Command::Capture => Ok(Invocation::Gui(Request::Capture)),
            #[cfg(target_os = "linux")]
            Command::Clipboard { primary, flag } => {
                let content = read_clipboard(primary)?;
                save_draft(paths, &content, flag)?;
                Ok(Invocation::Done)
            }
            Command::New { text, flag } => {
                new_draft(paths, &text, flag)?;
                Ok(Invocation::Done)
            }
        }
    }
}

fn new_draft(paths: &Paths, text: &[String], flag: bool) -> anyhow::Result<()> {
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

    save_draft(paths, &content, flag)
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

fn save_draft(paths: &Paths, content: &str, flag: bool) -> anyhow::Result<()> {
    if content.trim().is_empty() {
        bail!("the draft is empty");
    }

    let store = Store::open(&paths.library()).context("could not open the draft library")?;
    let draft = store.create_draft(content, Folder::Inbox, flag)?;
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
        assert!(save_draft(&paths, "  \t\n", false).is_err());
        save_draft(&paths, text, true).expect("capture");
        let drafts = Store::open(&paths.library())
            .expect("open")
            .drafts(Scope::Inbox, Sort::default())
            .expect("inbox");
        assert_eq!(drafts.len(), 1);
        let draft = drafts.first().expect("saved draft");
        assert_eq!(draft.content(), text);
        assert!(draft.is_flagged());
    }
}
