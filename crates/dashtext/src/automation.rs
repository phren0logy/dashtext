//! File-based actions. Only trusted, explicitly installed files are run.
mod assist;
pub use assist::ai_presets;
pub use assist::save_instruction;
#[cfg(unix)]
mod collection;
pub mod recipe;
#[cfg(unix)]
pub use collection::Collection;
mod chain;
mod preview;
pub use preview::Preview;
pub use preview::excerpt;
mod request;
mod template;

use std::fs;
use std::fs::OpenOptions;
use std::io::Read as _;
use std::io::Write as _;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context as _;
use anyhow::ensure;
use serde::Deserialize;
pub use template::Snapshot;

use crate::lines::Transform;
#[cfg(unix)]
use crate::paths::Paths;

pub fn has_tasks(text: &str) -> bool {
    Transform::ToggleTasks.apply(text) != text
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub name: String,
    #[serde(default)]
    pub group: String,
    pub shortcut: Option<u8>,
    #[serde(default)]
    pub prompts: Vec<Prompt>,
    #[serde(default)]
    archive: bool,
    steps: Vec<Step>,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prompt {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub default: String,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Assist {
        instruction: String,
    },
    Include {
        action: String,
    },
    Template {
        text: String,
    },
    AppendDraft {
        #[serde(default = "draft")]
        text: String,
        #[serde(default)]
        prepend: bool,
    },
    Copy {
        #[serde(default = "draft")]
        text: String,
    },
    Append {
        path: PathBuf,
        #[serde(default = "draft")]
        text: String,
    },
    OpenUrl {
        url: String,
    },
    Script {
        script: String,
        #[serde(default = "draft")]
        text: String,
    },
    Http {
        url: String,
        body: Option<String>,
        #[serde(default)]
        headers: request::Headers,
    },
    Transform {
        filter: Transform,
    },
    ReplaceSelection {
        text: String,
    },
    Replace {
        text: String,
    },
}

fn draft() -> String {
    "[[draft]]".into()
}

#[derive(Default)]
pub struct Outcome {
    pub insertion: Option<(dashtext_core::DraftId, String, bool)>,
    pub replacement: Option<String>,
    pub archive: bool,
}

const MAX_BYTES: usize = 4 * 1024 * 1024;

pub fn read_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "expected a regular file"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "action file exceeds 4 MiB");
    Ok(bytes)
}

pub fn parse(bytes: &[u8]) -> anyhow::Result<Action> {
    let action: Action = serde_json::from_slice(bytes)?;
    ensure!(
        !action.name.trim().is_empty()
            && !action
                .name
                .chars()
                .chain(action.group.chars())
                .any(char::is_control),
        "invalid action name or group"
    );
    ensure!(
        action.shortcut.is_none_or(|n| (1..=9).contains(&n)),
        "shortcut must be 1 through 9"
    );
    ensure!(!action.steps.is_empty(), "action needs at least one step");
    ensure!(action.steps.len() <= 64, "too many steps");
    ensure!(action.prompts.len() <= 8, "too many prompts");
    let mut keys = std::collections::HashSet::new();
    for prompt in &action.prompts {
        ensure!(
            !prompt.key.is_empty()
                && prompt
                    .key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                && keys.insert(&prompt.key),
            "invalid or duplicate prompt key"
        );
        ensure!(
            !prompt.label.trim().is_empty() && !prompt.label.chars().any(char::is_control),
            "invalid prompt label"
        );
        template::validate(&prompt.default, &[])?;
    }
    for (index, step) in action.steps.iter().enumerate() {
        let check = |s: &str| {
            template::validate(s, &action.prompts).with_context(|| format!("step {}", index + 1))
        };
        match step {
            Step::Assist { instruction } => action.validate_instruction(instruction)?,
            Step::Transform { .. } => {}
            Step::Copy { text }
            | Step::Template { text }
            | Step::AppendDraft { text, .. }
            | Step::ReplaceSelection { text }
            | Step::Replace { text } => check(text)?,
            Step::Include { action } => ensure!(valid_name(action), "expected an action filename"),
            Step::Script { script, text } => {
                ensure!(
                    valid_name(script)
                        && !Path::new(script)
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("json")),
                    "expected a local script filename"
                );
                check(text)?;
            }
            Step::Append { path, text } => {
                ensure!(
                    path.is_absolute() || path.starts_with("~/"),
                    "use an absolute path or ~/"
                );
                check(text)?;
            }
            Step::OpenUrl { url } => check(url)?,
            Step::Http { url, body, headers } => {
                check(url)?;
                request::validate(headers).with_context(|| format!("step {}", index + 1))?;
                for value in headers.values() {
                    check(value)?;
                }
                if let Some(text) = body {
                    check(text)?;
                }
            }
        }
    }
    action.validate_destination()?;
    Ok(action)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.chars().any(char::is_control)
}

