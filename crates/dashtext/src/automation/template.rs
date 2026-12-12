use std::fmt::Write as _;

use anyhow::Context as _;
use anyhow::bail;
use chrono::DateTime;
use chrono::Local;
use dashtext_core::Draft;

#[derive(Clone)]
pub struct Snapshot {
    pub draft: Draft,
    pub selection: String,
    pub now: DateTime<Local>,
}

impl Snapshot {
    pub fn render(&self, template: &str, result: &str) -> anyhow::Result<String> {
        expand(template, Some(self), result)
    }
}

pub(super) fn validate(template: &str) -> anyhow::Result<()> {
    expand(template, None, "").map(drop)
}

// Parse the same way for validation and execution, without reinterpreting substituted text.
fn expand(mut template: &str, snapshot: Option<&Snapshot>, result: &str) -> anyhow::Result<String> {
    let now = snapshot.map_or_else(Local::now, |s| s.now);
    let draft = snapshot.map(|s| &s.draft);
    let content = draft.map_or("", Draft::content);
    let mut text = String::new();
    while let Some((literal, rest)) = template.split_once("[[") {
        text.push_str(literal);
        let (token, tail) = rest.split_once("]]").context("unclosed template tag")?;
        template = tail;
        let mut parts = token.split('|').map(str::trim);
        let key = parts.next().unwrap_or_default();
        let mut value = match key {
            "draft" | "content" => content.to_owned(),
            "selection" => snapshot.map(|s| s.selection.clone()).unwrap_or_default(),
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
        }
        text.push_str(&value);
    }
    text.push_str(template);
    Ok(text)
}
