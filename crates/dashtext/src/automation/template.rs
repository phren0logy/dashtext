use std::fmt::Write as _;

use anyhow::Context as _;
use anyhow::bail;
use anyhow::ensure;
use chrono::DateTime;
use chrono::Local;
use dashtext_core::Draft;

use super::lines::Transform;

#[derive(Clone)]
pub struct Snapshot {
    pub draft: Draft,
    pub answers: std::collections::HashMap<String, String>,
    pub target: Option<(dashtext_core::DraftId, String)>,
    pub selection: std::ops::Range<usize>,
    pub now: DateTime<Local>,
}

impl Snapshot {
    pub(super) fn selected_text(&self) -> anyhow::Result<&str> {
        self.draft
            .content()
            .get(self.selection.clone())
            .context("selection outside saved draft")
    }

    pub(super) fn transformed_part(&self, filter: Transform) -> anyhow::Result<String> {
        let selected = self.selected_text()?;
        transform(
            filter,
            if selected.is_empty() {
                self.draft.content()
            } else {
                selected
            },
        )
    }

    pub(super) fn transformed(&self, filter: Transform) -> anyhow::Result<String> {
        self.replace_part(self.transformed_part(filter)?)
    }

    pub(super) fn replace_part(&self, part: String) -> anyhow::Result<String> {
        self.selected_text()?;
        if self.selection.is_empty() {
            return Ok(part);
        }
        let mut content = self.draft.content().to_owned();
        content.replace_range(self.selection.clone(), &part);
        Ok(content)
    }

    pub fn render(&self, template: &str, result: &str) -> anyhow::Result<String> {
        expand(template, Some(self), result, &[])
    }
}

pub(super) fn validate(template: &str, prompts: &[super::Prompt]) -> anyhow::Result<()> {
    expand(template, None, "", prompts).map(drop)
}

// Do not let repeated [[result]] references double memory indefinitely in a chain.
const MAX_RENDERED: usize = 8 * 1024 * 1024;

fn transform(filter: Transform, text: &str) -> anyhow::Result<String> {
    ensure!(text.len() <= MAX_RENDERED, "transformation exceeds 8 MiB");
    Ok(filter.apply(text))
}

// Parse the same way for validation and execution, without reinterpreting substituted text.
fn expand(
    mut template: &str,
    snapshot: Option<&Snapshot>,
    result: &str,
    prompts: &[super::Prompt],
) -> anyhow::Result<String> {
    let now = snapshot.map_or_else(Local::now, |s| s.now);
    let draft = snapshot.map(|s| &s.draft);
    let content = draft.map_or("", Draft::content);
    let selected = snapshot.map(Snapshot::selected_text).transpose()?;
    let mut text = String::new();
    while let Some((literal, rest)) = template.split_once("[[") {
        push_checked(&mut text, literal)?;
        let (token, tail) = rest.split_once("]]").context("unclosed template tag")?;
        template = tail;
        let mut parts = token.split('|').map(str::trim);
        let key = parts.next().unwrap_or_default();
        let mut value = match key {
            name if name.starts_with("prompt:") => {
                let id = &name[7..];
                match snapshot {
                    Some(s) => s
                        .answers
                        .get(id)
                        .with_context(|| format!("missing prompt {id}"))?
                        .clone(),
                    None if prompts.iter().any(|p| p.key == id) => String::new(),
                    None => bail!("undeclared prompt {id}"),
                }
            }
            "selected_or_draft" => selected
                .filter(|text| !text.trim().is_empty())
                .unwrap_or(content)
                .to_owned(),
            "draft" | "content" => content.to_owned(),
            "selection" => selected.unwrap_or_default().to_owned(),
            "first_line" => content.lines().next().unwrap_or_default().to_owned(),
            "title" => draft.map_or("", Draft::title).to_owned(),
            "body" => content
                .split_once('\n')
                .map_or("", |(_, body)| body)
                .to_owned(),
            "uuid" => draft.map(|d| d.id().to_string()).unwrap_or_default(),
            "created_at" | "updated_at" => draft
                .map(if key == "created_at" {
                    Draft::created_at
                } else {
                    Draft::modified_at
                })
                .and_then(|stamp| DateTime::from_timestamp_millis(stamp.as_millis()))
                .map(|time| time.to_rfc3339())
                .unwrap_or_default(),
            "source" => draft.and_then(Draft::source).unwrap_or_default().to_owned(),
            "source_url" => draft
                .and_then(Draft::source_url)
                .unwrap_or_default()
                .to_owned(),
            "tags" => draft.map(|d| d.tags().join(", ")).unwrap_or_default(),
            "result" => result.to_owned(),
            "date" => now.format("%Y-%m-%d").to_string(),
            "time" => now.format("%H:%M").to_string(),
            _ => bail!("unknown template tag {key}"),
        };
        for filter in parts {
            value = match filter {
                "url_encode" => url::form_urlencoded::byte_serialize(value.as_bytes())
                    .collect::<String>()
                    .replace('+', "%20"),
                "html_escape" => value
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
                    .replace(char::from(39), "&#39;"),
                "json_escape" => {
                    let quoted = serde_json::to_string(&value)?;
                    quoted[1..quoted.len() - 1].to_owned()
                }
                "markdown_quote" => markdown_lines(&value, "> "),
                "markdown_bullets" => markdown_lines(&value, "- "),
                "markdown_tasks" => markdown_lines(&value, "- [ ] "),
                "toggle_tasks" => transform(Transform::ToggleTasks, &value)?,
                "sort_lines" => transform(Transform::SortLines, &value)?,
                "unique_lines" => transform(Transform::UniqueLines, &value)?,
                "trim" => value.trim().to_owned(),
                "uppercase" => value.to_uppercase(),
                "lowercase" => value.to_lowercase(),
                key if key.starts_with("truncate:") => {
                    value.chars().take(key[9..].parse()?).collect()
                }
                fmt if key == "date" && fmt.contains('%') => {
                    let mut value = String::new();
                    write!(value, "{}", now.format(fmt)).context("invalid date format")?;
                    value
                }
                _ => bail!("unknown filter {filter}"),
            };
            ensure!(value.len() <= MAX_RENDERED, "template filter exceeds 8 MiB");
        }
        push_checked(&mut text, &value)?;
    }
    push_checked(&mut text, template)?;
    Ok(text)
}

fn push_checked(text: &mut String, value: &str) -> anyhow::Result<()> {
    ensure!(
        text.len().saturating_add(value.len()) <= MAX_RENDERED,
        "rendered template exceeds 8 MiB"
    );
    text.push_str(value);
    Ok(())
}

// Preserve the selection's whitespace, blank lines, existing task states and line endings.
fn markdown_lines(text: &str, prefix: &str) -> String {
    let mut output = String::new();
    for line in text.split_inclusive('\n') {
        let body = line.trim_start_matches([' ', '\t']);
        output.push_str(&line[..line.len() - body.len()]);
        if prefix == "> " {
            output.push_str(if body.trim().is_empty() { ">" } else { prefix });
            output.push_str(body);
            continue;
        }
        if body.trim().is_empty() {
            output.push_str(body);
            continue;
        }
        let content = ["- ", "* ", "+ "]
            .into_iter()
            .find_map(|p| body.strip_prefix(p))
            .unwrap_or(body);
        if ["[ ] ", "[x] ", "[X] "]
            .iter()
            .any(|p| content.starts_with(p))
        {
            output.push_str("- ");
        } else {
            output.push_str(prefix);
        }
        output.push_str(content);
    }
    output
}