fn web_url(value: &str) -> anyhow::Result<String> {
    let url = url::Url::parse(value.trim()).context("invalid web address")?;
    ensure!(
        matches!(url.scheme(), "https" | "http") && url.has_host(),
        "expected http or https"
    );
    Ok(url.into())
}

fn append(path: &Path, text: &str) -> anyhow::Result<()> {
    let path = if let Ok(relative) = path.strip_prefix("~/") {
        directories::UserDirs::new()
            .context("missing home directory")?
            .home_dir()
            .join(relative)
    } else {
        path.to_path_buf()
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.create(true).append(true).open(path)?;
    file.write_all(text.as_bytes())?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn persist_clipboard(text: &str) -> anyhow::Result<()> {
    invoke(&mut Command::new("wl-copy"), text, false).map(drop)
}

// Drain output while sending input so a filter can stream more than a pipe buffer.
fn invoke(command: &mut Command, input: &str, capture: bool) -> anyhow::Result<String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(if capture {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| {
            format!(
                "could not launch {}",
                command.get_program().to_string_lossy()
            )
        })?;
    let mut stdin = child.stdin.take().context("missing stdin")?;
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input.as_bytes()));
        let out = child.wait_with_output()?;
        ensure!(out.status.success(), "{}", out.status);
        writer
            .join()
            .map_err(|_panic| anyhow::anyhow!("input writer failed"))??;
        String::from_utf8(out.stdout).context("action output must be UTF-8")
    })
}

impl Action {
    pub fn builtins() -> impl Iterator<Item = (&'static str, Self)> {
        let insert = |prepend| Step::AppendDraft {
            text: "[[selected_or_draft]]".into(),
            prepend,
        };
        let transform = |filter: &str| Step::Replace {
            text: format!("[[draft|{filter}]]"),
        };
        [
            ("append", "Drafts", "Append to Draft…", insert(false)),
            ("prepend", "Drafts", "Prepend to Draft…", insert(true)),
            (
                "quote",
                "Markdown",
                "Quote Draft",
                transform("markdown_quote"),
            ),
            (
                "tasks",
                "Markdown",
                "Make Checklist",
                transform("markdown_tasks"),
            ),
            (
                "bullets",
                "Markdown",
                "Make Bullet List",
                transform("markdown_bullets"),
            ),
            (
                "toggle-tasks",
                "Markdown",
                "Toggle Checklist",
                Step::Transform {
                    filter: Transform::ToggleTasks,
                },
            ),
            (
                "sort-lines",
                "Text",
                "Sort Lines",
                Step::Transform {
                    filter: Transform::SortLines,
                },
            ),
            (
                "unique-lines",
                "Text",
                "Remove Duplicate Lines",
                Step::Transform {
                    filter: Transform::UniqueLines,
                },
            ),
        ]
        .into_iter()
        .chain(assist::builtins())
        .map(|(id, group, name, step)| {
            (
                id,
                Self {
                    name: name.into(),
                    group: group.into(),
                    shortcut: None,
                    prompts: Vec::new(),
                    archive: false,
                    steps: vec![step],
                },
            )
        })
        .chain([(
            "sort-unique",
            Self {
                name: "Sort and Remove Duplicate Lines".into(),
                group: "Text".into(),
                shortcut: None,
                prompts: vec![],
                archive: false,
                steps: vec![
                    Step::Template {
                        text: "[[selected_or_draft|unique_lines]]".into(),
                    },
                    Step::ReplaceSelection {
                        text: "[[result|sort_lines]]".into(),
                    },
                ],
            },
        )])
    }

