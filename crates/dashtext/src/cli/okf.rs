use std::path::PathBuf;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;

use super::Invocation;
use super::Paths;
use crate::okf;

#[derive(Debug, clap::Args)]
pub(super) struct Args {
    /// Existing destination directory. Defaults to `DASHTEXT_OKF_FOLDER`.
    #[arg(long)]
    folder: Option<PathBuf>,
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Debug, clap::Subcommand)]
enum Operation {
    /// Save locally first, then try to publish one new Note.
    Capture {
        /// Queue locally without touching the destination until retry.
        #[arg(long)]
        offline: bool,
        /// Mark the new note as a draft for review.
        #[arg(long)]
        draft: bool,
        /// One tag per option. Commas are literal.
        #[arg(long)]
        tag: Vec<String>,
        /// URI of the item described by the note.
        #[arg(long)]
        resource: Option<url::Url>,
        /// Provenance only. Never fetched.
        #[arg(long)]
        source: Vec<String>,
        /// Markdown body. Omit to read exact UTF-8 stdin.
        text: Vec<String>,
    },
    /// List pending filenames for this folder without contacting it.
    Pending,
    /// Retry pending captures for this folder without overwriting files.
    Retry,
}

impl Args {
    pub(super) fn run(self, paths: &Paths) -> Result<Invocation> {
        let folder = self
            .folder
            .or_else(|| std::env::var_os("DASHTEXT_OKF_FOLDER").map(PathBuf::from))
            .context("choose an OKF folder with --folder or DASHTEXT_OKF_FOLDER")?;
        ensure!(!folder.as_os_str().is_empty(), "empty OKF folder");
        let folder = std::path::absolute(folder)?;
        match self.operation {
            Operation::Capture {
                offline,
                draft,
                tag,
                resource,
                source,
                text,
            } => {
                let body = super::read_input(&text, true)?;
                let note = okf::render_note(&body, &tag, resource.as_ref(), &source, draft)?;
                let id = okf::save(paths, &folder, &note, offline)?;
                let prefix = if offline { "pending " } else { "" };
                println!("{prefix}{id}.md");
            }
            Operation::Pending | Operation::Retry => {
                okf::process(
                    paths,
                    &folder,
                    matches!(self.operation, Operation::Retry),
                    |id| println!("{id}.md"),
                )?;
            }
        }
        Ok(Invocation::Done)
    }
}
