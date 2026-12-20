mod markdown;
mod notes;
mod okf;

mod skill;

use std::io::IsTerminal as _;
use std::io::Read as _;
use std::io::Write as _;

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
#[command(version, about, args_conflicts_with_subcommands = true)]
pub struct Cli {
    /// Run offline storage and editing checks in a temporary library. Print JSON.
    #[arg(long)]
    pub self_test: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Inspect or edit sections in a standalone Markdown file.
    #[command(subcommand)]
    Markdown(markdown::Command),
    /// Capture to a local OKF Markdown folder without starting peer sync.
    Okf(okf::Args),
    /// Transform up to 8 MiB of UTF-8 stdin to stdout without opening the library.
    Filter {
        #[arg(value_enum)]
        name: crate::lines::Transform,
    },
    /// Print the bundled agent skill or install it for local use.
    Skill {
        #[command(subcommand)]
        operation: Option<skill::Operation>,
    },
    /// Listen for desktop-approved Quick Capture and Inbox shortcuts until stopped.
    #[cfg(target_os = "linux")]
    Shortcuts,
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
    Open {
        #[arg(value_parser=parse_id)]
        id: Option<dashtext_core::DraftId>,
    },
    /// List non-trashed drafts, most recently accessed first.
    List {
        #[arg(long)]
        json: bool,
        #[arg(long, conflicts_with = "json")]
        inbox_count: bool,
        /// Print up to three pinned and five recent titles as JSON.
        #[arg(long, conflicts_with_all = ["json", "inbox_count"])]
        panel: bool,
        /// Return only the Inbox count and whether a capture is pending.
        #[arg(long, conflicts_with_all = ["json", "inbox_count", "panel"])]
        widget_state: bool,
    },
    #[command(flatten)]
    Notes(notes::Command),
    /// Open today's local daily note, creating it once.
    Daily,
    /// Resume the persistent scratchpad, creating a pinned draft on first use.
    Scratchpad(ScratchpadArgs),
    /// Add text from arguments or stdin, inserting a newline if needed.
    Append {
        /// A draft UUID or a `dashtext://open/` link.
        #[arg(value_parser = parse_id)]
        id: dashtext_core::DraftId,
        #[arg(long)]
        prepend: bool,
        text: Vec<String>,
    },
    /// Run a verified backup and prune older automatic snapshots.
    Snapshot {
        #[arg(long,default_value="14",value_parser=clap::value_parser!(u16).range(1..=365))]
        keep: u16,
    },
    #[cfg(target_os = "linux")]
    /// Configure or run optional desktop integration.
    Omarchy {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
        args: Vec<String>,
    },
    #[cfg(target_os = "linux")]
    /// Check Omarchy desktop integration.
    Doctor,
    /// Open the drafts window and switch to the inbox.
    Inbox,
    /// Open the quick capture window.
    ///
    /// Bind this to a global shortcut in your desktop environment for
    /// system-wide capture.
    Capture {
        #[command(flatten)]
        input: CaptureInput,
        /// Open Edit with AI for this input. Generate still requires confirmation.
        #[arg(long, requires = "capture_input")]
        ai: bool,
    },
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
    Export(ExportArgs),
    /// Add a draft to the inbox without opening a window.
    New {
        /// Preserve all trailing whitespace from stdin.
        #[arg(long)]
        verbatim: bool,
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

#[derive(Debug, clap::Args)]
#[group(multiple = false)]
struct ScratchpadArgs {
    /// Open the compact editor in its own window.
    #[arg(long)]
    floating: bool,
    /// Append the Wayland primary selection without opening a window.
    #[cfg(target_os = "linux")]
    #[arg(long)]
    append_selection: bool,
    /// Unpin the note into Inbox, leaving the next pad fresh.
    #[arg(long)]
    promote: bool,
}

impl ScratchpadArgs {
    fn run(self, paths: &Paths) -> anyhow::Result<Invocation> {
        if self.floating {
            return Ok(Invocation::Gui(Request::Scratchpad));
        }
        let store = Store::open(&paths.library())?;
        let saved = if self.promote {
            Some(store.promote_scratchpad(None)?)
        } else {
            None
        };
        #[cfg(target_os = "linux")]
        let saved = if self.append_selection {
            Some(store.append_scratchpad(&read_clipboard(true)?)?)
        } else {
            saved
        };
        if let Some(draft) = saved {
            crate::widget::emit(Some("refresh"), None);
            instance::notify(paths, Request::Reload);
            println!("{}", draft.id());
            return Ok(Invocation::Done);
        }
        let draft = store.scratchpad()?;
        crate::widget::emit(Some("refresh"), None);
        Ok(Invocation::Gui(Request::Draft(draft.id())))
    }
}

pub enum Invocation {
    /// Start the GUI (or hand the request to a running instance).
    Gui(Request),
    /// The command ran to completion without the GUI.
    Done,
}

impl Cli {
    pub fn run(self, paths: &Paths) -> anyhow::Result<Invocation> {
        if !matches!(self.command, Some(Command::Filter { .. })) {
            paths.ensure()?;
        }
        match self.command.unwrap_or(Command::Open { id: None }) {
            Command::Filter { name } => filter(name),
            Command::Markdown(command) => command.run(paths),
            Command::Okf(args) => args.run(paths),
            #[cfg(target_os = "linux")]
            Command::Shortcuts => {
                crate::shortcuts::run(paths)?;
                Ok(Invocation::Done)
            }
            Command::Skill { operation } => {
                skill::run(operation)?;
                Ok(Invocation::Done)
            }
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
            Command::Restore { file, to } => restore(paths, &file, to),
            Command::Api(command) => {
                command.execute(paths)?;
                Ok(Invocation::Done)
            }
            #[cfg(unix)]
            Command::Actions(command) => {
                command.execute(&Paths::actions()?)?;
                Ok(Invocation::Done)
            }
            Command::Open { id } => Ok(Invocation::Gui(id.map_or(Request::Open, Request::Draft))),
            Command::List {
                widget_state: true, ..
            } => widget_state(paths),
            Command::List { panel: true, .. } => panel(paths),
            Command::List {
                json, inbox_count, ..
            } => list(paths, json, inbox_count),
            Command::Snapshot { keep } => {
                crate::snapshots::run(paths, keep)?;
                Ok(Invocation::Done)
            }
            Command::Notes(command) => command.run(paths),
            Command::Scratchpad(options) => options.run(paths),
            Command::Daily => {
                let draft = Store::open(&paths.library())?
                    .daily(&chrono::Local::now().format("%Y-%m-%d").to_string())?;
                crate::widget::emit(Some("refresh"), None);
                Ok(Invocation::Gui(Request::Draft(draft.id())))
            }
            Command::Append { id, prepend, text } => {
                let content = read_input(&text, true)?;
                Store::open(&paths.library())?.extend_draft(id, &content, prepend)?;
                instance::notify(paths, Request::Reload);
                println!("{id}");
                Ok(Invocation::Done)
            }
            #[cfg(target_os = "linux")]
            Command::Omarchy { args } => integration(&args),
            #[cfg(target_os = "linux")]
            Command::Doctor => integration(&[String::from("doctor")]),
            Command::Inbox => Ok(Invocation::Gui(Request::Inbox)),
            Command::Capture { input, ai } => input.review(ai),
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
            } => import(paths, &path, preview, &conflicts),
            Command::Export(options) => options.run(paths),
            Command::New {
                text,
                flag,
                tags,
                verbatim,
            } => {
                save_draft(paths, &read_input(&text, verbatim)?, flag, &tags)?;
                Ok(Invocation::Done)
            }
        }
    }
}

#[derive(Debug, clap::Args)]
struct ExportArgs {
    path: std::path::PathBuf,
    #[arg(long,default_value="all",value_parser=["all","inbox","archive","flagged"])]
    scope: String,
    /// Add YAML metadata with source URLs when available. Keep sidecars for reimport.
    #[arg(long)]
    frontmatter: bool,
    /// Export only this draft.
    #[arg(long)]
    id: Option<dashtext_core::DraftId>,
}

impl ExportArgs {
    fn run(self, paths: &Paths) -> anyhow::Result<Invocation> {
        use dashtext_core::Scope;
        let scope = match self.scope.as_str() {
            "inbox" => Scope::Inbox,
            "archive" => Scope::Archive,
            "flagged" => Scope::Flagged,
            _ => Scope::All,
        };
        let mut drafts =
            Store::open(&paths.library())?.drafts(scope, dashtext_core::Sort::default())?;
        if let Some(id) = self.id {
            drafts.retain(|d| d.id() == id);
            if drafts.is_empty() {
                bail!("draft {id} not found in selected scope");
            }
        }
        let (result, format) = if self.frontmatter {
            (
                dashtext_core::export_markdown_with_frontmatter(&self.path, &drafts),
                "Markdown with YAML frontmatter",
            )
        } else {
            (
                dashtext_core::export_markdown(&self.path, &drafts),
                "plain Markdown",
            )
        };
        result.with_context(|| format!("could not export to {}", self.path.display()))?;
        println!(
            "Exported {} as {format} with metadata sidecars",
            drafts.len()
        );
        Ok(Invocation::Done)
    }
}

fn restore(
    paths: &Paths,
    file: &std::path::Path,
    to: Option<std::path::PathBuf>,
) -> anyhow::Result<Invocation> {
    let destination = to.unwrap_or_else(|| paths.library());
    let report = Store::backup_library(file, &destination)?;
    if destination == paths.library() {
        crate::widget::emit(Some("refresh"), None);
    }
    println!("Restored {report} to {}", destination.display());
    Ok(Invocation::Done)
}

fn import(
    paths: &Paths,
    path: &std::path::Path,
    preview: bool,
    conflicts: &str,
) -> anyhow::Result<Invocation> {
    use dashtext_core::ConflictPolicy;
    let drafts = dashtext_core::read_markdown(path)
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
    let policy = match conflicts {
        "skip" => ConflictPolicy::Skip,
        "keep-both" => ConflictPolicy::KeepBoth,
        _ => ConflictPolicy::Abort,
    };
    let count = store.import_with_policy(&drafts, policy)?;
    if count > 0 {
        crate::widget::emit(Some("refresh"), None);
        instance::notify(paths, Request::Reload);
    }
    println!("Imported {count}, skipped {}", drafts.len() - count);
    Ok(Invocation::Done)
}

fn filter(name: crate::lines::Transform) -> anyhow::Result<Invocation> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        bail!("pipe UTF-8 text to dashtext filter");
    }
    let mut bytes = Vec::new();
    stdin
        .take(crate::lines::MAX_RENDERED as u64 + 1)
        .read_to_end(&mut bytes)
        .context("could not read standard input")?;
    if bytes.len() > crate::lines::MAX_RENDERED {
        bail!("transformation exceeds 8 MiB");
    }
    let text = std::str::from_utf8(&bytes).context("standard input must be UTF-8")?;
    let mut output = std::io::stdout().lock();
    output.write_all(name.apply(text).as_bytes())?;
    output.flush()?;
    Ok(Invocation::Done)
}