    fn check_selection(&self, snapshot: &Snapshot) -> anyhow::Result<()> {
        if self
            .steps
            .iter()
            .any(|s| matches!(s, Step::ReplaceSelection { .. }))
            && !snapshot.selection.is_empty()
        {
            // selected_or_draft falls back to the whole draft for whitespace.
            // Never substitute that text into a whitespace-only range.
            ensure!(
                !snapshot.selected_text()?.trim().is_empty(),
                "select nonblank text or clear the selection"
            );
        }
        Ok(())
    }

    pub fn run(&self, dir: &Path, snapshot: &Snapshot) -> anyhow::Result<Outcome> {
        // Windows only exposes our in-process built-ins. Check the entire
        // action before running a step, even if a future caller bypasses discovery.
        #[cfg(not(unix))]
        ensure!(
            self.steps.iter().all(|step| matches!(
                step,
                Step::Template { .. }
                    | Step::Transform { .. }
                    | Step::Replace { .. }
                    | Step::ReplaceSelection { .. }
                    | Step::AppendDraft { .. }
            )),
            "External actions are unavailable on this platform"
        );
        self.check_selection(snapshot)?;
        let mut outcome = Outcome {
            insertion: None,
            replacement: None,
            archive: self.archive,
        };
        let mut result = String::new();
        for (index, step) in self.steps.iter().enumerate() {
            let render = |s: &str| snapshot.render(s, &result);
            let mut execute = || -> anyhow::Result<Option<String>> {
                match step {
                    Step::Assist { .. } => anyhow::bail!("AI edits require interactive review"),
                    Step::Include { .. } => anyhow::bail!("unresolved action"),
                    Step::Template { text } => return render(text).map(Some),
                    Step::AppendDraft { text, prepend } => {
                        let (id, _) = snapshot
                            .target
                            .as_ref()
                            .context("select a destination draft")?;
                        ensure!(*id != snapshot.draft.id(), "choose a different draft");
                        let value = render(text)?;
                        ensure!(!value.trim().is_empty(), "no text to insert");
                        outcome.insertion = Some((*id, value, *prepend));
                    }
                    Step::Copy { text } => {
                        invoke(
                            &mut Command::new(if cfg!(target_os = "macos") {
                                "pbcopy"
                            } else {
                                "wl-copy"
                            }),
                            &render(text)?,
                            false,
                        )?;
                    }
                    Step::Append { path, text } => append(path, &render(text)?)?,
                    Step::OpenUrl { url } => {
                        let url = web_url(&render(url)?)?;
                        invoke(
                            Command::new(if cfg!(target_os = "macos") {
                                "open"
                            } else {
                                "xdg-open"
                            })
                            .arg(url),
                            "",
                            false,
                        )?;
                    }
                    Step::Http { url, body, headers } => {
                        return request::send(url, body.as_deref(), headers, render).map(Some);
                    }
                    Step::Script { script, text } => {
                        let path = dir.join(script);
                        ensure!(
                            fs::symlink_metadata(&path)?.is_file(),
                            "expected a regular script"
                        );
                        return invoke(&mut Command::new(path), &render(text)?, true).map(Some);
                    }
                    Step::Transform { filter } => {
                        let new = snapshot.transformed(*filter)?;
                        ensure!(!new.trim().is_empty(), "refusing to erase draft");
                        outcome.replacement = Some(new);
                    }
                    Step::ReplaceSelection { text } => {
                        let part = render(text)?;
                        ensure!(!part.trim().is_empty(), "refusing to erase selection");
                        outcome.replacement = Some(snapshot.replace_part(part)?);
                    }
                    Step::Replace { text } => {
                        let new = render(text)?;
                        ensure!(!new.trim().is_empty(), "refusing to erase draft");
                        outcome.replacement = Some(new);
                    }
                }
                Ok(None)
            };
            if let Some(output) = execute().with_context(|| format!("step {}", index + 1))? {
                result = output;
            }
        }
        Ok(outcome)
    }
}

