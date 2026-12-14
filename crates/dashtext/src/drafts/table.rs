//! Navigate top-level GFM tables. The parser supplies UTF-8 offsets, handles
//! escaped pipes and excludes the alignment row from the editable cells.
use std::ops::Range;

use markdown::mdast::Node;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Step {
    pub selection: Range<usize>,
    pub insert: Option<(usize, String)>,
}

fn cell_range(source: &str, cell: &Node) -> Option<Range<usize>> {
    let pos = cell.position()?;
    let raw = source
        .get(pos.start.offset..pos.end.offset)?
        .trim_start_matches([' ', '\t']);
    let inner = raw.strip_prefix('|').unwrap_or(raw);
    if let Some(last) = cell.children()?.last() {
        // The first inline node can start after a Markdown escape. Include
        // the backslash so replacing the selection doesn't leave it behind.
        let start = pos.end.offset - inner.trim_start_matches([' ', '\t']).len();
        return Some(start..last.position()?.end.offset);
    }
    // Empty cells have no child nodes. Leave the caret between the two
    // spaces when a new row has just been inserted.
    let offset = pos.end.offset - inner.len() + usize::from(inner.starts_with(' '));
    Some(offset..offset)
}

pub(super) fn navigate(source: &str, selection: Range<usize>, forward: bool) -> Option<Step> {
    let doc = markdown::to_mdast(source, &markdown::ParseOptions::gfm()).ok()?;
    let table = doc.children()?.iter().find_map(|node| {
        let Node::Table(table) = node else {
            return None;
        };
        let pos = node.position()?;
        (pos.start.offset <= selection.start && selection.end <= pos.end.offset).then_some(table)
    })?;
    let columns = table.align.len();
    let mut cells = Vec::new();
    let mut current = None;
    let pos = table.position.as_ref()?;
    let mut end = pos.end.offset;
    for row in &table.children {
        let entries = row.children()?;
        // GFM folds following prose into the table. Stop at a ragged row
        // or a one-column line without a pipe so Tab never selects prose.
        let bounds = row.position()?;
        let start = bounds.start.offset;
        if entries.len() != columns
            || (columns == 1 && !source.get(start..bounds.end.offset)?.contains('|'))
        {
            end = source.get(..start)?.trim_end_matches(['\r', '\n']).len();
            if selection.end > end {
                return None;
            }
            break;
        }
        for cell in entries {
            let pos = cell.position()?;
            if pos.start.offset <= selection.start
                && selection.end <= pos.end.offset
                && current.is_none()
            {
                current = Some(cells.len());
            }
            cells.push(cell);
        }
    }
    let target = if let Some(index) = current {
        if forward {
            index + 1
        } else {
            index.saturating_sub(1)
        }
    } else {
        // On the separator line, skip to the adjacent editable row. Never
        // treat a selection spanning cells or multiple lines as a single cell.
        let header_end = table.children.first()?.position()?.end.offset;
        let start = header_end + source.get(header_end..pos.end.offset)?.find('\n')? + 1;
        if selection.start < start || source.get(start..selection.end)?.contains('\n') {
            return None;
        }
        if forward {
            columns
        } else {
            columns.checked_sub(1)?
        }
    };
    if let Some(cell) = cells.get(target) {
        return Some(Step {
            selection: cell_range(source, cell)?,
            insert: None,
        });
    }
    let raw = source.get(pos.start.offset..end)?;
    let indent = &raw[..raw.len() - raw.trim_start_matches(' ').len()];
    let newline = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let row = format!("{newline}{indent}|{}", "  |".repeat(columns));
    let cursor = end + newline.len() + indent.len() + 2;
    Some(Step {
        selection: cursor..cursor,
        insert: Some((end, row)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_preserves_escaped_pipes_and_skips_alignment() {
        let source = "🫖\n\nName | Value\n:--- | ---:\n\\| tea | **🍵**";
        let first = source.find("Name").expect("header");
        let previous = navigate(source, first..first, false).expect("first");
        assert_eq!(&source[previous.selection], "Name");
        let sep = source.find(":---").expect("rule");
        let left = navigate(source, sep..sep, false).expect("before");
        let right = navigate(source, sep..sep, true).expect("after");
        assert_eq!(&source[left.selection], "Value");
        assert_eq!(&source[right.selection.clone()], "\\| tea");
        let last = navigate(source, right.selection, true).expect("last");
        assert_eq!(&source[last.selection], "**🍵**");
    }

    #[test]
    fn compact_empty_cell_accepts_input_between_pipes() {
        let source = "|a|b|c|\n|-|-|-|\n|x||z|";
        let x = source.find('x').expect("x");
        let empty = navigate(source, x..x, true).expect("middle cell");
        assert_eq!(empty.selection, x + 2..x + 2);
        let next = navigate(source, empty.selection, true).expect("last cell");
        assert_eq!(&source[next.selection], "z");
    }

    #[test]
    fn avoid_code_prose_and_selections_across_cells() {
        for source in [
            "a | b",
            "a | b\n- | - | -",
            "```\n| a | b |\n| - | - |\n```",
            "    a | b\n    - | -",
            "> a | b\n> - | -",
        ] {
            let start = source.find('a').expect("text");
            assert_eq!(navigate(source, start..start, true), None);
        }
        let source = "a|b\n-|-";
        assert_eq!(navigate(source, 0..3, true), None);
    }

    #[test]
    fn append_before_prose_without_requiring_a_blank_line() {
        for (table, row) in [
            ("| a | b |\r\n| - | - |", "|  |  |"),
            ("| a | b |\r\n| - | - |\r\n| café | 🍵 |", "|  |  |"),
            ("|a|\r\n|-|\r\n|x|", "|  |"),
        ] {
            let source = format!("{table}\r\nFollowing paragraph");
            let end = table.len();
            let step = navigate(&source, end..end, true).expect("append");
            assert_eq!(step.insert, Some((end, format!("\r\n{row}"))));
            assert_eq!(navigate(&source, end + 3..end + 3, false), None);
        }
    }

    #[test]
    fn append_after_header_only_table_before_other_text() {
        let source = "  | a | b |\r\n  | - | - |\r\n\r\nAfter";
        let start = source.find('b').expect("header");
        let step = navigate(source, start..start, true).expect("append");
        let (end, row) = step.insert.expect("row");
        assert_eq!(&source[end..], "\r\n\r\nAfter");
        assert_eq!(row, "\r\n  |  |  |");
        assert_eq!(&row[..step.selection.start - end], "\r\n  | ");
    }
}