#[derive(Debug, clap::Args)]
#[group(id = "capture_input", multiple = false)]
struct CaptureInput {
    /// Review piped UTF-8 text (up to 1 MiB) before saving.
    #[arg(long)]
    stdin: bool,
    /// Review clipboard text without saving a draft.
    #[arg(long)]
    clipboard: bool,
    /// Review the Wayland primary selection via wl-paste.
    #[cfg(target_os = "linux")]
    #[arg(long)]
    primary: bool,
    /// Review up to 16 Markdown or text files together (1 MiB total).
    #[arg(long, num_args = 1..=16, value_name = "PATH")]
    files: Vec<std::path::PathBuf>,
}

impl CaptureInput {
    fn review(&self, ai: bool) -> anyhow::Result<Invocation> {
        // A new Wayland client may not receive the selection until after focus.
        #[cfg(target_os = "linux")]
        if self.primary || (self.clipboard && std::env::var_os("WAYLAND_DISPLAY").is_some()) {
            return Ok(Invocation::Gui(Request::read_review(
                read_clipboard(self.primary)?.as_bytes(),
                ai,
            )?));
        }
        let request = if self.stdin {
            let input = std::io::stdin();
            if input.is_terminal() {
                bail!("pipe text into dashtext capture --stdin");
            }
            Request::read_review(input.lock(), ai)?
        } else if self.clipboard {
            Request::Clipboard { ai }
        } else if self.files.is_empty() {
            Request::Capture
        } else {
            Request::Review {
                text: crate::capture::drop_files::read(&self.files)?,
                ai,
            }
        };
        Ok(Invocation::Gui(request))
    }
}