#[cfg(unix)]
pub fn definitions(dir: &Path) -> anyhow::Result<Vec<String>> {
    let mut names = Vec::new();
    if dir.exists() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if let Some(name) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.strip_suffix(".action.json"))
                && valid_name(name)
                && entry.file_type()?.is_file()
            {
                names.push(name.to_owned());
            }
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(unix)]
pub fn open_folder() -> anyhow::Result<()> {
    let path = Paths::actions()?;
    fs::create_dir_all(&path)?;
    launch(&path, false)
}

#[cfg(unix)]
fn launch(path: &Path, edit: bool) -> anyhow::Result<()> {
    let mut cmd = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if edit && std::env::var_os("OMARCHY_PATH").is_some() {
        let mut cmd = Command::new("omarchy");
        cmd.args(["launch", "editor"]);
        cmd
    } else {
        Command::new("xdg-open")
    };
    let mut child = cmd.arg(path).spawn()?;
    std::thread::spawn(move || {
        _ = child.wait();
    });
    Ok(())
}

#[cfg(unix)]
#[derive(clap::Subcommand, Debug)]
pub enum Management {
    /// Create a starter definition and open it in the default editor.
    New { name: String },
    /// Open an installed definition by filename, without .action.json.
    Edit { name: String },
    /// Validate and install a trusted .action.json file without overwriting.
    Import { file: PathBuf },
    /// Copy one installed definition to a new file.
    Export { name: String, file: PathBuf },
    /// Install a trusted collection without overwriting installed files.
    ImportCollection { file: PathBuf },
    /// Export declarative actions and any included definitions.
    ExportCollection {
        file: PathBuf,
        #[arg(long)]
        group: Option<String>,
    },
    /// Check a JSON definition without executing it.
    Check { file: PathBuf },
    /// List installed definitions and their shortcut slots.
    List,
}

#[cfg(unix)]
fn write_new(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("could not create {}", path.display()))?;
    file.write_all(bytes)?;
    Ok(())
}

#[cfg(unix)]
impl Management {
    pub fn execute(self, dir: &Path) -> anyhow::Result<()> {
        let installed = |name: &str| -> anyhow::Result<PathBuf> {
            ensure!(valid_name(name), "expected an action name");
            Ok(dir.join(format!("{name}.action.json")))
        };
        match self {
            Self::New { name } => {
                let path = installed(&name)?;
                fs::create_dir_all(dir)?;
                let starter = serde_json::json!({"name":name,"group":"Personal","steps":[{"type":"copy","text":"[[draft]]"}]});
                write_new(&path, &serde_json::to_vec_pretty(&starter)?)?;
                println!("{}", path.display());
                launch(&path, true)?;
            }
            Self::Edit { name } => {
                let path = installed(&name)?;
                ensure!(
                    fs::symlink_metadata(&path)?.is_file(),
                    "expected a regular file"
                );
                launch(&path, true)?;
            }
            Self::Import { file } => {
                let name = file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".action.json"))
                    .context("expected a .action.json file")?;
                let bytes = read_file(&file)?;
                parse(&bytes)?;
                fs::create_dir_all(dir)?;
                write_new(&installed(name)?, &bytes)?;
            }
            Self::Export { name, file } => {
                let bytes = read_file(&installed(&name)?)?;
                parse(&bytes)?;
                write_new(&file, &bytes)?;
            }
            Self::ImportCollection { file } => {
                let collection = Collection::read(&file)?;
                collection.install(dir)?;
                println!("Imported {} actions", collection.len());
            }
            Self::ExportCollection { file, group } => {
                let collection = Collection::from_dir(dir, group.as_deref())?;
                collection.save(&file)?;
                println!("Exported {} actions", collection.len());
            }
            Self::Check { file } => {
                let dir = file.parent().context("missing definition directory")?;
                let action = parse(&read_file(&file)?)?.resolve(dir)?;
                println!("Valid definition for {}", action.name);
            }
            Self::List => {
                for name in definitions(dir)? {
                    match parse(&read_file(&installed(&name)?)?) {
                        Ok(action) => println!(
                            "{name}\t{}\t{}\t{}",
                            action.group,
                            action.name,
                            action.shortcut.map_or_else(String::new, |n| n.to_string())
                        ),
                        Err(err) => eprintln!("{name} ({err})"),
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
