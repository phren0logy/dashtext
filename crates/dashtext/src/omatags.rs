//! Optional Omatags client. All process I/O runs on the background executor.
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
    let (success, bytes) = execute(command.arg("api").stdin(input))?;
    let reply: Value = serde_json::from_slice(&bytes)?;
    validate(request, reply, success)
}

fn execute(command: &mut Command) -> Result<(bool, Vec<u8>)> {
    let mut output = tempfile::tempfile()?;
    let mut child = command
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

    ensure!(
        output.metadata()?.len() <= 4 * 1024 * 1024,
        "Omatags response too large"
    );
    output.rewind()?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes)?;
    Ok((status.success(), bytes))
}

#[derive(serde::Deserialize)]
pub struct Hit {
    pub id: String,
    pub kind: String,
    pub target: Option<String>,
    pub status: String,
}

pub fn find(name: &str) -> Result<Vec<Hit>> {
    ensure!(!name.trim().is_empty(), "Choose a tag");
    let (success, bytes) = execute(
        Command::new("omatags")
            .args(["find", "--", name.trim()])
            .stdin(Stdio::null()),
    )?;
    ensure!(success, "Omatags search failed");
    std::str::from_utf8(&bytes)?
        .lines()
        .map(|line| Ok(serde_json::from_str(line)?))
        .collect()
}

#[derive(Debug)]
struct Legacy;
impl std::fmt::Display for Legacy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Omatags v1 pilot")
    }
}
impl std::error::Error for Legacy {}

// Only a read may negotiate down. Never replay edits, even after a timeout.
fn validate(request: &Value, reply: Value, success: bool) -> Result<Value> {
    if !success
        && request["version"] == 2
        && reply["version"] == 1
        && reply["ok"] == false
        && matches!(request["op"].as_str(), Some("get" | "suggest"))
    {
        return Err(Legacy.into());
    }
    ensure!(
        success && reply["version"] == request["version"] && reply["ok"] == true,
        "Invalid Omatags response"
    );
    Ok(reply)
}

