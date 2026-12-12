//! A dry run resolves local values only. External results are intentionally unknown.
use super::Action;
use super::Snapshot;
use super::Step;

pub struct Preview {
    pub title: String,
    pub detail: String,
}

impl Action {
    pub fn preview(&self, snapshot: &Snapshot) -> anyhow::Result<Vec<Preview>> {
        let mut rows = Vec::new();
        let mut output = false;
        for step in &self.steps {
            let render = |text: &str| -> anyhow::Result<String> {
                if output
                    && text
                        .split("[[")
                        .skip(1)
                        .any(|token| token.trim_start().starts_with("result"))
                {
                    return Ok(format!("Depends on the previous result\n{text}"));
                }
                snapshot.render(text, "")
            };
            let (title, detail) = match step {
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
                Step::Replace { text } => ("Replace Draft".into(), render(text)?),
            };
            output |= matches!(step, Step::Http { .. } | Step::Script { .. });
            rows.push(Preview {
                title,
                detail: excerpt(&detail),
            });
        }
        if self.archive {
            rows.push(Preview {
                title: "Archive Draft".into(),
                detail: "Only after all steps succeed".into(),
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
