//! Resolve references once, before collecting input, previewing or running any step.
use super::*;

impl Action {
    pub fn resolve(self, dir: &Path) -> anyhow::Result<Self> {
        self.expand(&mut |name| {
            let path = dir.join(format!("{name}.action.json"));
            let bytes = read_file(&path)?;
            parse(&bytes)
        })
    }

    pub(super) fn expand(
        mut self,
        load: &mut impl FnMut(&str) -> anyhow::Result<Self>,
    ) -> anyhow::Result<Self> {
        let mut stack = Vec::new();
        let mut budget = 64;
        let steps = std::mem::take(&mut self.steps);
        self.add_steps(steps, load, &mut stack, &mut budget)?;
        self.validate_destination()?;
        Ok(self)
    }

    fn add_steps(
        &mut self,
        steps: Vec<Step>,
        load: &mut impl FnMut(&str) -> anyhow::Result<Self>,
        stack: &mut Vec<String>,
        budget: &mut usize,
    ) -> anyhow::Result<()> {
        for step in steps {
            ensure!(*budget > 0, "action chain exceeds 64 steps");
            *budget -= 1;
            if let Step::Include { action } = step {
                ensure!(
                    !stack.contains(&action),
                    "circular action reference to {action}"
                );
                ensure!(stack.len() < 8, "more than 8 nested actions");
                let child = load(&action).with_context(|| format!("could not include {action}"))?;
                ensure!(
                    child.instruction().is_none(),
                    "AI instructions cannot be included"
                );
                for prompt in child.prompts {
                    if let Some(prior) = self.prompts.iter().find(|p| p.key == prompt.key) {
                        ensure!(prior == &prompt, "conflicting prompt {}", prompt.key);
                    } else {
                        ensure!(self.prompts.len() < 8, "too many prompts");
                        self.prompts.push(prompt);
                    }
                }
                self.archive |= child.archive;
                stack.push(action);
                self.add_steps(child.steps, load, stack, budget)?;
                stack.pop();
            } else {
                self.steps.push(step);
            }
        }
        Ok(())
    }

    pub fn destination(&self) -> Option<bool> {
        self.steps.iter().find_map(|step| {
            if let Step::AppendDraft { prepend, .. } = step {
                Some(*prepend)
            } else {
                None
            }
        })
    }

    pub(super) fn validate_destination(&self) -> anyhow::Result<()> {
        if self.destination().is_some() {
            ensure!(
                !self.archive
                    && !self.steps.iter().any(|s| matches!(
                        s,
                        Step::Replace { .. }
                            | Step::ReplaceSelection { .. }
                            | Step::Transform { .. }
                    )),
                "an action writing to another draft cannot also replace or archive its source"
            );
            ensure!(
                self.steps
                    .iter()
                    .position(|s| matches!(s, Step::AppendDraft { .. }))
                    == self.steps.len().checked_sub(1),
                "append_draft must be the last step"
            );
        }
        Ok(())
    }
}
