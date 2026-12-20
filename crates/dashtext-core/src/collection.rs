//! In-memory discovery only. The host owns folder access and file selection.
use serde::Serialize;

/// Display metadata. Paths, text and instructions are never interpreted here.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, serde::Deserialize)]
pub struct Card {
    pub title: String,
    pub tags: Vec<String>,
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
        }
    }
}

/// Disposable directory snapshot, never serialized to the private database.
#[derive(Default)]
pub struct Catalog {
    cards: std::collections::BTreeMap<String, Card>,
    index: okf_index::Index,
}

impl PartialEq for Catalog {
    fn eq(&self, other: &Self) -> bool {
        self.cards == other.cards
    }
}
impl Eq for Catalog {}

impl Catalog {
    pub fn insert(&mut self, name: String, card: Card) {
        self.index.insert(&name, &card.title, &card.tags);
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
        for word in query.split_whitespace() {
            if let Some(tag) = word.strip_prefix('#').filter(|tag| !tag.is_empty()) {
                tags.push(tag.to_owned());
            } else {
                text.push(word);
            }
        }
        self.index.search(&text.join(" "), &tags, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_tags_keep_their_spelling_and_reserved_names_are_exact() {
        let header = "---\ntype: Note\ntags: [1.10, 1.1]\n---\n";
        assert_eq!(Card::read("index.md", header), Card::default());
        assert_eq!(Card::read("Log.md", header).tags, ["1.10", "1.1"]);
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