fn vocabulary() -> Result<Vec<String>> {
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

pub const DELAY: Duration = Duration::from_millis(90);
const LIMIT: usize = 12;

pub struct Choices {
    /// API v2 can match aliases unrelated to the display name. Avoid using
    /// stale completions when the caret moves to a different token.
    pub prefix: String,
    pub legacy: bool,
    pub names: Vec<String>,
}

fn choices(reply: &Value, query: &str) -> Result<Choices> {
    let mut names: Vec<String> = serde_json::from_value(reply["suggestions"].clone())?;
    ensure!(names.len() <= LIMIT, "Too many suggestions");
    if let Some(exact) = reply["exact"].as_str() {
        names.retain(|name| name != exact);
        names.insert(0, exact.to_owned());
        names.truncate(LIMIT);
    }
    Ok(Choices {
        legacy: false,
        prefix: key(query),
        names,
    })
}

pub fn suggest(query: &str) -> Result<Choices> {
    match api(&json!({"version":2,"op":"suggest","query":query,"limit":LIMIT})) {
        Ok(reply) => choices(&reply, query),
        Err(e) if e.is::<Legacy>() => Ok(Choices {
            legacy: true,
            prefix: String::new(),
            names: vocabulary()?,
        }),
        Err(e) => Err(e),
    }
}

pub fn load(id: DraftId) -> Result<(Vec<String>, Choices)> {
    let target = format!("default:{id}");
    let mut request =
        json!({"version":2,"op":"get","kind":"draft","target":target,"query":"","limit":LIMIT});
    let (reply, options) = match api(&request) {
        Ok(reply) => {
            let options = choices(&reply, "")?;
            (reply, options)
        }
        Err(e) if e.is::<Legacy>() => {
            request = json!({"version":1,"op":"get","kind":"draft","target":target});
            (
                api(&request)?,
                Choices {
                    legacy: true,
                    prefix: String::new(),
                    names: vocabulary().unwrap_or_default(),
                },
            )
        }
        Err(e) => return Err(e),
    };
    Ok((serde_json::from_value(reply["tags"].clone())?, options))
}

#[cfg(test)]
pub fn get(id: DraftId) -> Result<Vec<String>> {
    Ok(load(id)?.0)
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
pub fn edit(legacy: bool, id: DraftId, before: &[String], value: &str) -> Option<Value> {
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
        json!({"version":if legacy {1} else {2},"op":"edit","kind":"draft","target":format!("default:{id}"),"add":add,"remove":remove}),
    )
}

pub fn apply(request: &Value) -> Result<()> {
    let reply = api(request)?;
    if request["version"] == 2 {
        serde_json::from_value::<Vec<String>>(reply["tags"].clone())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn fallback_is_only_for_reads_rejected_by_v1() {
        let rejection = json!({"version":1,"ok":false});
        for op in ["get", "suggest", "edit"] {
            let request = json!({"version":2,"op":op});
            let error = validate(&request, rejection.clone(), false).unwrap_err();
            assert_eq!(error.is::<Legacy>(), op != "edit");
            assert!(
                !validate(&request, json!({"version":2,"ok":false}), false)
                    .unwrap_err()
                    .is::<Legacy>()
            );
            assert!(validate(&request, json!({"version":1,"ok":true}), true).is_err());
        }
    }

    #[test]
    fn suggestions_prefer_canonical_names_and_obey_bounds() {
        let result = choices(
            &json!({"exact":"Projects","suggestions":["Planning","Projects"]}),
            "old",
        )
        .unwrap();
        assert_eq!(result.names, ["Projects", "Planning"]);
        assert!(!result.legacy);
        assert!(choices(&json!({"suggestions":vec!["X";LIMIT+1]}), "").is_err());
        assert!(choices(&json!({"suggestions":[{"name":"wrong shape"}]}), "").is_err());
    }

    #[test]
    fn patch_preserves_spelling_and_only_sends_changes() {
        let id = DraftId::default();
        let old = ["Work".into(), "café".into()];
        assert_eq!(edit(false, id, &old, "WORK, cafe\u{301}"), None);
        assert_eq!(key("Straße / Büro"), key("STRASSE/BÜRO"));
        assert_eq!(edit(false, id, &old, " café, Work, Work, "), None);
        assert_eq!(
            edit(false, id, &old, "Work, #Next/Day"),
            Some(
                json!({"version":2,"op":"edit","kind":"draft","target":format!("default:{id}"),"add":["#Next/Day"],"remove":["café"]})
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
        let mut get =
            json!({"version":2,"op":"get","kind":"draft","target":format!("default:{id}")});
        let legacy = request_with(command(), &get).is_err_and(|err| err.is::<Legacy>());
        if legacy {
            get["version"] = json!(1);
        }
        assert_eq!(request_with(command(), &get).unwrap()["tags"], json!([]));
        for value in ["Work", "Elsewhere"] {
            request_with(command(), &edit(legacy, id, &[], value).unwrap()).unwrap();
        }
        let saved =
            request_with(command(), &edit(legacy, id, &["Work".into()], "").unwrap()).unwrap();
        if !legacy {
            assert_eq!(saved["tags"], json!(["Elsewhere"]));
            request_with(
                command(),
                &json!({"version":2,"op":"rename","old":"Work","new":"Projects"}),
            )
            .unwrap();
            get["query"] = json!("Work");
            get["limit"] = json!(1);
            let reply = request_with(command(), &get).unwrap();
            assert_eq!(reply["exact"], "Projects");
            assert_eq!(reply["suggestions"], json!(["Projects"]));
        }
        assert_eq!(
            request_with(command(), &get).unwrap()["tags"],
            json!(["Elsewhere"])
        );
    }
}
