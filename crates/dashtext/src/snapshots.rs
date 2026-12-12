//! The optional user timer operates only on snapshots in its private directory.
use std::fs;
use std::path::Path;

use anyhow::Context as _;
use dashtext_core::Store;

use crate::paths::Paths;

pub fn run(paths: &Paths, keep: u16) -> anyhow::Result<()> {
    let library = paths.library();
    let dir = library
        .parent()
        .context("library directory")?
        .join("backups");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    if !dir.exists() {
        builder.create(&dir)?;
    }
    anyhow::ensure!(
        dir.symlink_metadata()?.is_dir(),
        "expected a private backups directory"
    );
    let target = dir.join(
        chrono::Utc::now()
            .format("auto-%Y%m%dT%H%M%S%9fZ.db")
            .to_string(),
    );
    let report = Store::backup_library(&library, &target)?;
    println!("Saved {report} to {}", target.display());
    prune(&dir, keep)?;
    Ok(())
}

fn prune(dir: &Path, keep: u16) -> anyhow::Result<()> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry.file_name().to_str().is_some_and(|name| {
                chrono::NaiveDateTime::parse_from_str(name, "auto-%Y%m%dT%H%M%S%9fZ.db")
                    .is_ok_and(|date| date.format("auto-%Y%m%dT%H%M%S%9fZ.db").to_string() == name)
            })
        {
            files.push(entry.path());
        }
    }
    files.sort();
    for path in files.iter().rev().skip(usize::from(keep)) {
        fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_rotates_snapshots_after_success() {
        let dir = tempfile::tempdir().expect("dir");
        let paths = Paths::in_dir(dir.path());
        let store = Store::open(&paths.library()).expect("store");
        store
            .create_draft("one", dashtext_core::Folder::Inbox, false)
            .expect("write");
        run(&paths, 1).expect("first");
        let backups = dir.path().join("backups");
        fs::write(backups.join("auto-personal.db"), "personal").expect("unrelated");
        run(&paths, 1).expect("next");
        assert_eq!(fs::read_dir(&backups).expect("backups").count(), 2);
        drop(store);
        fs::remove_file(paths.library()).expect("simulate missing source");
        assert!(run(&paths, 1).is_err());
        assert_eq!(fs::read_dir(&backups).expect("backups").count(), 2);
        assert!(backups.join("auto-personal.db").exists());
    }
}
