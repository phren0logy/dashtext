//! Exercise independent processes with no Tailscale daemon or user configuration.
use std::process::Command;

use anyhow::Result;
use tailnet_sync::Policy;

#[test]
fn offline_controls_survive_restart_without_contacting_peers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dashtext-sync-pilot"))
            .env_clear()
            .env("PATH", dir.path())
            .env("DASHTEXT_PILOT_DIR", dir.path())
            .args(args)
            .output()
    };
    let path = dir.path().join("policy.json");
    assert!(run(&["status"])?.status.success());
    assert!(!path.exists());
    assert!(run(&["exclude", "peer"])?.status.success());
    assert!(run(&["off"])?.status.success());
    for command in [&["listen"][..], &["sync", "peer"][..]] {
        let result = run(command)?;
        assert!(!result.status.success());
        assert!(String::from_utf8(result.stderr)?.contains("sync off"));
    }
    assert!(run(&["on"])?.status.success());
    Policy::update(&path, |p| p.pin("one"))?;
    let p = Policy::load(&path)?;
    assert!(!p.allows("one", "peer"));
    assert!(run(&["allow", "peer"])?.status.success());
    let p = Policy::load(&path)?;
    assert!(p.allows("one", "peer"));
    assert!(!p.allows("two", "peer"));
    assert!(!dir.path().join("client.db").exists());
    assert!(!dir.path().join("server.db").exists());
    Ok(())
}
