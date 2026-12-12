//! Notify the optional Omarchy widget only after a successful write.
//! No draft content, names, paths or IDs cross this boundary.
pub fn saved(destination: &str) {
    emit(Some(destination), Some(false));
}

pub fn emit(saved: Option<&str>, pending: Option<bool>) {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let Some(dirs) = directories::BaseDirs::new() else {
            return;
        };
        if !dirs
            .home_dir()
            .join(".config/omarchy/plugins/phren0logy.dashtext/manifest.json")
            .is_file()
        {
            return;
        }
        if let Some(dir) = dirs.state_dir()
            && let Err(error) = publish(&dir.join("dashtext"), saved, pending)
        {
            log::warn!("Could not notify Omarchy widget: {error}");
        }
    }
    #[cfg(any(not(target_os = "linux"), test))]
    let _ = (saved, pending);
}

#[cfg(target_os = "linux")]
fn publish(
    dir: &std::path::Path,
    saved: Option<&str>,
    pending: Option<bool>,
) -> anyhow::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let file = tempfile::NamedTempFile::new_in(dir)?;
    let event = serde_json::json!({
        "id": file.path().file_name().and_then(|n| n.to_str()),
        "saved": saved,
        "pending": pending,
    });
    serde_json::to_writer(file.as_file(), &event)?;
    file.persist(dir.join("widget-event.json"))?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn latest_widget_event_is_private_and_distinct() {
        use std::os::unix::fs::PermissionsExt as _;
        let temp = tempfile::tempdir().expect("temp");
        let path = temp.path().join("widget-event.json");
        let read = || {
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).expect("read"))
                .expect("json")
        };
        super::publish(temp.path(), None, Some(true)).expect("first");
        let first = read();
        super::publish(temp.path(), Some("daily"), Some(false)).expect("second");
        let second = read();
        assert_ne!(first["id"], second["id"]);
        assert_eq!(second["saved"], "daily");
        assert_eq!(second["pending"], false);
        assert_eq!(
            path.metadata().expect("file").permissions().mode() & 0o077,
            0
        );
    }
}
