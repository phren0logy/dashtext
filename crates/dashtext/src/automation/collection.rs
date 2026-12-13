//! Portable sets of JSON definitions. Never copy or run executable files.
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::io::Read as _;

use serde::Serialize;

use super::*;

const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_ACTIONS: usize = 128;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    version: u8,
    actions: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    definition: serde_json::Value,
}

pub fn read_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "expected a regular file"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "action file exceeds 4 MiB");
    Ok(bytes)
}

impl Collection {
    pub fn read(path: &Path) -> anyhow::Result<Self> {
        let collection: Self = serde_json::from_slice(&read_file(path)?)?;
        ensure!(collection.version == 1, "unsupported collection version");
        ensure!(
            (1..=MAX_ACTIONS).contains(&collection.len()),
            "expected 1–128 actions"
        );
        let mut actions = BTreeMap::new();
        for entry in &collection.actions {
            ensure!(valid_name(&entry.name), "invalid action filename");
            let action = parse(&serde_json::to_vec(&entry.definition)?)?;
            ensure!(
                actions.insert(entry.name.as_str(), action).is_none(),
                "duplicate action filename"
            );
        }
        // Resolve only within this file, never against local actions on the recipient's machine.
        for action in actions.values() {
            action.clone().expand(&mut |name| {
                actions
                    .get(name)
                    .cloned()
                    .context("missing action in collection")
            })?;
        }
        Ok(collection)
    }

    pub fn from_dir(dir: &Path, group: Option<&str>) -> anyhow::Result<Self> {
        let mut files = BTreeMap::new();
        let mut chosen = HashSet::new();
        let mut size = 0;
        for name in definitions(dir)? {
            let bytes = read_file(&dir.join(format!("{name}.action.json")))?;
            size += bytes.len();
            ensure!(size <= MAX_BYTES, "installed definitions exceed 4 MiB");
            let action = parse(&bytes).with_context(|| format!("invalid action {name}"))?;
            files.insert(name, (action, bytes));
        }
        for (name, (action, _)) in &files {
            if group.is_none_or(|g| g == action.group) {
                chosen.insert(name.clone());
                action.clone().expand(&mut |key| {
                    chosen.insert(key.to_owned());
                    files
                        .get(key)
                        .map(|(a, _)| a.clone())
                        .context("missing action")
                })?;
            }
        }
        ensure!(
            (1..=MAX_ACTIONS).contains(&chosen.len()),
            "expected 1–128 matching actions"
        );
        let mut actions = Vec::new();
        for (name, (_, bytes)) in files {
            if chosen.contains(&name) {
                actions.push(Entry {
                    name,
                    definition: serde_json::from_slice(&bytes)?,
                });
            }
        }
        Ok(Self {
            version: 1,
            actions,
        })
    }

    pub fn len(&self) -> usize {
        self.actions.len()
    }

    pub fn names(&self) -> String {
        self.actions
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(bytes.len() <= MAX_BYTES, "collection exceeds 4 MiB");
        write_new(path, &bytes)
    }

    pub fn install(&self, dir: &Path) -> anyhow::Result<()> {
        fs::create_dir_all(dir)?;
        let staging = tempfile::tempdir_in(dir)?;
        let mut pending = Vec::new();
        for entry in &self.actions {
            let name = format!("{}.action.json", entry.name);
            let target = dir.join(&name);
            ensure!(!target.try_exists()?, "already installed: {name}");
            let source = staging.path().join(name);
            write_new(&source, &serde_json::to_vec_pretty(&entry.definition)?)?;
            pending.push((source, target));
        }
        let mut installed = Vec::new();
        for (source, target) in pending {
            if let Err(err) = fs::hard_link(source, &target) {
                for path in installed {
                    _ = fs::remove_file(path);
                }
                return Err(err.into());
            }
            installed.push(target);
        }
        Ok(())
    }
}
