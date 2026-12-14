//! AI actions are literal instructions for the review dialog. They never run as scripts.
use super::*;
use crate::i18n::tr;

fn presets() -> [(&'static str, &'static str, &'static str); 10] {
    [
        (
            "ai-tighten",
            tr("Tighten"),
            tr(
                "Shorten without changing the facts, speaker or tone. Keep completed work distinct from plans and requests. Preserve negations, dates, amounts, Markdown links, checkboxes and code.",
            ),
        ),
        (
            "ai-tasks",
            tr("Extract Tasks"),
            tr(
                "Extract a Markdown checklist. Keep stated owners and deadlines. Do not invent any.",
            ),
        ),
        (
            "ai-summary",
            tr("Summarize"),
            tr(
                "Summarize the main points. Distinguish decisions from proposals. List only questions left unanswered in the text.",
            ),
        ),
        (
            "ai-dictation",
            tr("Clean Dictation"),
            tr(
                "Fix punctuation and obvious transcription errors. Keep my wording, tone and negations. Respect explicit corrections. Do not guess names, dates or numbers.",
            ),
        ),
        (
            "ai-handoff",
            tr("Find the Handoff"),
            tr(
                "Include only promises someone explicitly made or tasks they agreed to do. Ignore questions, requests, suggestions and tentative plans. If none qualify, return only “No commitments.” For each promise, quote the exact source sentence. Below it list Owner, Task, Recipient and Deadline. Use only details stated in that sentence. Write unknown for each missing field. Ask one follow-up question only if a field is missing.",
            ),
        ),
        (
            "ai-questions",
            tr("Find Unanswered Questions"),
            tr(
                "Read the entire text for answers. Quote only questions that remain unanswered, one per bullet, in the original wording. Skip duplicates. Do not answer them or add new questions. If none remain, say so.",
            ),
        ),
        (
            "ai-notes",
            tr("Organize Rough Notes"),
            tr(
                "Turn these notes into one short Markdown draft with a descriptive title. Put each point in just one section. Use Decisions, Ideas, Next steps and Open questions. Keep tentative ideas under Ideas. Under Next steps, use a checkbox for each agreed task with its stated owner and deadline on that line. Omit empty sections and do not invent details.",
            ),
        ),
        (
            "ai-challenge",
            tr("Challenge This"),
            tr(
                "Identify the main assumption, the strongest objection and what evidence could change the conclusion.",
            ),
        ),
        (
            "ai-think",
            tr("Think It Through"),
            tr(
                "Organize these thoughts into a clear argument. Separate facts, assumptions and open questions.",
            ),
        ),
        (
            "ai-reply",
            tr("Draft a Reply"),
            tr("Write a concise reply. Ask about missing details and make no new commitments."),
        ),
    ]
}

pub fn ai_presets() -> Vec<(&'static str, &'static str)> {
    presets()
        .into_iter()
        .map(|(_, name, text)| (name, text))
        .collect()
}

pub(super) fn builtins() -> impl Iterator<Item = (&'static str, &'static str, &'static str, Step)> {
    presets().into_iter().map(|(id, name, instruction)| {
        (
            id,
            "AI",
            name,
            Step::Assist {
                instruction: instruction.into(),
            },
        )
    })
}

impl Action {
    pub fn instruction(&self) -> Option<&str> {
        match self.steps.as_slice() {
            [Step::Assist { instruction }] => Some(instruction),
            _ => None,
        }
    }

    pub(super) fn validate_instruction(&self, instruction: &str) -> anyhow::Result<()> {
        ensure!(
            self.steps.len() == 1 && !self.archive && self.prompts.is_empty(),
            "AI instructions must stand alone"
        );
        ensure!(
            !instruction.trim().is_empty()
                && instruction.len() <= 4096
                && !instruction.contains('\0'),
            "{}",
            tr("Enter an instruction of up to 4 KiB.")
        );
        Ok(())
    }
}

fn unchanged(path: &Path, expected: &Action) -> anyhow::Result<()> {
    let current = parse(&read_file(path)?)?;
    ensure!(
        expected.instruction().is_some()
            && current.instruction() == expected.instruction()
            && current.name == expected.name
            && current.group == expected.group
            && current.shortcut == expected.shortcut,
        "{}",
        tr("Action changed. Reopen it before saving.")
    );
    Ok(())
}

/// The filename is also the stable key for favorites, shortcuts and action history.
pub fn save_instruction(
    dir: &Path,
    name: &str,
    instruction: &str,
    existing: Option<(&Path, &Action)>,
) -> anyhow::Result<(PathBuf, Action)> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && !name.chars().any(char::is_control),
        "{}",
        tr("Enter an action name.")
    );
    let mut definition = serde_json::json!({
        "name": name,
        "group": existing.map_or("AI", |(_, old)| &old.group),
        "steps": [{"type":"assist", "instruction":instruction}],
    });
    if let Some(shortcut) = existing.and_then(|(_, old)| old.shortcut) {
        definition["shortcut"] = shortcut.into();
    }
    let bytes = serde_json::to_vec_pretty(&definition)?;
    ensure!(bytes.len() <= MAX_BYTES, "action file exceeds 4 MiB");
    let action = parse(&bytes)?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    let path = if let Some((path, old)) = existing {
        ensure!(
            path.parent() == Some(dir)
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|s| valid_name(s) && s.ends_with(".action.json")),
            "expected a saved action"
        );
        unchanged(path, old)?;
        tmp.persist(path)?;
        path.to_path_buf()
    } else {
        let mut id = [0; 16];
        getrandom::fill(&mut id)
            .ok()
            .context("could not generate action ID")?;
        let path = dir.join(format!("ai-{:032x}.action.json", u128::from_le_bytes(id)));
        tmp.persist_noclobber(&path)?;
        path
    };
    Ok((path, action))
}
