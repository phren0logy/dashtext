//! Compare exact Markdown lines, including frontmatter, on the folder worker.
use std::ops::Range;
use std::time::Duration;

use gpui_kit::HighlightStyle;
use gpui_kit::Hsla;
use gpui_kit::StyledText;
use similar::ChangeTag;
use similar::TextDiff;

use super::tr;

#[derive(Default, Eq, PartialEq)]
pub(super) struct Lines {
    pub(super) removed: Side,
    pub(super) added: Side,
}

#[derive(Default, Eq, PartialEq)]
pub(super) struct Side {
    count: usize,
    spans: Vec<Range<usize>>,
}

impl Side {
    fn mark(&mut self, offset: usize, len: usize) {
        self.count += 1;
        if let Some(last) = self.spans.last_mut()
            && last.end == offset
        {
            last.end += len;
        } else {
            self.spans.push(offset..offset + len);
        }
    }

    pub(super) fn paint(&self, text: &str, color: Hsla) -> StyledText {
        StyledText::new(text.to_owned()).with_highlights(self.spans.iter().map(|range| {
            (
                range.clone(),
                HighlightStyle {
                    background_color: Some(color.opacity(0.16)),
                    ..Default::default()
                },
            )
        }))
    }
}

impl Lines {
    pub(super) fn between(before: &str, after: &str) -> Self {
        let mut result = Self::default();
        let mut old = 0;
        let mut new = 0;
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(20))
            .diff_lines(before, after);
        for change in diff.iter_all_changes() {
            let len = change.value().len();
            match change.tag() {
                ChangeTag::Insert => {
                    result.added.mark(new, len);
                    new += len;
                }
                ChangeTag::Delete => {
                    result.removed.mark(old, len);
                    old += len;
                }
                ChangeTag::Equal => {
                    old += len;
                    new += len;
                }
            }
        }
        result
    }

    pub(super) fn summary(&self) -> String {
        tr("Lines changed · −%1 +%2")
            .replace("%1", &self.removed.count.to_string())
            .replace("%2", &self.added.count.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_ranges_match_original_utf8_and_line_endings() {
        let before = "# 🌱\r\nSun\r\nLast";
        let after = "# 🌱\r\nLuné\n茶\nLast";
        let diff = Lines::between(before, after);
        assert_eq!(diff.removed.count, 1);
        assert_eq!(diff.added.count, 2);
        assert_eq!(&before[diff.removed.spans[0].clone()], "Sun\r\n");
        assert_eq!(&after[diff.added.spans[0].clone()], "Luné\n茶\n");
        assert!(Lines::between(before, before).added.spans.is_empty());
    }
}
