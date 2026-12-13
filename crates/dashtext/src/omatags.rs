//! Optional Omatags v1 client. All process I/O runs on the background executor.
use std::collections::BTreeMap;
use std::io::Read;
use std::io::Seek;
use std::io::Write;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

use anyhow::Result;
use anyhow::ensure;
use caseless::Caseless as _;
use dashtext_core::DraftId;
use serde_json::Value;
use serde_json::json;
use unicode_normalization::UnicodeNormalization as _;

fn api(request: &Value) -> Result<Value> {
    request_with(Command::new("omatags"), request)
}

fn request_with(mut command: Command, request: &Value) -> Result<Value> {
    let bytes = serde_json::to_vec(request)?;
    ensure!(bytes.len() <= 65536, "Omatags request too large");
    let mut input = tempfile::tempfile()?;
    input.write_all(&bytes)?;
    input.rewind()?;
    let mut output = tempfile::tempfile()?;
    let mut child = command
        .arg("api")
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(5) {
            _ = child.kill();
            _ = child.wait();
            anyhow::bail!("Omatags timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    ensure!(status.success(), "Omatags unavailable");
    ensure!(
        output.metadata()?.len() <= 4 * 1024 * 1024,
        "Omatags response too large"
    );
    output.rewind()?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes)?;
    let reply: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        reply["version"] == 1 && reply["ok"] == true,
        "Invalid Omatags response"
    );
    Ok(reply)
}

pub fn vocabulary() -> Result<Vec<String>> {
    let reply = api(&json!({"version":1,"op":"tags"}))?;
    let names = reply["tags"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Missing tags"))?;
    names
        .iter()
        .map(|entry| {
            entry["name"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| anyhow::anyhow!("Invalid tag"))
        })
        .collect()
}

pub fn get(id: DraftId) -> Result<Vec<String>> {
    let reply =
        api(&json!({"version":1,"op":"get","kind":"draft","target":format!("default:{id}")}))?;
    Ok(serde_json::from_value(reply["tags"].clone())?)
}

// Match Omatags' path trimming, canonical normalization and Unicode case folding.
// Keep original names for writes since their spelling is visible in every app.
pub fn key(name: &str) -> String {
    name.split('/')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("/")
        .nfd()
        .default_case_fold()
        .nfc()
        .collect()
}

fn keyed<'a>(names: impl Iterator<Item = &'a str>) -> BTreeMap<String, &'a str> {
    let mut result = BTreeMap::new();
    for name in names.map(str::trim).filter(|s| !s.is_empty()) {
        result.entry(key(name)).or_insert(name);
    }
    result
}

// Edit only memberships changed here. A concurrent addition by another app survives.
pub fn edit(id: DraftId, before: &[String], value: &str) -> Option<Value> {
    let after = keyed(value.split(','));
    let original = keyed(before.iter().map(String::as_str));
    if after.keys().eq(original.keys()) {
        return None;
    }
    let add = after
        .iter()
        .filter_map(|(k, v)| (!original.contains_key(k)).then_some(v))
        .collect::<Vec<_>>();
    let remove = original
        .iter()
        .filter_map(|(k, v)| (!after.contains_key(k)).then_some(v))
        .collect::<Vec<_>>();
    Some(
        json!({"version":1,"op":"edit","kind":"draft","target":format!("default:{id}"),"add":add,"remove":remove}),
    )
}

pub fn apply(request: &Value) -> Result<()> {
    api(request)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn patch_preserves_spelling_and_only_sends_changes() {
        let id = DraftId::default();
        let old = ["Work".into(), "café".into()];
        assert_eq!(edit(id, &old, "WORK, cafe\u{301}"), None);
        assert_eq!(key("Straße / Büro"), key("STRASSE/BÜRO"));
        assert_eq!(edit(id, &old, " café, Work, Work, "), None);
        assert_eq!(
            edit(id, &old, "Work, #Next/Day"),
            Some(
                json!({"version":1,"op":"edit","kind":"draft","target":format!("default:{id}"),"add":["#Next/Day"],"remove":["café"]})
            )
        );
    }

    #[test]
    #[ignore = "requires OMATAGS_TEST_BIN"]
    fn disposable_library() {
        let bin = std::env::var_os("OMATAGS_TEST_BIN").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let command = || {
            let mut cmd = Command::new(&bin);
            cmd.env("OMATAGS_DB", dir.path().join("library.db"));
            cmd
        };
        assert!(command().arg("init").output().unwrap().status.success());
        let id = DraftId::default();
        let get = json!({"version":1,"op":"get","kind":"draft","target":format!("default:{id}")});
        assert_eq!(request_with(command(), &get).unwrap()["tags"], json!([]));
        for value in ["Work", "Elsewhere"] {
            request_with(command(), &edit(id, &[], value).unwrap()).unwrap();
        }
        request_with(command(), &edit(id, &["Work".into()], "").unwrap()).unwrap();
        assert_eq!(
            request_with(command(), &get).unwrap()["tags"],
            json!(["Elsewhere"])
        );
    }
}
