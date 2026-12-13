//! Print or install the same portable instructions bundled with this executable.
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use anyhow::Context as _;
use clap::Subcommand;

const GUIDE: &str = include_str!("../../../../skills/dashtext/SKILL.md");

#[derive(Debug, Subcommand)]
pub(super) enum Operation {
    /// Install instructions for a local agent. Does not change its permissions.
    Install {
        /// Parent skills directory. Defaults to ~/.agents/skills.
        #[arg(long)]
        dir: Option<PathBuf>,
    },
}

pub(super) fn run(operation: Option<Operation>) -> anyhow::Result<()> {
    let Some(Operation::Install { dir }) = operation else {
        std::io::stdout().write_all(GUIDE.as_bytes())?;
        return Ok(());
    };
    let root = match dir {
        Some(path) => path,
        None => directories::BaseDirs::new()
            .context("could not find your home directory, specify --dir")?
            .home_dir()
            .join(".agents/skills"),
    };
    let folder = root.join("dashtext");
    fs::create_dir_all(&folder)?;
    let file = folder.join("SKILL.md");
    if file.try_exists()? {
        anyhow::ensure!(
            fs::read(&file)? == GUIDE.as_bytes(),
            "{} already exists and differs. Compare it with `dashtext skill` before replacing it.",
            file.display(),
        );
    } else {
        let mut temp = tempfile::NamedTempFile::new_in(&folder)?;
        temp.write_all(GUIDE.as_bytes())?;
        temp.persist_noclobber(&file)?;
    }
    println!("{}", file.display());
    Ok(())
}
