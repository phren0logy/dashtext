use std::cmp::Ordering;

use serde::Deserialize;
use serde::Serialize;

use crate::draft::Draft;
use crate::draft::Folder;

/// A view onto the draft library, mirroring the list tabs in Drafts.
///
/// Folders hold drafts; `Flagged` and `All` are views across folders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Inbox,
    /// Flagged drafts outside the trash.
    Flagged,
    Archive,
    /// Every draft outside the trash.
    All,
    Trash,
}

impl Scope {
    pub const ALL: [Self; 5] = [
        Self::Inbox,
        Self::Flagged,
        Self::Archive,
        Self::All,
        Self::Trash,
    ];

    #[must_use]
    pub fn contains(self, draft: &Draft) -> bool {
        match self {
            Self::Inbox => draft.folder() == Folder::Inbox,
            Self::Flagged => draft.is_flagged() && draft.folder() != Folder::Trash,
            Self::Archive => draft.folder() == Folder::Archive,
            Self::All => draft.folder() != Folder::Trash,
            Self::Trash => draft.folder() == Folder::Trash,
        }
    }
}

/// Which timestamp orders a draft list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortKey {
    Created,
    #[default]
    Modified,
    Accessed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Ascending,
    #[default]
    Descending,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sort {
    pub key: SortKey,
    pub direction: SortDirection,
}

impl Sort {
    /// Orders two drafts the way [`crate::Store::drafts`] does.
    #[must_use]
    pub fn compare(self, a: &Draft, b: &Draft) -> Ordering {
        let key = |draft: &Draft| match self.key {
            SortKey::Created => draft.created_at,
            SortKey::Modified => draft.modified_at,
            SortKey::Accessed => draft.accessed_at,
        };
        let ascending = key(a).cmp(&key(b)).then_with(|| a.id().cmp(&b.id()));
        match self.direction {
            SortDirection::Ascending => ascending,
            SortDirection::Descending => ascending.reverse(),
        }
    }

    /// The SQL `ORDER BY` clause for this sort. Built only from fixed
    /// fragments, never from user input.
    pub(crate) fn order_by(self) -> &'static str {
        match (self.key, self.direction) {
            (SortKey::Created, SortDirection::Ascending) => "created_at ASC, id ASC",
            (SortKey::Created, SortDirection::Descending) => "created_at DESC, id DESC",
            (SortKey::Modified, SortDirection::Ascending) => "modified_at ASC, id ASC",
            (SortKey::Modified, SortDirection::Descending) => "modified_at DESC, id DESC",
            (SortKey::Accessed, SortDirection::Ascending) => "accessed_at ASC, id ASC",
            (SortKey::Accessed, SortDirection::Descending) => "accessed_at DESC, id DESC",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TagFilter {
    Any,
    Named(String),
}

impl TagFilter {
    fn matches(&self, draft: &Draft) -> bool {
        match self {
            Self::Any => !draft.tags().is_empty(),
            Self::Named(tag) => draft.has_tag(tag),
        }
    }
}

/// A parsed search string.
///
/// Words must all appear in the draft, `"quoted phrases"` must appear
/// verbatim, and a leading `-` excludes drafts containing the term. Matching
/// ignores case. Use `is:tagged` or `is:untagged` to filter by the presence
/// of local tags. Quote either operator to find it in the text instead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    include: Vec<String>,
    exclude: Vec<String>,
    tags: Vec<(TagFilter, bool)>,
    sources: Vec<(String, bool)>,
}

impl SearchQuery {
    #[must_use]
    pub fn parse(input: &str) -> Self {
        Self::parse_filter(input).0
    }

    /// Save a workspace filter and the search within it as one editable query.
    /// An unfinished phrase in the first filter must not swallow the second.
    #[must_use]
    pub fn combine(filter: &str, search: &str) -> String {
        match (filter.trim(), search.trim()) {
            ("", term) | (term, "") => term.to_owned(),
            (base, extra) => {
                let close = if Self::parse_filter(base).1 { "\"" } else { "" };
                format!("{base}{close} {extra}")
            }
        }
    }

