//! Only the open command starts or contacts the desktop app.
use std::io::IsTerminal as _;
use std::io::Read as _;
use std::io::Write as _;
use std::path::PathBuf;

use anyhow::Result;
use anyhow::ensure;
use dashtext_core::markdown_file::MAX_BYTES;
use dashtext_core::markdown_file::MarkdownFile;
use dashtext_core::markdown_file::sections;
use serde_json::json;

use super::Invocation;
use super::Paths;

#[derive(Debug, clap::Subcommand)]
pub(super) enum Command {
    /// Open one local Markdown file in its own editor window.
    Open { file: PathBuf },
    /// Print the file revision and heading hierarchy as JSON.
    Outline { file: PathBuf },
    /// Print the selected heading and all its descendants, preserving line endings.
    Read(Selection),
    /// Preview a complete section replacement from stdin. Use --apply to save.
    Replace {
        #[command(flatten)]
        selection: Selection,
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Debug, clap::Args)]
pub(super) struct Selection {
    file: PathBuf,
    /// One-based heading line from outline, distinguishing duplicate headings.
    #[arg(long)]
    line: usize,
    /// Exact file revision from outline.
    #[arg(long)]
    revision: String,
}

impl Command {
    pub(super) fn run(self, paths: &Paths) -> Result<Invocation> {
        let mut out = std::io::stdout().lock();
        match self {
            Self::Open { file } => {
                let document = MarkdownFile::open(&file)?;
                let path = document
                    .path()
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("Expected a UTF-8 file path"))?;
                ensure!(path.len() <= 32768, "File path too long");
                return Ok(Invocation::Gui(crate::instance::Request::Markdown(
                    path.to_owned(),
                )));
            }
            Self::Outline { file } => {
                let file = MarkdownFile::open(&file)?;
                writeln!(
                    out,
                    "{}",
                    json!({"revision":file.revision(),"sections":sections(file.text())})
                )?;
            }
            Self::Read(s) => {
                let file = MarkdownFile::open(&s.file)?;
                let range = file.section(&s.revision, s.line)?;
                out.write_all(file.text()[range].as_bytes())?;
            }
            Self::Replace {
                selection: s,
                apply,
            } => {
                let mut file = MarkdownFile::open(&s.file)?;
                let input = std::io::stdin();
                ensure!(!input.is_terminal(), "Pipe a replacement section on stdin");
                let mut replacement = String::new();
                input
                    .take(MAX_BYTES as u64 + 1)
                    .read_to_string(&mut replacement)?;
                ensure!(
                    replacement.len() <= MAX_BYTES && !replacement.trim().is_empty(),
                    "Expected a nonempty section of at most 8 MiB"
                );
                let next = file.with_section(&s.revision, s.line, &replacement)?;
                if apply {
                    let recovery = paths.markdown_recovery();
                    let snapshot = file.save_with_snapshot(&next, &recovery)?;
                    writeln!(
                        out,
                        "{}",
                        json!({"revision":file.revision(),"snapshot":snapshot.map(|p| p.to_string_lossy().into_owned())})
                    )?;
                } else {
                    let range = file.section(&s.revision, s.line)?;
                    let end = next.len() - (file.text().len() - range.end);
                    writeln!(
                        out,
                        "{}",
                        json!({"before":&file.text()[range.clone()],"after":&next[range.start..end],"applied":false})
                    )?;
                }
            }
        }
        out.flush()?;
        Ok(Invocation::Done)
    }
}