fn read_input(text: &[String], verbatim: bool) -> anyhow::Result<String> {
    let content = if text.is_empty() {
        let mut stdin = std::io::stdin();
        if stdin.is_terminal() {
            bail!("provide the draft text as arguments or on standard input");
        }
        let mut content = String::new();
        stdin
            .read_to_string(&mut content)
            .context("could not read standard input")?;
        if verbatim {
            content
        } else {
            content.trim_end().to_owned()
        }
    } else {
        text.join(" ")
    };

    Ok(content)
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

    crate::widget::emit(Some("inbox"), None);
    // Let a running instance show the new draft; nothing to do otherwise.
    instance::notify(paths, Request::Reload);
    Ok(())
}

fn parse_id(value: &str) -> Result<dashtext_core::DraftId, String> {
    value
        .strip_prefix("dashtext://open/")
        .unwrap_or(value)
        .parse::<dashtext_core::DraftId>()
        .map_err(|e| e.to_string())
}

fn widget_state(paths: &Paths) -> anyhow::Result<Invocation> {
    let store = Store::open(&paths.library())?;
    let pending = store
        .setting("capture.buffer")?
        .is_some_and(|s| !s.trim().is_empty());
    println!(
        "{}",
        serde_json::json!({"count":store.inbox_count()?, "pending":pending})
    );
    Ok(Invocation::Done)
}