    fn parse_filter(input: &str) -> (Self, bool) {
        let mut open_phrase = false;
        let mut query = Self::default();
        let mut chars = input.chars().peekable();

        loop {
            while chars.next_if(|c| c.is_whitespace()).is_some() {}
            let Some(&first) = chars.peek() else {
                break;
            };

            let negated = first == '-';
            if negated {
                chars.next();
            }

            let mut term = String::new();
            let quoted = chars.next_if_eq(&'"').is_some();
            if quoted {
                open_phrase = true;
                for c in chars.by_ref() {
                    if c == '"' {
                        open_phrase = false;
                        break;
                    }
                    term.push(c);
                }
            } else {
                while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
                    term.push(c);
                }
            }

            let term = term.trim().to_lowercase();
            if term.is_empty() {
                continue;
            }
            if !quoted && term == "is:tagged" {
                query.tags.push((TagFilter::Any, negated));
            } else if !quoted && term == "is:untagged" {
                query.tags.push((TagFilter::Any, !negated));
            } else if let Some(tag) = term.strip_prefix("tag:").filter(|tag| !tag.is_empty()) {
                query.tags.push((TagFilter::Named(tag.to_owned()), negated));
            } else if let Some(source) = term.strip_prefix("source:").filter(|s| !s.is_empty()) {
                query.sources.push((source.into(), negated));
            } else if negated {
                query.exclude.push(term);
            } else {
                query.include.push(term);
            }
        }

        (query, open_phrase)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.include.is_empty()
            && self.exclude.is_empty()
            && self.tags.is_empty()
            && self.sources.is_empty()
    }

    /// True only when every possible match also satisfied the previous query.
    /// Compare parsed terms because completing an operator or extending a
    /// negative term can bring previously hidden rows back.
    #[must_use]
    pub fn narrows(&self, previous: &Self) -> bool {
        self.tags.starts_with(&previous.tags)
            && self.sources.starts_with(&previous.sources)
            && self.exclude.starts_with(&previous.exclude)
            && self.include.len() >= previous.include.len()
            && self
                .include
                .iter()
                .zip(&previous.include)
                .all(|(new, old)| new.starts_with(old))
    }

    #[must_use]
    pub fn matches_draft(&self, draft: &Draft, lowercase: &str) -> bool {
        self.tags
            .iter()
            .all(|(tag, negated)| tag.matches(draft) != *negated)
            && self.sources.iter().all(|(label, negated)| {
                draft.source().is_some_and(|s| s.to_lowercase() == *label) != *negated
            })
            && self.matches_lowercase(lowercase)
    }

    #[cfg(test)]
    fn matches(&self, text: &str) -> bool {
        self.is_empty() || self.matches_lowercase(&text.to_lowercase())
    }

    /// Whether lowercased `text` matches. Callers fold case once and reuse
    /// the result across searches.
    #[must_use]
    fn matches_lowercase(&self, text: &str) -> bool {
        self.include.iter().all(|term| text.contains(term.as_str()))
            && !self.exclude.iter().any(|term| text.contains(term.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_matches_everything() {
        let query = SearchQuery::parse("   ");
        assert!(query.is_empty());
        assert!(query.matches("anything"));
    }

    #[test]
    fn words_must_all_match_ignoring_case() {
        let query = SearchQuery::parse("Milk eggs");
        assert!(query.matches("buy eggs and MILK"));
        assert!(!query.matches("buy milk"));
    }

    #[test]
    fn phrases_match_verbatim() {
        let query = SearchQuery::parse("\"call mom\"");
        assert!(query.matches("remember to call mom"));
        assert!(!query.matches("mom will call"));
    }

    #[test]
    fn minus_excludes_terms_and_phrases() {
        let query = SearchQuery::parse("todo -done -\"on hold\"");
        assert!(query.matches("todo: write docs"));
        assert!(!query.matches("todo: done"));
        assert!(!query.matches("todo: on hold"));
    }

    #[test]
    fn saved_search_preserves_quoted_boundaries() {
        assert_eq!(
            SearchQuery::combine(r#""buy milk"#, "is:untagged"),
            r#""buy milk" is:untagged"#
        );
        assert_eq!(
            SearchQuery::combine(r#"12" wide"#, "tag:home"),
            r#"12" wide tag:home"#
        );
    }

    #[test]
    fn unterminated_phrase_runs_to_end() {
        assert_eq!(
            SearchQuery::parse("\"open ended"),
            SearchQuery {
                tags: vec![],
                sources: vec![],
                include: vec!["open ended".into()],
                exclude: vec![],
            }
        );
    }

    #[test]
    fn lone_minus_is_ignored() {
        assert!(SearchQuery::parse("- ").is_empty());
    }
}
