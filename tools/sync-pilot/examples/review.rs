//! Run with `cargo run --example review` in tools/sync-pilot.
//! Two in-memory copies only. No files, network or live drafts.
use std::io::BufRead;
use std::io::Write;
use std::io::{
    self,
};

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use automerge::AutoCommit;
use automerge::ChangeHash;
use automerge::ObjType;
use automerge::ROOT;
use automerge::ReadDoc;
use automerge::transaction::Transactable;

// Match the pilot's causal position markers. A decision supersedes the
// positions on screen without replacing the body or rewriting its history.
fn mark(doc: &mut AutoCommit, trashed: bool) -> Result<()> {
    let position = doc.put_object(ROOT, "position", ObjType::Map)?;
    doc.put(position, "trashed", trashed)?;
    doc.commit().context("expected a position change")?;
    Ok(())
}

fn sample() -> Result<(AutoCommit, AutoCommit)> {
    let mut laptop = AutoCommit::new();
    let body = laptop.put_object(ROOT, "body", ObjType::Text)?;
    laptop.update_text(&body, "Café")?;
    laptop.put_object(ROOT, "tags", ObjType::Map)?;
    mark(&mut laptop, false)?;

    let mut desktop = laptop.fork();
    mark(&mut laptop, true)?;
    desktop.update_text(&body, "Café tomorrow at 10")?;
    mark(&mut desktop, false)?;
    Ok((laptop, desktop))
}

struct Review {
    heads: Vec<ChangeHash>,
    text: String,
}

impl Review {
    fn open(doc: &mut AutoCommit) -> Result<Self> {
        ensure!(
            doc.get_missing_deps(&[]).is_empty(),
            "Waiting for more changes"
        );
        let mut live = false;
        let mut trash = false;
        for (_, position) in doc.get_all(ROOT, "position")? {
            let (value, _) = doc.get(position, "trashed")?.context("missing position")?;
            if value.as_bool().context("invalid position")? {
                trash = true;
            } else {
                live = true;
            }
        }
        ensure!(live && trash, "No Trash conflict to review");
        let (_, body) = doc.get(ROOT, "body")?.context("missing draft text")?;
        Ok(Self {
            heads: doc.get_heads(),
            text: doc.text(body)?,
        })
    }

    fn decide(&self, doc: &mut AutoCommit, trashed: bool) -> Result<()> {
        ensure!(
            self.heads == doc.get_heads() && doc.get_missing_deps(&[]).is_empty(),
            "The draft changed. Review it again."
        );
        mark(doc, trashed)
    }
}

fn review(doc: &mut AutoCommit, mut input: impl BufRead, mut output: impl Write) -> Result<()> {
    let pending = Review::open(doc)?;
    writeln!(
        output,
        "One device moved this draft to Trash while another edited it."
    )?;
    writeln!(output, "\n{}\n", pending.text)?;
    writeln!(output, "Both choices keep the edited text and history.")?;
    loop {
        write!(
            output,
            "[R]estore to Inbox   Keep in [T]rash   [C]ancel   › "
        )?;
        output.flush()?;
        let mut line = String::new();
        input.read_line(&mut line)?;
        let trashed = match line.trim().to_ascii_lowercase().as_str() {
            "r" => false,
            "t" => true,
            "" | "c" | "\x1b" => {
                writeln!(output, "No change. Review still needed.")?;
                return Ok(());
            }
            _ => {
                writeln!(output, "Press R, T or C, then Enter.")?;
                continue;
            }
        };
        pending.decide(doc, trashed)?;
        let location = if trashed { "Trash" } else { "Inbox" };
        writeln!(output, "Draft saved in {location} in this simulation.")?;
        return Ok(());
    }
}

fn main() -> Result<()> {
    let (mut laptop, mut desktop) = sample()?;
    laptop.merge(&mut desktop)?;
    println!("Dashtext sync demo · Temporary draft");
    review(&mut laptop, io::stdin().lock(), io::stdout().lock())?;
    desktop.merge(&mut laptop)?;
    ensure!(desktop.get_heads() == laptop.get_heads(), "Peers diverged");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_choice_survives_replay_and_preserves_both_versions() -> Result<()> {
        for (input, expected) in [("r\n", false), ("T\n", true)] {
            let (mut laptop, mut desktop) = sample()?;
            let deletion = laptop.get_heads();
            let edit = desktop.get_heads();
            laptop.merge(&mut desktop)?;
            let replay = laptop.get_changes(&[]);
            let mut output = Vec::new();
            review(&mut laptop, input.as_bytes(), &mut output)?;
            assert!(String::from_utf8(output)?.contains("Café tomorrow at 10"));
            desktop.merge(&mut laptop)?;
            desktop.apply_changes(replay)?;
            assert_eq!(desktop.get_heads(), laptop.get_heads());
            let doc = AutoCommit::load(&desktop.save())?;
            let positions = doc.get_all(ROOT, "position")?;
            assert_eq!(positions.len(), 1);
            let (value, _) = doc.get(&positions[0].1, "trashed")?.unwrap();
            assert_eq!(value.as_bool(), Some(expected));
            let (_, body) = doc.get(ROOT, "body")?.unwrap();
            assert_eq!(doc.text(&body)?, "Café tomorrow at 10");
            assert_eq!(doc.text_at(&body, &deletion)?, "Café");
            assert_eq!(doc.text_at(&body, &edit)?, "Café tomorrow at 10");
            assert!(Review::open(&mut desktop).is_err());
        }
        Ok(())
    }

    #[test]
    fn cancel_blank_eof_and_invalid_input_never_commit() -> Result<()> {
        let (mut a, mut b) = sample()?;
        a.merge(&mut b)?;
        let heads = a.get_heads();
        for input in ["c\n", "\n", "", "\x1b\n", "wrong\nC\n"] {
            review(&mut a, input.as_bytes(), io::sink())?;
            assert_eq!(Review::open(&mut a)?.heads, heads);
        }
        Ok(())
    }

    #[test]
    fn opposite_offline_decisions_require_another_review() -> Result<()> {
        let (mut a, mut b) = sample()?;
        a.merge(&mut b)?;
        b.merge(&mut a)?;
        review(&mut a, &b"R\n"[..], io::sink())?;
        review(&mut b, &b"T\n"[..], io::sink())?;
        a.merge(&mut b)?;
        b.merge(&mut a)?;
        assert_eq!(Review::open(&mut a)?.heads, Review::open(&mut b)?.heads);
        review(&mut a, &b"T\n"[..], io::sink())?;
        b.merge(&mut a)?;
        assert_eq!(a.get_heads(), b.get_heads());
        assert_eq!(b.get_all(ROOT, "position")?.len(), 1);
        Ok(())
    }

    #[test]
    fn an_outdated_prompt_cannot_override_a_newer_decision() -> Result<()> {
        let (mut a, mut b) = sample()?;
        a.merge(&mut b)?;
        let stale = Review::open(&mut a)?;
        b.merge(&mut a)?;
        review(&mut b, &b"R\n"[..], io::sink())?;
        a.merge(&mut b)?;
        assert!(stale.decide(&mut a, true).is_err());
        assert_eq!(a.get_heads(), b.get_heads());
        Ok(())
    }
}