fn panel(paths: &Paths) -> anyhow::Result<Invocation> {
    let rows = Store::open(&paths.library())?.panel_titles()?;
    let items: Vec<_> = rows
        .into_iter()
        .map(|(id, title, pinned)| {
            serde_json::json!({"id": id.to_string(), "title": title, "pinned": pinned})
        })
        .collect();
    println!("{}", serde_json::to_string(&items)?);
    Ok(Invocation::Done)
}

fn list(paths: &Paths, json: bool, inbox_count: bool) -> anyhow::Result<Invocation> {
    use dashtext_core::Scope;
    use dashtext_core::Sort;
    use dashtext_core::SortKey;
    let store = Store::open(&paths.library())?;
    if inbox_count {
        println!("{}", store.inbox_count()?);
        return Ok(Invocation::Done);
    }
    let pins = store.pins()?;
    let mut rows = store.drafts(
        Scope::All,
        Sort {
            key: SortKey::Accessed,
            ..Sort::default()
        },
    )?;
    rows.sort_by_key(|d| !pins.contains(&d.id()));
    notes::print_rows(&rows, &pins, json)?;
    Ok(Invocation::Done)
}

#[cfg(target_os = "linux")]
fn integration(args: &[String]) -> anyhow::Result<Invocation> {
    let exe = std::env::current_exe()?;
    let installed = exe
        .parent()
        .and_then(std::path::Path::parent)
        .context("missing prefix")?
        .join("share/dashtext/omarchy/integration.py");
    let path = if installed.is_file() {
        installed
    } else if option_env!("DASHTEXT_PACKAGED").is_some() {
        bail!("Omarchy integration files are missing from this installation");
    } else {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/omarchy/integration.py")
    };
    let status = std::process::Command::new("python3")
        .arg("-I")
        .arg(path)
        .args(args)
        .env("DASHTEXT_BIN", exe)
        .status()
        .context("Omarchy tools need Python 3")?;
    anyhow::ensure!(status.success(), "desktop integration exited with {status}");
    Ok(Invocation::Done)
}

#[cfg(test)]
mod tests {
    use dashtext_core::Scope;
    use dashtext_core::Sort;

    use super::*;

