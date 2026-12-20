//! In-memory discovery only. The host owns folder access and file selection.
use serde::Serialize;

/// Display metadata. Paths, text and instructions are never interpreted here.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, serde::Deserialize)]
pub struct Card {
    pub title: String,
    pub tags: Vec<String>,
    /// Empty for ordinary Markdown without an OKF header.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub replacement: Option<String>,
}

impl Card {
    /// Only accept a complete header within the host's 8 KiB prefix.
    #[must_use]
    pub fn read(name: &str, prefix: &str) -> Self {
        let bytes = prefix.as_bytes();
        let header = if bytes.len() >= 8192 {
            let head = &bytes[..8192];
            &head[..head.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1)]
        } else {
            bytes
        };
        // Freshness is handled separately by Review, including untyped notes.
        let Ok(Some(meta)) = okf_index::parse(name, header, 0) else {
            return Self::default();
        };
        Self {
            title: meta.title.unwrap_or_default(),
            tags: meta.tags,
            replacement: meta
                .superseded_by
                .as_deref()
                .filter(|_| meta.status == "deprecated")
                .and_then(|target| sibling(name, target)),
            status: meta.status,
        }
    }
}

// A collection grants access to a single directory, not a bundle root.
// Return a lookup key only. Hosts still require an exact, unambiguous listing.
fn sibling(name: &str, target: &str) -> Option<String> {
    let path = target.split('#').next()?;
    let decoded = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    let file = decoded.strip_prefix("./").unwrap_or(&decoded);
    (std::path::Path::new(file)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        && !file.starts_with('.')
        && !file.contains(['/', '\\', ':'])
        && !file.chars().any(char::is_control)
        && !matches!(file, "index.md" | "log.md")
        && file != name)
        .then(|| file.to_owned())
}

/// Disposable directory snapshot, never serialized to the private database.
#[derive(Default)]
pub struct Catalog {
    cards: std::collections::BTreeMap<String, Card>,
    index: okf_index::Index,
    tags: std::sync::OnceLock<Vec<(String, usize)>>,
}

impl PartialEq for Catalog {
    fn eq(&self, other: &Self) -> bool {
        self.cards == other.cards
    }
}
impl Eq for Catalog {}

impl Catalog {
    pub fn insert(&mut self, name: String, card: Card) {
        self.tags.take();
        // Retain every card for browsing history. Index only current notes
        // and ordinary Markdown, including when a file changes status in place.
        if matches!(card.status.as_str(), "" | "stable" | "draft") {
            self.index.insert(&name, &card.title, &card.tags);
        } else {
            self.index.remove(&name);
        }
        self.cards.insert(name, card);
    }
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Card> {
        self.cards.get(name)
    }

    /// Match a text substring together with all #tag filters.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<&str> {
        let mut tags = Vec::new();
        let mut text = Vec::new();
        let mut remaining = query.trim_start();
        while !remaining.is_empty() {
            let (word, rest) = token(remaining);
            if let Some(tag) = word.strip_prefix('#').filter(|tag| !tag.is_empty()) {
                tags.push(decode(tag));
            } else if word != "#" {
                text.push(word);
            }
            remaining = rest.trim_start();
        }
        self.index.search(&text.join(" "), &tags, false)
    }

    /// Count direct assignments on notes matching the completed filters. A slash parent
    /// still finds descendants, even when the parent itself has no count.
    #[must_use]
    pub fn suggestions(&self, query: &str) -> Vec<Suggestion> {
        let tags = self.tags.get_or_init(|| {
            let mut labels: Vec<_> = self
                .index
                .tags()
                .into_iter()
                .map(|(tag, count)| (tag.to_owned(), count))
                .collect();
            labels.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            labels
        });
        let mut pinned = Vec::new();
        let mut tail = query.trim_start();
        while !tail.is_empty() {
            let (word, rest) = token(tail);
            if rest.is_empty() {
                break;
            }
            if let Some(tag) = word.strip_prefix('#') {
                pinned.push(okf_index::fold(&decode(tag)));
            }
            tail = rest.trim_start();
        }
        let prefix = okf_index::fold(&decode(tail.strip_prefix('#').unwrap_or(tail)));
        let base = query.strip_suffix(tail).unwrap_or(query).trim_end();
        let space = if base.is_empty() { "" } else { " " };
        let filtered = (!base.is_empty()).then(|| {
            let mut counts = std::collections::BTreeMap::new();
            for name in self.search(base) {
                if let Some(card) = self.get(name) {
                    // Card::read already deduplicates assignments within each note.
                    for tag in &card.tags {
                        *counts.entry(okf_index::fold(tag)).or_insert(0usize) += 1;
                    }
                }
            }
            counts
        });
        tags.iter()
            .filter_map(|(tag, count)| {
                let key = okf_index::fold(tag);
                if !key.starts_with(&prefix)
                    || pinned.contains(&key)
                    || tag.chars().any(char::is_control)
                {
                    return None;
                }
                let count = match &filtered {
                    Some(counts) => counts.get(&key)?,
                    None => count,
                };
                let encoded = if tag.contains(char::is_whitespace) || tag.starts_with('"') {
                    serde_json::to_string(tag).ok()?
                } else {
                    tag.clone()
                };
                Some(Suggestion {
                    tag: tag.clone(),
                    count: *count,
                    query: format!("{base}{space}#{encoded} "),
                })
            })
            .take(5)
            .collect()
    }
}

