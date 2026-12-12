//! File-based actions. Only trusted, explicitly installed files are run.
mod template;

use std::fs;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context as _;
use anyhow::ensure;
use serde::Deserialize;
pub use template::Snapshot;

use crate::paths::Paths;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub name: String,
    #[serde(default)]
    pub group: String,
    pub shortcut: Option<u8>,
    #[serde(default)]
    archive: bool,
    steps: Vec<Step>,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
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
    },
    Replace {
        text: String,
    },
}

fn draft() -> String {
    "[[draft]]".into()
}

pub struct Outcome {
    pub replacement: Option<String>,
    pub archive: bool,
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
    for (index, step) in action.steps.iter().enumerate() {
        let check = |s: &str| template::validate(s).with_context(|| format!("step {}", index + 1));
        match step {
            Step::Copy { text }
            | Step::Append { text, .. }
            | Step::Script { text, .. }
            | Step::Replace { text } => check(text)?,
            Step::OpenUrl { url } => check(url)?,
            Step::Http { url, body } => {
                check(url)?;
                if let Some(text) = body {
                    check(text)?;
                }
            }
        }
        match step {
            Step::Script { script, .. } => ensure!(
                valid_name(script)
                    && !Path::new(script)
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("json")),
                "expected a local script filename"
            ),
            Step::Append { path, .. } => ensure!(
                path.is_absolute() || path.starts_with("~/"),
                "use an absolute path or ~/"
            ),
            Step::Copy { .. } | Step::OpenUrl { .. } | Step::Http { .. } | Step::Replace { .. } => {
            }
        }
    }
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
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    Ok(())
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
    pub fn run(&self, dir: &Path, snapshot: &Snapshot) -> anyhow::Result<Outcome> {
        let mut outcome = Outcome {
            replacement: None,
            archive: self.archive,
        };
        let mut result = String::new();
        for (index, step) in self.steps.iter().enumerate() {
            let render = |s: &str| snapshot.render(s, &result);
            let mut execute = || -> anyhow::Result<Option<String>> {
                match step {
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
                    Step::Http { url, body } => {
                        let mut cmd = Command::new("curl");
                        cmd.args([
                            "--disable",
                            "--silent",
                            "--write-out",
                            "\n%{response_code}",
                            "--globoff",
                            "--max-time",
                            "30",
                            "--max-filesize",
                            "8388608",
                        ]);
                        let input = if let Some(body) = body {
                            cmd.args([
                                "--header",
                                "Content-Type: text/plain; charset=utf-8",
                                "--data-binary",
                                "@-",
                            ]);
                            render(body)?
                        } else {
                            String::new()
                        };
                        cmd.arg("--url").arg(web_url(&render(url)?)?);
                        let response = invoke(&mut cmd, &input, true)?;
                        let (body, status) =
                            response.rsplit_once('\n').context("missing HTTP status")?;
                        ensure!(status.starts_with('2'), "HTTP {status}");
                        return Ok(Some(body.to_owned()));
                    }
                    Step::Script { script, text } => {
                        let path = dir.join(script);
                        ensure!(
                            fs::symlink_metadata(&path)?.is_file(),
                            "expected a regular script"
                        );
                        return invoke(&mut Command::new(path), &render(text)?, true).map(Some);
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

pub fn open_folder() -> anyhow::Result<()> {
    let path = Paths::actions()?;
    fs::create_dir_all(&path)?;
    launch(&path, false)
}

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
    /// Check a JSON definition without executing it.
    Check { file: PathBuf },
    /// List installed definitions and their shortcut slots.
    List,
}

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
                let bytes = fs::read(&file)?;
                parse(&bytes)?;
                fs::create_dir_all(dir)?;
                write_new(&installed(name)?, &bytes)?;
            }
            Self::Export { name, file } => {
                let bytes = fs::read(installed(&name)?)?;
                parse(&bytes)?;
                write_new(&file, &bytes)?;
            }
            Self::Check { file } => {
                println!("Valid definition for {}", parse(&fs::read(file)?)?.name);
            }
            Self::List => {
                for name in definitions(dir)? {
                    match parse(&fs::read(installed(&name)?)?) {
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
