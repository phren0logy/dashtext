use std::os::unix::fs::PermissionsExt as _;

use dashtext_core::Folder;
use dashtext_core::Store;

use super::*;

fn fixture(text: &str) -> Snapshot {
    let store = Store::open(Path::new(":memory:")).expect("store");
    Snapshot {
        draft: store
            .create_tagged(text, Folder::Inbox, true, "work, home")
            .expect("draft"),
        selection: "café + β".into(),
        now: chrono::Local::now(),
    }
}

#[test]
fn template_values_are_literal_and_filters_compose() {
    let snap = fixture("# Title\n[[selection]]\"");
    assert_eq!(
        snap.render(
            "[[title]] [[body]] [[selection|uppercase|truncate:4]] [[tags]]",
            ""
        )
        .expect("render"),
        "Title [[selection]]\" CAFÉ home, work"
    );
    assert_eq!(
        snap.render("[[selection|url_encode]]", "").expect("url"),
        "caf%C3%A9%20%2B%20%CE%B2"
    );
    assert_eq!(
        snap.render("[[body|json_escape]]", "").expect("json"),
        "[[selection]]\\\""
    );
    assert_eq!(
        snap.render("[[date|%Y]]", "").expect("date"),
        snap.now.format("%Y").to_string()
    );
    for invalid in [
        "[[date|%Q]]",
        "[[date|%#z]]",
        "[[missing]]",
        "[[draft",
        "[[draft|truncate:-1]]",
    ] {
        assert!(snap.render(invalid, "").is_err());
    }
}

#[test]
fn filters_stream_large_drafts_and_stage_changes_until_success() {
    let dir = tempfile::tempdir().expect("temp");
    let script = dir.path().join("filter");
    fs::write(&script, "#!/bin/sh\ncat\n").expect("write");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).expect("permissions");
    let snap = fixture(&"β $(echo test)\n".repeat(32768));
    let mut action=parse(br#"{"name":"filter","archive":true,"steps":[{"type":"script","script":"filter"},{"type":"replace","text":"[[result]]!"}]}"#).expect("action");
    let out = action.run(dir.path(), &snap).expect("run");
    assert!(out.archive);
    assert_eq!(out.replacement, Some(format!("{}!", snap.draft.content())));
    action.steps.push(Step::Script {
        script: "missing".into(),
        text: draft(),
    });
    assert!(
        action
            .run(dir.path(), &snap)
            .err()
            .expect("step failure")
            .to_string()
            .contains("step 3")
    );
}

#[test]
fn import_export_preserves_definition_and_refuses_overwrite() {
    let dir = tempfile::tempdir().expect("temp");
    let source = dir.path().join("test.action.json");
    let target = dir.path().join("actions");
    let bytes = include_bytes!("../../../../resources/actions/log.action.json");
    fs::write(&source, bytes).expect("fixture");
    let install = || {
        Management::Import {
            file: source.clone(),
        }
        .execute(&target)
    };
    install().expect("install");
    assert!(install().is_err());
    let output = dir.path().join("copy.action.json");
    Management::Export {
        name: "test".into(),
        file: output.clone(),
    }
    .execute(&target)
    .expect("export");
    assert_eq!(fs::read(output).expect("read"), bytes);
}

#[test]
fn rejects_unsafe_paths_and_invalid_definitions() {
    for invalid in [
        r#"{"name":"a","steps":[]}"#,
        r#"{"name":"a","shortcut":0,"steps":[{"type":"copy"}]}"#,
        r#"{"name":"a","steps":[{"type":"script","script":"../bad"}]}"#,
        r#"{"name":"a","steps":[{"type":"copy","typo":"body"}]}"#,
    ] {
        assert!(parse(invalid.as_bytes()).is_err());
    }
    assert!(web_url("file:///tmp/note").is_err());
    assert!(web_url("javascript:alert(1)").is_err());
    assert!(web_url("https://example.org/").is_ok());
}

#[test]
fn appends_literal_text_and_stops_before_later_steps_on_error() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("nested/notes.md");
    let mut action = parse(
        &serde_json::to_vec(
            &serde_json::json!({"name":"log","steps":[{"type":"append","path":path}]}),
        )
        .expect("json"),
    )
    .expect("parse");
    let snap = fixture("body\n");
    action.run(dir.path(), &snap).expect("append");
    action.steps.insert(
        0,
        Step::Replace {
            text: String::new(),
        },
    );
    assert!(action.run(dir.path(), &snap).is_err());
    assert_eq!(fs::read_to_string(path).expect("read"), "body\n");
}

#[test]
fn malformed_late_step_is_rejected_before_running_anything() {
    let input=br#"{"name":"broken","steps":[{"type":"copy"},{"type":"http","url":"https://example.com","body":"[[typo]]"}]}"#;
    assert_eq!(parse(input).err().expect("error").to_string(), "step 2");
}

#[test]
fn preview_does_not_run_steps_or_disclose_request_credentials() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("would-write");
    let action=parse(&serde_json::to_vec(&serde_json::json!({
        "name":"Review","archive":true,"steps":[
            {"type":"append","path":path,"text":"[[title]]"},
            {"type":"http","url":"https://example.org/?key=private","headers":{"X-Key":"private"},"body":"[[selection]]"},
            {"type":"replace","text":"[[result|uppercase]]"}
        ]})).expect("json")).expect("action");
    let rows = action.preview(&fixture("# Test")).expect("preview");
    assert_eq!(rows.len(), 4);
    assert_eq!(rows.first().expect("first").detail, "Test");
    assert!(rows.iter().any(|r| r.detail.contains("café")));
    assert!(!rows.iter().any(|r| r.detail.contains("private")));
    assert!(rows.iter().any(|r| r.detail.contains("Depends on")));
    assert!(!path.exists());
}
