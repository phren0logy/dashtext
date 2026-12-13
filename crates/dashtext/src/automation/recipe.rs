//! The visual editor recognizes only a losslessly editable subset of action JSON.
use super::*;
use crate::i18n::tr;

pub const FILTERS: [(&str, &str); 9] = [
    ("trim", "Trim"),
    ("uppercase", "Uppercase"),
    ("lowercase", "Lowercase"),
    ("sort_lines", "Sort Lines"),
    ("unique_lines", "Remove Duplicate Lines"),
    ("toggle_tasks", "Toggle Checklist"),
    ("markdown_quote", "Quote"),
    ("markdown_bullets", "Bullets"),
    ("markdown_tasks", "Checklist"),
];
pub const LIMIT: usize = 12;

fn expression(steps: &[usize], source: &str) -> String {
    let mut text = format!("[[{source}");
    for &step in steps {
        text.push('|');
        text.push_str(FILTERS[step].0);
    }
    text.push_str("]]");
    text
}

pub fn sample(steps: &[usize], input: &str) -> anyhow::Result<String> {
    template::expand(&expression(steps, "result"), None, input, &[])
}

impl Action {
    pub fn filters(&self) -> Option<Vec<usize>> {
        let [Step::ReplaceSelection { text }] = self.steps.as_slice() else {
            return None;
        };
        if self.archive || !self.prompts.is_empty() || self.shortcut.is_some() {
            return None;
        }
        let body = text
            .strip_prefix("[[selected_or_draft|")?
            .strip_suffix("]]")?;
        let steps = body
            .split('|')
            .take(LIMIT + 1)
            .map(|key| FILTERS.iter().position(|(k, _)| *k == key))
            .collect::<Option<Vec<_>>>()?;
        (steps.len() <= LIMIT).then_some(steps)
    }
}

pub struct Recipe {
    pub name: String,
    pub group: String,
    pub steps: Vec<usize>,
    original: Option<(PathBuf, Vec<u8>)>,
}

impl Recipe {
    pub fn new() -> Self {
        Self {
            name: String::new(),
            group: tr("Personal").into(),
            steps: vec![],
            original: None,
        }
    }

    pub fn open(path: PathBuf) -> anyhow::Result<Self> {
        let bytes = read_file(&path)?;
        let action = parse(&bytes)?;
        let steps = action
            .filters()
            .context(tr("This action requires the JSON editor."))?;
        Ok(Self {
            name: action.name,
            group: action.group,
            steps,
            original: Some((path, bytes)),
        })
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        let name = self.name.trim();
        ensure!(
            !name.is_empty() && !name.chars().any(char::is_control),
            "{}",
            tr("Enter an action name.")
        );
        ensure!(
            !self.steps.is_empty() && self.steps.len() <= LIMIT,
            "{}",
            tr("Add a step.")
        );
        let bytes = serde_json::to_vec_pretty(&serde_json::json!({
            "name":name,"group":self.group.trim(),
            "steps":[{"type":"replace_selection","text":expression(&self.steps,"selected_or_draft")}]
        }))?;
        ensure!(bytes.len() <= MAX_BYTES, "action file exceeds 4 MiB");
        parse(&bytes)?;
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if let Some((path, original)) = &self.original {
            ensure!(
                read_file(path)? == *original,
                "{}",
                tr("Action changed. Reopen it before saving.")
            );
            tmp.persist(path)?;
        } else {
            ensure!(
                valid_name(name) && !name.contains(['\\', ':', '*', '?', '"', '<', '>', '|']),
                "{}",
                tr("Choose a filename without special characters.")
            );
            let path = dir.join(format!("{name}.action.json"));
            tmp.persist_noclobber(path).map_err(|e| {
                if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                    anyhow::anyhow!("{}", tr("An action with that name already exists."))
                } else {
                    e.error.into()
                }
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_saves_an_ordinary_action_and_refuses_stale_or_advanced_files() {
        let dir = tempfile::tempdir().expect("dir");
        let mut recipe = Recipe::new();
        recipe.name = "Clean list".into();
        assert!(recipe.save(dir.path()).is_err());
        recipe.steps = vec![2, 4, 3];
        assert_eq!(sample(&recipe.steps, "Z\na\nA").expect("preview"), "a\nz");
        recipe.save(dir.path()).expect("save");
        assert!(recipe.save(dir.path()).is_err());
        let path = dir.path().join("Clean list.action.json");
        let mut edited = Recipe::open(path.clone()).expect("reopen");
        assert_eq!(edited.steps, recipe.steps);
        edited.name = "New display name".into();
        edited.save(dir.path()).expect("update");
        assert_eq!(Recipe::open(path.clone()).expect("read").name, edited.name);
        let advanced = br#"{"name":"Custom","steps":[{"type":"copy"}]}"#;
        fs::write(&path, advanced).expect("external edit");
        assert!(edited.save(dir.path()).is_err());
        assert!(Recipe::open(path.clone()).is_err());
        assert_eq!(fs::read(path).expect("intact"), advanced);
    }
}
