//! Headless access to the current user's library. Reads never select or open a draft.
use std::collections::HashSet;
use std::io::Write as _;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Folder;
use dashtext_core::Scope;
use dashtext_core::SearchQuery;
use dashtext_core::Store;
use dashtext_core::StoreError;
use serde_json::json;

use super::Invocation;
use super::parse_id;
use crate::instance;
use crate::instance::Request;
use crate::paths::Paths;

#[derive(clap::Subcommand, Debug)]
pub(super) enum Command {
    /// Search with the editor's filters. Show titles and metadata, newest edits first.
    Search {
        /// Quote a multiword query. Use -- before a query starting with a dash.
        query: String,
        /// All excludes Trash.
        #[arg(long, default_value = "all", value_parser = ["all", "inbox", "archive", "flagged", "trash"])]
        scope: String,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u16).range(1..=100))]
        limit: u16,
        #[arg(long)]
        json: bool,
    },
    /// Print the exact text, or include metadata and a content hash with --json.
    Get(Target),
    /// Show previous versions of a draft, newest first.
    History(Target),
    /// Replace a draft with nonblank UTF-8 text from stdin, preserving whitespace.
    Edit {
        #[command(flatten)]
        target: Target,
        /// Only save if the current text still matches the hash from get --json.
        #[arg(long)]
        if_hash: String,
    },
    /// List or change local Dashtext tags.
    #[command(subcommand)]
    Tags(Tags),
}

#[derive(Debug, clap::Args)]
pub(super) struct Target {
    /// A draft UUID or a Dashtext link.
    #[arg(value_parser = parse_id)]
    id: DraftId,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Subcommand)]
pub(super) enum Tags {
    /// List tags in use outside Trash.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Add local tags without replacing the others.
    Add(Change),
    /// Remove only the named local tags.
    Remove(Change),
}

#[derive(Debug, clap::Args)]
pub(super) struct Change {
    #[command(flatten)]
    target: Target,
    #[arg(required = true, value_name = "TAG")]
    tags: Vec<String>,
}

impl Command {
    pub(super) fn run(self, paths: &Paths) -> anyhow::Result<Invocation> {
        let store = Store::open(&paths.library())?;
        match self {
            Self::Search {
                query,
                scope,
                limit,
                json,
            } => {
                let scope = match scope.as_str() {
                    "inbox" => Scope::Inbox,
                    "archive" => Scope::Archive,
                    "flagged" => Scope::Flagged,
                    "trash" => Scope::Trash,
                    _ => Scope::All,
                };
                let rows = store.search(scope, &SearchQuery::parse(&query), usize::from(limit))?;
                print_rows(&rows, &store.pins()?, json)?;
            }
            Self::Get(Target { id, json }) => {
                let draft = store.draft(id)?.ok_or(StoreError::DraftNotFound(id))?;
                if json {
                    let mut data = serde_json::to_value(metadata(&draft, &store.pins()?))?;
                    data["content"] = json!(draft.content());
                    data["content_hash"] = json!(draft.content_hash());
                    println!("{data}");
                } else {
                    std::io::stdout().write_all(draft.content().as_bytes())?;
                }
            }
            Self::History(Target { id, json }) => {
                store.draft(id)?.ok_or(StoreError::DraftNotFound(id))?;
                let versions = store.history(id)?;
                if json {
                    let data: Vec<_> = versions
                        .iter()
                        .map(|(revision, time, content)| {
                            json!({
                                "revision":revision,"modified_at":time.as_millis(),"content":content
                            })
                        })
                        .collect();
                    println!("{}", serde_json::to_string(&data)?);
                } else {
                    for (revision, time, content) in versions {
                        println!("--- {revision}\t{}\n{content}", time.as_millis());
                    }
                }
            }
            Self::Edit { target, if_hash } => {
                let text = super::read_input(&[], true)?;
                let draft = store.replace_content_if_hash(target.id, &if_hash, &text)?;
                saved(paths, &draft, target.json);
            }
            Self::Tags(Tags::List { json }) => {
                let names = store.tags()?;
                if json {
                    println!("{}", serde_json::to_string(&names)?);
                } else {
                    for name in names {
                        println!("{name}");
                    }
                }
            }
            Self::Tags(Tags::Add(change)) => {
                let draft = store.edit_tags(change.target.id, &change.tags, &[])?;
                saved(paths, &draft, change.target.json);
            }
            Self::Tags(Tags::Remove(change)) => {
                let draft = store.edit_tags(change.target.id, &[], &change.tags)?;
                saved(paths, &draft, change.target.json);
            }
        }
        Ok(Invocation::Done)
    }
}

fn saved(paths: &Paths, draft: &Draft, json: bool) {
    instance::notify(paths, Request::Reload);
    crate::widget::emit(Some("refresh"), None);
    if json {
        println!(
            "{}",
            json!({"id":draft.id().to_string(),"tags":draft.tags(),"content_hash":draft.content_hash()})
        );
    } else {
        println!("{}", draft.id());
    }
}

#[derive(serde::Serialize)]
struct Metadata<'a> {
    id: String,
    title: &'a str,
    folder: &'static str,
    tags: &'a [String],
    flagged: bool,
    modified_at: i64,
    pinned: bool,
}

fn metadata<'a>(draft: &'a Draft, pins: &HashSet<DraftId>) -> Metadata<'a> {
    let folder = match draft.folder() {
        Folder::Inbox => "inbox",
        Folder::Archive => "archive",
        Folder::Trash => "trash",
    };
    Metadata {
        id: draft.id().to_string(),
        title: draft.title(),
        folder,
        tags: draft.tags(),
        flagged: draft.is_flagged(),
        modified_at: draft.modified_at().as_millis(),
        pinned: pins.contains(&draft.id()),
    }
}

pub(super) fn print_rows(
    rows: &[Draft],
    pins: &HashSet<DraftId>,
    json: bool,
) -> anyhow::Result<()> {
    if json {
        let mut out = std::io::BufWriter::new(std::io::stdout().lock());
        serde::Serializer::collect_seq(
            &mut serde_json::Serializer::new(&mut out),
            rows.iter().map(|draft| metadata(draft, pins)),
        )?;
        writeln!(out)?;
        out.flush()?;
    } else {
        for draft in rows {
            println!(
                "{}\t{}",
                draft.id(),
                draft.title().replace(char::is_control, " ")
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use crate::cli::Cli;

    #[test]
    fn bounded_search_accepts_negative_queries() {
        assert!(Cli::try_parse_from(["dashtext", "search", "--json", "--", "-tag:later"]).is_ok());
        for limit in ["0", "101", "-1"] {
            assert!(
                Cli::try_parse_from(["dashtext", "search", "draft", "--limit", limit]).is_err()
            );
        }
    }

    #[test]
    fn writes_require_a_hash_or_named_tags() {
        let id = "01953aef-dc81-7dac-8b88-a70ea9016008";
        assert!(Cli::try_parse_from(["dashtext", "edit", id]).is_err());
        assert!(Cli::try_parse_from(["dashtext", "tags", "remove", id]).is_err());
        assert!(
            Cli::try_parse_from(["dashtext", "tags", "add", id, "one", "two", "--json"]).is_ok()
        );
    }
}
