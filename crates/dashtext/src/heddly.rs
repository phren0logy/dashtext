//! Optional Heddly client. All process I/O runs on the background executor.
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

fn client() -> Command {
    Command::new("heddly")
}

fn api(request: &Value) -> Result<Value> {
    request_with(client(), request)
}

fn request_with(mut command: Command, request: &Value) -> Result<Value> {
    let bytes = serde_json::to_vec(request)?;
    ensure!(bytes.len() <= 65536, "Heddly request too large");
    let mut input = tempfile::tempfile()?;
    input.write_all(&bytes)?;
    input.rewind()?;
    let (success, bytes) = execute(command.arg("api").stdin(input))?;
    let reply: Value = serde_json::from_slice(&bytes)?;
    validate(request, reply, success)
}

fn execute(command: &mut Command) -> Result<(bool, Vec<u8>)> {
    run(command, None, Duration::from_secs(5))
}

fn run(
    command: &mut Command,
    context: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<(bool, Vec<u8>)> {
    // A desktop tag lookup should not open a console for the CLI.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
    let mut output = tempfile::tempfile()?;
    let mut child = command
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    // Keep draft text out of temporary files and argv. A stalled reader
    // must not block the timeout, even with JSON escaping on small pipes.
    let writer = child
        .stdin
        .take()
        .zip(context)
        .map(|(mut stdin, bytes)| std::thread::spawn(move || stdin.write_all(&bytes)));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > timeout {
            _ = child.kill();
            _ = child.wait();
            anyhow::bail!("Heddly timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    };

    if let Some(writer) = writer {
        writer
            .join()
            .map_err(|_panic| anyhow::anyhow!("Heddly input failed"))??;
    }
    ensure!(
        output.metadata()?.len() <= 4 * 1024 * 1024,
        "Heddly response too large"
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
        client()
            .args(["find", "--", name.trim()])
            .stdin(Stdio::null()),
    )?;
    ensure!(success, "Heddly search failed");
    std::str::from_utf8(&bytes)?
        .lines()
        .map(|line| Ok(serde_json::from_str(line)?))
        .collect()
}

#[derive(Debug)]
struct Legacy;
impl std::fmt::Display for Legacy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Heddly v1 pilot")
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
        "Invalid Heddly response"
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

pub fn excerpt(text: &str) -> String {
    let text = text.trim();
    text[..text.floor_char_boundary(2048)].to_owned()
}

fn review_payload(text: &str, seed: &str) -> Option<Value> {
    let mut payload = json!({});
    if !text.is_empty() {
        payload["context"] = json!({"text": text});
    }
    let names = seed
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    if !names.is_empty() {
        payload["prefill"] = json!(names);
    }
    (payload != json!({})).then_some(payload)
}

pub fn summon(id: DraftId, text: &str, seed: &str) -> Result<()> {
    summon_with(client, id, text, seed)
}

fn summon_with(make: impl Fn() -> Command, id: DraftId, text: &str, seed: &str) -> Result<()> {
    let payload = review_payload(text, seed);
    let mut command = make();
    command.args(["summon", "draft", &id.to_string()]);
    let (ok, _) = if let Some(payload) = payload
        && supports_review(make())
    {
        let bytes = serde_json::to_vec(&payload)?;
        ensure!(bytes.len() <= 65536, "Review too large");
        run(
            command.arg("--review").stdin(Stdio::piped()),
            Some(bytes),
            Duration::from_secs(105),
        )?
    } else {
        // Older overlays cannot stage Quick Capture names. Keep them
        // visible for review in the compatibility editor instead.
        ensure!(seed.trim().is_empty(), "Prefill unsupported");
        execute(command.stdin(Stdio::null()))?
    };
    ensure!(ok, "Overlay unavailable");
    Ok(())
}

fn supports_review(command: Command) -> bool {
    request_with(command, &json!({"version":2,"op":"capabilities"})).is_ok_and(|reply| {
        reply["features"]
            .as_array()
            .is_some_and(|features| features.iter().any(|f| f == "draft_review"))
    })
}

pub fn summon_browser() -> bool {
    execute(client().args(["summon", "browse"]).stdin(Stdio::null())).is_ok_and(|(ok, _)| ok)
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

// Match Heddly' path trimming, canonical normalization and Unicode case folding.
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

    #[cfg(unix)]
    fn executable(path: &std::path::Path, body: &str) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn review_negotiates_before_sending_context_only_on_stdin() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("heddly");
        let record = dir.path().join("record");
        executable(
            &bin,
            r#"#!/bin/sh
if [ "$1" = api ]; then
    cat >/dev/null
    echo '{"version":2,"ok":true,"features":["draft_review"]}'
else
    echo "$@" >record
    cat >>record
fi
"#,
        );
        let make = || {
            let mut cmd = Command::new(&bin);
            cmd.current_dir(dir.path());
            cmd
        };
        let id = DraftId::default();
        summon_with(make, id, "private", "Work").unwrap();
        let data = std::fs::read_to_string(&record).unwrap();
        let (args, input) = data.split_once('\n').unwrap();
        assert_eq!(args, format!("summon draft {id} --review"));
        assert_eq!(
            serde_json::from_str::<Value>(input).unwrap(),
            json!({"context":{"text":"private"},"prefill":["Work"]})
        );
        summon_with(make, id, "", "").unwrap();
        assert_eq!(
            std::fs::read_to_string(&record).unwrap(),
            format!("summon draft {id}\n")
        );
        executable(
            &bin,
            "#!/bin/sh\nif [ \"$1\" = api ]; then exit 1; fi\necho \"$@\" >record\ncat >>record\n",
        );
        summon_with(make, id, "private", "").unwrap();
        assert_eq!(
            std::fs::read_to_string(&record).unwrap(),
            format!("summon draft {id}\n")
        );
        assert!(summon_with(make, id, "private", "Work").is_err());
    }

    // Only the recording shell sees these messages. Production delegates
    // the socket lifetime, including cancellation, to the shared picker.
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Review {
        prefill: Vec<String>,
        names: Vec<String>,
        unavailable: bool,
        #[serde(default)]
        pending: bool,
    }

    fn read_review(reader: impl Read) -> Result<Review> {
        use std::io::BufRead as _;
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Update {
            names: Vec<String>,
            unavailable: bool,
        }

        let mut lines = std::io::BufReader::new(reader).lines();
        let first = lines
            .next()
            .ok_or_else(|| anyhow::anyhow!("Missing review"))??;
        let mut review: Review = serde_json::from_str(&first)?;
        if review.pending {
            let second = lines
                .next()
                .ok_or_else(|| anyhow::anyhow!("Missing review result"))??;
            let update: Update = serde_json::from_str(&second)?;
            review.names = update.names;
            review.unavailable = update.unavailable;
            review.pending = false;
        }
        ensure!(lines.next().is_none(), "Unexpected review message");
        Ok(review)
    }

    #[test]
    fn review_accepts_one_shot_and_rejects_incomplete_or_private_messages() {
        let original = r#"{"prefill":["inbox"],"names":["café"],"unavailable":false}"#;
        let review = read_review(original.as_bytes()).unwrap();
        assert_eq!(review.names, ["café"]);
        assert_eq!(review.prefill, ["inbox"]);
        assert!(!review.unavailable);
        for extra in [r#","pending":true"#, r#","context":{"text":"private"}"#] {
            let message = format!("{}{extra}}}", original.trim_end_matches('}'));
            assert!(read_review(message.as_bytes()).is_err());
        }
        let manual = r#"{"prefill":[],"names":[],"unavailable":true,"pending":false}"#;
        assert!(read_review(manual.as_bytes()).unwrap().unavailable);
        assert!(read_review(format!("{manual}\n{original}").as_bytes()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn pending_review_keeps_socket_open_and_preserves_prefill() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let sender = std::thread::spawn(move || {
            writeln!(
                server,
                "{}",
                json!({"prefill":["inbox"],"names":[],"unavailable":false,"pending":true})
            )
            .unwrap();
            std::thread::sleep(Duration::from_millis(20));
            writeln!(server, "{}", json!({"names":["café"],"unavailable":false})).unwrap();
        });
        let review = read_review(client).unwrap();
        sender.join().unwrap();
        assert_eq!(review.names, ["café"]);
        assert_eq!(review.prefill, ["inbox"]);
        assert!(!review.pending && !review.unavailable);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires HEDDLY_TEST_BIN with draft_review and enabled local model"]
    fn shared_review_round_trip() {
        let bin = std::env::var_os("HEDDLY_TEST_BIN").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let record = dir.path().join("record");
        executable(
            &dir.path().join("omarchy-shell"),
            r#"#!/bin/sh
printf '%s' "$4" > "$RECORD"
echo ok
"#,
        );
        let make = || {
            let mut cmd = Command::new(&bin);
            cmd.env("HEDDLY_DB", dir.path().join("library.db"))
                .env("PATH", dir.path())
                .env("RECORD", &record);
            cmd
        };
        assert!(make().arg("init").output().unwrap().status.success());
        assert!(supports_review(make()));
        let seed = edit(false,DraftId::default(),&[],"home/kitchen/renovation, home/garden, finance/taxes, inbox, personal/vehicle/maintenance").unwrap();
        request_with(make(), &seed).unwrap();
        let id = DraftId::default();
        // The launcher hands labels to the shell on a one-use socket.
        // Only this isolated contract test impersonates the receiving shell.
        let labels = std::thread::scope(|scope| {
            let launch = scope.spawn(|| {
                summon_with(
                    make,
                    id,
                    "Estimate\nReplacement cabinets and countertops",
                    "inbox",
                )
            });
            let start = Instant::now();
            let payload: Value = loop {
                if let Some(payload) = std::fs::read(&record)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                {
                    break payload;
                }
                assert!(
                    !launch.is_finished() && start.elapsed() < Duration::from_secs(106),
                    "No review ticket"
                );
                std::thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(payload["target"], format!("default:{id}"));
            assert!(!payload.to_string().contains("cabinets"));
            let ticket = payload["ticket"].as_str().unwrap();
            assert!(ticket.starts_with("heddly-review-") && !ticket.contains('/'));
            let socket =
                std::os::unix::net::UnixStream::connect(format!("/tmp/{ticket}/labels")).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(105)))
                .unwrap();
            let labels = read_review(socket).unwrap();
            launch.join().unwrap().unwrap();
            labels
        });
        assert_eq!(labels.names, ["home/kitchen/renovation"]);
        assert_eq!(labels.prefill, ["inbox"]);
        assert!(!labels.unavailable);
        let get = json!({"version":2,"op":"get","kind":"draft","target":format!("default:{id}")});
        assert_eq!(request_with(make(), &get).unwrap()["tags"], json!([]));
    }

    #[test]
    fn excerpt_respects_utf8_and_budget() {
        let text = format!("  {}🦀private", "x".repeat(2047));
        assert_eq!(super::excerpt(&text), "x".repeat(2047));
        assert_eq!(super::review_payload("", ""), None);
        assert_eq!(
            super::review_payload("", " work, travel, "),
            Some(json!({"prefill":["work","travel"]}))
        );
        assert_eq!(
            super::review_payload("Example", ""),
            Some(json!({"context":{"text":"Example"}}))
        );
    }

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
    #[ignore = "requires HEDDLY_TEST_BIN"]
    fn disposable_library() {
        let bin = std::env::var_os("HEDDLY_TEST_BIN").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let command = || {
            let mut cmd = Command::new(&bin);
            cmd.env("HEDDLY_DB", dir.path().join("library.db"));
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
