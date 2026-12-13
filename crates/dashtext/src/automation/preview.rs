//! A dry run resolves local values only. External results are intentionally unknown.
use super::Action;
use super::Snapshot;
use super::Step;

pub struct Preview {
    pub title: String,
    pub detail: String,
    /// Only a pure, final transformation can be routed to another destination.
    /// Preserve the actual replacement range and complete output beside the excerpt.
    pub replacement: Option<(std::ops::Range<usize>, String)>,
}

fn part_title(snapshot: &Snapshot) -> &'static str {
    if snapshot.selection.is_empty() {
        "Replace Draft"
    } else {
        "Replace Selection"
    }
}

fn depends_on_result(text: &str) -> bool {
    text.split("[[")
        .skip(1)
        .any(|token| token.trim_start().starts_with("result"))
}

impl Action {
    fn replacement_range(&self, snapshot: &Snapshot) -> Option<std::ops::Range<usize>> {
        let (last, before) = self.steps.split_last()?;
        if self.archive || !before.iter().all(|s| matches!(s, Step::Template { .. })) {
            return None;
        }
        let selection_aware =
            matches!(last, Step::Transform { .. } | Step::ReplaceSelection { .. });
        if selection_aware && !snapshot.selection.is_empty() {
            Some(snapshot.selection.clone())
        } else if selection_aware || matches!(last, Step::Replace { .. }) {
            Some(0..snapshot.draft.content().len())
        } else {
            None
        }
    }

    pub fn preview(&self, snapshot: &Snapshot) -> anyhow::Result<Vec<Preview>> {
        self.check_selection(snapshot)?;
        let mut rows = Vec::new();
        let mut result = Some(String::new());
        for (index, step) in self.steps.iter().enumerate() {
            let render = |text: &str| -> anyhow::Result<String> {
                if result.is_none() && depends_on_result(text) {
                    return Ok(format!("Depends on the previous result\n{text}"));
                }
                snapshot.render(text, result.as_deref().unwrap_or_default())
            };
            let (title, detail) = match step {
                Step::Assist { instruction } => {
                    (crate::i18n::tr("Edit with AI…").into(), instruction.clone())
                }
                Step::Include { .. } => anyhow::bail!("unresolved action"),
                Step::Template { text } => ("Render Template".into(), render(text)?),
                Step::AppendDraft { text, prepend } => {
                    let title = snapshot
                        .target
                        .as_ref()
                        .map_or("selected draft", |(_, label)| label.as_str());
                    let direction = if *prepend { "Prepend to" } else { "Append to" };
                    (format!("{direction} {title}"), render(text)?)
                }
                Step::Copy { text } => ("Copy to Clipboard".into(), render(text)?),
                Step::Append { path, text } => {
                    (format!("Append to {}", path.display()), render(text)?)
                }
                Step::OpenUrl { url } => ("Open in Browser".into(), render(url)?),
                Step::Script { script, text } => (format!("Run {script}"), render(text)?),
                Step::Http { url, body, headers } => {
                    let method = if body.is_some() { "POST" } else { "GET" };
                    let url = render(url)?;
                    let destination = url::Url::parse(&url).map_or_else(
                        |_| "Dynamic destination".to_owned(),
                        |url| url.origin().ascii_serialization(),
                    );
                    let mut lines = vec![destination];
                    if !headers.is_empty() {
                        lines.push(format!(
                            "Headers (values hidden)  {}",
                            headers.keys().cloned().collect::<Vec<_>>().join(", ")
                        ));
                    }
                    if let Some(body) = body {
                        lines.push(render(body)?);
                    }
                    (format!("HTTP {method}"), lines.join("\n"))
                }
                Step::Transform { filter } => (
                    part_title(snapshot).into(),
                    snapshot.transformed_part(*filter)?,
                ),
                Step::ReplaceSelection { text } => (part_title(snapshot).into(), render(text)?),
                Step::Replace { text } => ("Replace Draft".into(), render(text)?),
            };
            if matches!(step, Step::Http { .. } | Step::Script { .. }) {
                result = None;
            } else if let Step::Template { text } = step
                && (result.is_some() || !depends_on_result(text))
            {
                result = Some(detail.clone());
            }
            let replacement = if index + 1 == self.steps.len() {
                self.replacement_range(snapshot)
            } else {
                None
            };
            rows.push(Preview {
                title,
                detail: excerpt(&detail),
                replacement: replacement.map(|range| (range, detail)),
            });
        }
        if self.archive {
            rows.push(Preview {
                title: "Archive Draft".into(),
                detail: "Only after all steps succeed".into(),
                replacement: None,
            });
        }
        Ok(rows)
    }
}

pub fn excerpt(text: &str) -> String {
    if let Some((end, _)) = text.char_indices().nth(1200) {
        format!("{}… (preview shortened)", &text[..end])
    } else if text.is_empty() {
        String::from("(empty)")
    } else {
        text.to_owned()
    }
}
