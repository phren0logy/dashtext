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

pub fn run() -> anyhow::Result<()> {
    future::block_on(listen()).context(
        "Could not use the GlobalShortcuts portal. You can bind 'dashtext capture' in desktop settings instead",
    )
}

async fn listen() -> anyhow::Result<()> {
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