#[derive(Debug, Serialize)]
pub struct Suggestion {
    pub tag: String,
    pub count: usize,
    pub query: String,
}

fn decode(tag: &str) -> String {
    if let Some(part) = tag.strip_prefix('"') {
        return serde_json::from_str(tag).unwrap_or_else(|_| part.to_owned());
    }
    tag.to_owned()
}

// A quoted hashtag can contain spaces and escaped quotes. Other words
// retain the existing plain-text syntax.
fn token(input: &str) -> (&str, &str) {
    if let Some(quoted) = input.strip_prefix("#\"") {
        let mut escaped = false;
        for (offset, ch) in quoted.char_indices() {
            if !escaped && ch == '"' {
                return input.split_at(3 + offset);
            }
            escaped = !escaped && ch == '\\';
        }
        return (input, "");
    }
    input.split_at(input.find(char::is_whitespace).unwrap_or(input.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinning_a_suggestion_preserves_text_and_other_filters() {
        let mut catalog = Catalog::default();
        for (file, labels) in [
            ("a.md", "[Work/Plan, team, TEAM, 'One Two']"),
            ("b.md", "[Team]"),
        ] {
            catalog.insert(
                file.into(),
                Card::read(
                    file,
                    &format!("---\ntype: Note\ntitle: Pilot\ntags: {labels}\n---\n"),
                ),
            );
        }
        let first = &catalog.suggestions("")[0];
        assert_eq!((first.tag.as_str(), first.count), ("team", 2));
        assert_eq!(catalog.suggestions("#work #te")[0].count, 1);
        assert!(catalog.suggestions("#missing ").is_empty());
        let next = &catalog.suggestions("pilot #team #wo")[0];
        assert_eq!(next.query, "pilot #team #Work/Plan ");
        assert_eq!(catalog.search(&next.query), ["a.md"]);
        let more = &catalog.suggestions(&next.query)[0];
        assert_eq!(more.query, "pilot #team #Work/Plan #\"One Two\" ");
        assert_eq!(catalog.search(&more.query), ["a.md"]);
        assert!(catalog.suggestions(&more.query).is_empty());
        assert_eq!(catalog.suggestions("TE")[0].query, "#team ");
        catalog.insert("b.md".into(), Card::default());
        assert_eq!(catalog.suggestions("#te")[0].count, 1);
    }

    #[test]
    fn numeric_tags_keep_their_spelling_and_reserved_names_are_exact() {
        let header = "---\ntype: Note\ntags: [1.10, 1.1]\n---\n";
        assert_eq!(Card::read("index.md", header), Card::default());
        assert_eq!(Card::read("Log.md", header).tags, ["1.10", "1.1"]);
    }

    #[test]
    fn history_stays_browsable_but_does_not_count_toward_current_search() {
        let mut catalog = Catalog::default();
        for (name, status) in [
            ("a.md", ""),
            ("b.md", "status: draft"),
            ("c.md", "status: stable"),
            ("d.md", "status: deprecated"),
            ("e.md", "status: pending"),
        ] {
            let header = format!("---\ntype: Note\ntags: [seed]\n{status}\n---\n");
            catalog.insert(name.into(), Card::read(name, &header));
        }
        assert_eq!(catalog.search("#seed"), ["a.md", "b.md", "c.md"]);
        assert_eq!(catalog.suggestions("")[0].count, 3);
        assert_eq!(catalog.get("a.md").expect("default").status, "stable");
        assert_eq!(catalog.get("e.md").expect("unknown").status, "pending");
        let old = Card::read(
            "b.md",
            "---\ntype: Note\nstatus: deprecated\nsuperseded_by: ./new%20file.md#event\n---",
        );
        assert_eq!(old.replacement.as_deref(), Some("new file.md"));
        catalog.insert("b.md".into(), old);
        assert!(catalog.search("b.md").is_empty());
        assert_eq!(catalog.suggestions("")[0].count, 2);
        for unsafe_link in [
            "b.md",
            "/x.md",
            "../x.md",
            "x%2Fy.md",
            "%5cx.md",
            "https://x.md",
            ".hidden.md",
            "index.md",
            "a%00.md",
        ] {
            assert!(super::sibling("b.md", unsafe_link).is_none());
        }
    }

    #[test]
    fn filters_only_complete_metadata() {
        let name = "file.md";
        let card = Card::read(
            name,
            "---\ntype: Note\ntitle: Straße\ntags: [Work/Plan, team]\n---\nsecret",
        );
        let mut catalog = Catalog::default();
        catalog.insert(name.into(), card);
        assert_eq!(catalog.search("STRASSE #work #Team"), [name]);
        assert!(catalog.search("#wor").is_empty());
        assert!(catalog.search("secret").is_empty());
        for prefix in [
            "plain",
            "---\ntags: [a]\n---",
            "---\ntype: Note\ntitle: hidden",
            "---\ntype: Note\ntags: [\n---",
        ] {
            let empty = Card::read(name, prefix);
            assert_eq!(empty, Card::default());
            catalog.insert(name.into(), empty);
            assert_eq!(catalog.search("file"), [name]);
            assert!(catalog.search("#work").is_empty());
        }
        let huge = format!("---\ntype: Note\ntitle: {}\n---", "x".repeat(8192));
        assert_eq!(Card::read(name, &huge), Card::default());
    }
}
