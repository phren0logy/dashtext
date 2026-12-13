//! Opt-in, desktop-owned shortcut registration. No key is reserved by default.
use anyhow::Context as _;
use ashpd::desktop::CreateSessionOptions;
use ashpd::desktop::global_shortcuts::BindShortcutsOptions;
use ashpd::desktop::global_shortcuts::GlobalShortcuts;
use ashpd::desktop::global_shortcuts::NewShortcut;
use futures_lite::StreamExt as _;
use futures_lite::future;

const SHORTCUTS: [(&str, &str); 2] = [
    ("capture", "Dashtext Quick Capture"),
    ("inbox", "Open Dashtext Inbox"),
];

// A lock tracks the lifetime of a granted portal session, even after a crash.
// Merely opening Settings must never prompt for a desktop shortcut.
fn registration(paths: &crate::paths::Paths) -> std::io::Result<std::fs::File> {
    let file = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(paths.socket().with_extension("shortcuts"))?;
    file.try_lock_shared()?;
    Ok(file)
}

pub fn active(paths: &crate::paths::Paths) -> std::io::Result<bool> {
    let file = match std::fs::File::open(paths.socket().with_extension("shortcuts")) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

pub fn run(paths: &crate::paths::Paths) -> anyhow::Result<()> {
    future::block_on(listen(paths)).context(
        "Could not use the GlobalShortcuts portal. You can bind 'dashtext capture' in desktop settings instead",
    )
}

async fn listen(paths: &crate::paths::Paths) -> anyhow::Result<()> {
    let portal = GlobalShortcuts::new().await?;
    let session = portal
        .create_session(CreateSessionOptions::default())
        .await?;
    // ashpd serializes the session as its D-Bus object path.
    let handle = serde_json::to_value(&session)?;
    let mut activations = portal.receive_activated().await?;
    let mut closed = session.receive_closed().await?;
    let bindings = portal
        .bind_shortcuts(
            &session,
            &SHORTCUTS.map(|(id, label)| NewShortcut::new(id, label)),
            None,
            BindShortcutsOptions::default(),
        )
        .await?
        .response()?;
    anyhow::ensure!(
        !bindings.shortcuts().is_empty(),
        "No shortcuts were granted"
    );
    let _registration = registration(paths).ok();
    for binding in bindings.shortcuts() {
        println!("{} — {}", binding.id(), binding.trigger_description());
    }
    let exe = std::env::current_exe()?;
    future::race(
        async {
            while let Some(event) = activations.next().await {
                if handle.as_str() != Some(event.session_handle().as_str()) {
                    continue;
                }
                let Some((id, _)) = SHORTCUTS.iter().find(|(id, _)| *id == event.shortcut_id())
                else {
                    continue;
                };
                if !bindings
                    .shortcuts()
                    .iter()
                    .any(|binding| binding.id() == *id)
                {
                    continue;
                }
                let mut command = std::process::Command::new(&exe);
                command.arg(id).env_remove("XDG_ACTIVATION_TOKEN");
                if let Some(token) = event
                    .options()
                    .get("activation_token")
                    .and_then(|value| <&str>::try_from(value).ok())
                {
                    command.env("XDG_ACTIVATION_TOKEN", token);
                }
                // A first launch may stay open for hours. Keep listening while it runs.
                let mut child = command.spawn()?;
                std::thread::spawn(move || {
                    if let Err(error) = child.wait() {
                        log::warn!("Shortcut launch failed: {error}");
                    }
                });
            }
            anyhow::bail!("Shortcut connection closed")
        },
        async {
            let _event = closed.next().await;
            Ok(())
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::active;
    use super::registration;

    #[test]
    fn stale_marker_is_not_a_live_portal_session() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = crate::paths::Paths::in_dir(dir.path());
        anyhow::ensure!(!active(&paths)?);
        let listener = registration(&paths)?;
        anyhow::ensure!(active(&paths)?);
        drop(listener);
        anyhow::ensure!(!active(&paths)?);
        Ok(())
    }
}
