//! Local text operations shared by the CLI, action steps and template filters.
use std::collections::HashSet;

use serde::Deserialize;

// Bound both filter input and repeated [[result]] expansion in action chains.
pub(crate) const MAX_RENDERED: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(super) enum Transform {
    /// Toggle Markdown list checkboxes outside fenced code blocks.
    ToggleTasks,
    /// Sort each group of nonblank lines, case-sensitively.
    SortLines,
    /// Keep the first occurrence of each exact line in each nonblank group.
    UniqueLines,
}

impl Transform {
    pub(super) fn apply(self, text: &str) -> String {
        let mut output = String::with_capacity(text.len());
        let mut block = Vec::new();
        let mut fence = None;
        for line in text.split_inclusive('\n') {
            if matches!(self, Self::ToggleTasks) {
                toggle(line, &mut fence, &mut output);
            } else if line.trim().is_empty() {
                self.flush(&mut block, &mut output);
                output.push_str(line);
            } else {
                block.push(line);
            }
        }
        self.flush(&mut block, &mut output);
        output
    }

    // Keep the separators in their original positions, including a possible
    // missing final newline. Blank lines separate independent lists.
    fn flush(self, block: &mut Vec<&str>, output: &mut String) {
        if block.len() < 2 {
            output.extend(block.drain(..));
            return;
        }
        let mut bodies: Vec<_> = block.iter().map(|s| body(s)).collect();
        match self {
            Self::SortLines => bodies.sort_unstable(),
            Self::UniqueLines => {
                let mut seen = HashSet::new();
                bodies.retain(|line| seen.insert(*line));
            }
            Self::ToggleTasks => return,
        }
        let mut previous = "";
        for (value, line) in bodies.iter().zip(block.iter()) {
            output.push_str(previous);
            output.push_str(value);
            previous = ending(line);
        }
        if let Some(last) = block.last() {
            output.push_str(ending(last));
        }
        block.clear();
    }
}

fn body(line: &str) -> &str {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line)
}

fn ending(line: &str) -> &str {
    &line[body(line).len()..]
}

// Toggle only list markers. Leave links, prose, code examples and spacing alone.
fn toggle(line: &str, fence: &mut Option<(char, usize)>, output: &mut String) {
    let trimmed = line.trim_start_matches([' ', '\t']);
    if let Some(marker @ ('`' | '~')) = trimmed.chars().next() {
        let rest = trimmed.trim_start_matches(marker);
        let len = trimmed.len() - rest.len();
        if fence.is_some_and(|(ch, n)| marker == ch && len >= n && rest.trim().is_empty()) {
            *fence = None;
        } else if fence.is_none() && len >= 3 {
            *fence = Some((marker, len));
        }
    }
    if fence.is_none()
        && let Some((prefix, state, suffix)) = checkbox(trimmed)
    {
        output.push_str(&line[..line.len() - trimmed.len()]);
        output.push_str(prefix);
        output.push_str(if state == ' ' { "[x]" } else { "[ ]" });
        output.push_str(suffix);
    } else {
        output.push_str(line);
    }
}

fn checkbox(line: &str) -> Option<(&str, char, &str)> {
    let after_marker = line.strip_prefix(['-', '+', '*']).or_else(|| {
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        (rest.len() < line.len())
            .then_some(rest)?
            .strip_prefix(['.', ')'])
    })?;
    let task = after_marker.trim_start_matches([' ', '\t']);
    if task.len() == after_marker.len() {
        return None;
    }
    let mut chars = task.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some('['), Some(state @ (' ' | 'x' | 'X')), Some(']'))
            if chars.as_str().is_empty() || chars.as_str().starts_with(char::is_whitespace) =>
        {
            Some((&line[..line.len() - task.len()], state, chars.as_str()))
        }
        _ => None,
    }
}