    #[test]
    fn export_frontmatter_is_opt_in_and_respects_the_scope() {
        let dir = tempfile::tempdir().expect("temp");
        let paths = Paths::in_dir(dir.path());
        let store = Store::open(&paths.library()).expect("open");
        let text = "---\noriginal: true\n---\nhello  \n";
        let draft = store
            .create_draft(text, dashtext_core::Folder::Inbox, false)
            .expect("draft");
        let archived = store
            .create_draft("later", dashtext_core::Folder::Archive, false)
            .expect("draft");
        for (folder, args) in [("plain", &[][..]), ("yaml", &["--frontmatter"][..])] {
            let path = dir.path().join(folder);
            Cli::try_parse_from(
                [
                    "dashtext",
                    "export",
                    path.to_str().expect("path"),
                    "--scope",
                    "inbox",
                ]
                .into_iter()
                .chain(args.iter().copied()),
            )
            .expect("parse")
            .run(&paths)
            .expect("export");
            assert!(!path.join(format!("{}.md", archived.id())).exists());
            let md =
                std::fs::read_to_string(path.join(format!("{}.md", draft.id()))).expect("read");
            if args.is_empty() {
                assert_eq!(md, text);
            } else {
                assert!(md.starts_with("---\nid: "));
                assert!(md.ends_with(text));
            }
            let files = dashtext_core::read_markdown(&path).expect("reimport");
            assert_eq!(store.preview_import(&files).expect("preview").new, 0);
        }
    }

    #[test]
    fn capture_review_sources_are_explicit_and_mutually_exclusive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = Paths::in_dir(dir.path());
        let file = dir.path().join("Test note.md");
        let text = "# Title  \n";
        std::fs::write(&file, text).expect("write");
        let path = file.to_str().expect("path");
        let parse = |args: &[&str]| {
            Cli::try_parse_from(
                ["dashtext", "capture"]
                    .into_iter()
                    .chain(args.iter().copied()),
            )
        };
        assert!(matches!(
            parse(&[]).expect("plain").run(&paths),
            Ok(Invocation::Gui(Request::Capture))
        ));
        assert!(parse(&["--stdin"]).is_ok());
        assert!(parse(&["--ai"]).is_err());
        assert!(parse(&["--ai", "--stdin"]).is_ok());
        assert!(parse(&["--ai", "--clipboard"]).is_ok());
        #[cfg(target_os = "linux")]
        {
            assert!(parse(&["--ai", "--primary"]).is_ok());
            assert!(parse(&["--primary", "--clipboard"]).is_err());
        }
        assert!(parse(&["--clipboard", "--stdin"]).is_err());
        assert!(parse(&["--clipboard", "--files", path]).is_err());
        assert!(
            matches!(parse(&["--ai","--files", path]).expect("files").run(&paths), Ok(Invocation::Gui(Request::Review { text:value, ai:true })) if value == text)
        );
        assert!(parse(&["--stdin", "--files", path]).is_err());
        assert!(parse(&["--files"]).is_err());
        assert!(
            matches!(parse(&["--files", path]).expect("files").run(&paths), Ok(Invocation::Gui(Request::Review { text:value, ai:false })) if value == text)
        );
        assert!(!paths.library().exists());
    }

    #[test]
    fn scratchpad_modes_do_not_overlap() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = Paths::in_dir(dir.path());
        let run = |arg| {
            Cli::try_parse_from(["dashtext", "scratchpad", arg])
                .expect("parse")
                .run(&paths)
        };
        assert!(matches!(
            run("--floating"),
            Ok(Invocation::Gui(Request::Scratchpad))
        ));
        assert!(
            Cli::try_parse_from(["dashtext", "scratchpad", "--floating", "--promote"]).is_err()
        );
        assert!(run("--promote").is_err());
        Store::open(&paths.library())
            .expect("open")
            .append_scratchpad("work")
            .expect("append");
        assert!(matches!(run("--promote"), Ok(Invocation::Done)));
        assert!(run("--promote").is_err());
    }

    #[test]
    fn scratchpad_reopens_the_same_editor_target() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = Paths::in_dir(dir.path());
        let open = || {
            let cli = Cli::try_parse_from(["dashtext", "scratchpad"]).expect("command");
            match cli.run(&paths).expect("scratchpad") {
                Invocation::Gui(Request::Draft(id)) => Some(id),
                Invocation::Gui(_) | Invocation::Done => None,
            }
        };
        let id = open().expect("opens a draft");
        assert_eq!(open(), Some(id));
    }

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
