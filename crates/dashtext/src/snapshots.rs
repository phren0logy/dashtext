//! The desktop and optional user timer share verified automatic snapshots.
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;
use chrono::Local;
use chrono::NaiveDateTime;
use chrono::Utc;
use dashtext_core::Store;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Global;

use crate::paths::Paths;

const FORMAT: &str = "auto-%Y%m%dT%H%M%S%9fZ.db";

struct Worker {
    failed: bool,
}

impl Global for Worker {}

pub fn init(paths: Paths, cx: &mut App) {
    cx.set_global(Worker { failed: false });
    cx.spawn(async move |cx| {
        loop {
            if cx.update(|cx| !crate::preferences::Preferences::current(cx).disable_backups) {
                let target = paths.clone();
                let result = cx.background_spawn(async move { daily(&target) }).await;
                if let Err(error) = &result {
                    log::warn!("Daily backup failed: {error:#}");
                }
                cx.update(|cx| cx.global_mut::<Worker>().failed = result.is_err());
            }
            cx.background_executor()
                .timer(Duration::from_hours(1))
                .await;
        }
    })
    .detach();
}

pub fn available(paths: &Paths) -> anyhow::Result<Vec<PathBuf>> {
    let dir = paths
        .library()
        .parent()
        .context("library directory")?
        .join("backups");
    if !dir.try_exists()? {
        return Ok(Vec::new());
    }
    snapshots(&dir)
}

fn latest(paths: &Paths) -> anyhow::Result<Option<chrono::DateTime<Utc>>> {
    Ok(available(paths)?
        .last()
        .and_then(|path| NaiveDateTime::parse_from_str(path.file_name()?.to_str()?, FORMAT).ok())
        .map(|date| date.and_utc()))
}

pub fn label(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| NaiveDateTime::parse_from_str(name, FORMAT).ok())
        .map_or_else(
            || "Backup".into(),
            |date| {
                date.and_utc()
                    .with_timezone(&Local)
                    .format("%a, %b %e %Y · %H:%M:%S")
                    .to_string()
            },
        )
}

pub fn status(cx: &App) -> String {
    let label = match Paths::resolve().and_then(|paths| latest(&paths)) {
        Ok(Some(date)) => format!(
            "Last backup {}",
            date.with_timezone(&Local).format("%b %e, %H:%M")
        ),
        Ok(None) => "No automatic backup yet".to_owned(),
        Err(_) => "Backup folder unavailable".to_owned(),
    };
    if cx.try_global::<Worker>().is_some_and(|w| w.failed) {
        format!("Backup failed · {label}")
    } else {
        label
    }
}

fn daily(paths: &Paths) -> anyhow::Result<()> {
    let now = Utc::now();
    if !latest(paths)?.is_some_and(|date| date <= now && (now - date).num_hours() < 24) {
        run(paths, 14)?;
    }
    Ok(())
}

pub fn run(paths: &Paths, keep: u16) -> anyhow::Result<()> {
    let library = paths.library();
    let dir = library
        .parent()
        .context("library directory")?
        .join("backups");
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt as _;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    if !dir.exists() {
        builder.create(&dir)?;
    }
    anyhow::ensure!(
        dir.symlink_metadata()?.is_dir(),
        "expected a private backups directory"
    );
    let target = dir.join(chrono::Utc::now().format(FORMAT).to_string());
    let report = Store::backup_library(&library, &target)?;
    println!("Saved {report} to {}", target.display());
    prune(&dir, keep)?;
    Ok(())
}

fn prune(dir: &Path, keep: u16) -> anyhow::Result<()> {
    for path in snapshots(dir)?.iter().rev().skip(usize::from(keep)) {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn snapshots(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    anyhow::ensure!(
        dir.symlink_metadata()?.is_dir(),
        "expected a backups directory"
    );
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry.file_name().to_str().is_some_and(|name| {
                chrono::NaiveDateTime::parse_from_str(name, FORMAT)
                    .is_ok_and(|date| date.format(FORMAT).to_string() == name)
            })
        {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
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
        daily(&paths).expect("first");
        let first = latest(&paths).expect("status").expect("snapshot");
        daily(&paths).expect("not due");
        assert_eq!(latest(&paths).expect("status"), Some(first));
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
