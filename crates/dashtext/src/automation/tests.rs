#[cfg(unix)]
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
        selection: 0..0,
        now: chrono::Local::now(),
        answers: std::collections::HashMap::new(),
        target: None,
    }
}

#[test]
fn template_values_are_literal_and_filters_compose() {
    let mut snap = fixture("# Title café + β\n[[selection]]\"");
    snap.selection = 8..8 + "café + β".len();
    assert_eq!(
        snap.render(
            "[[title]] [[body]] [[selection|uppercase|truncate:4]] [[tags]]",
            ""
        )
        .expect("render"),
        "Title café + β [[selection]]\" CAFÉ home, work"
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

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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
    let mut snap = fixture("# Test\ncafé");
    snap.selection = 7..12;
    let rows = action.preview(&snap).expect("preview");
    assert_eq!(rows.len(), 4);
    assert_eq!(rows.first().expect("first").detail, "Test");
    assert!(rows.iter().any(|r| r.detail.contains("café")));
    assert!(!rows.iter().any(|r| r.detail.contains("private")));
    assert!(rows.iter().any(|r| r.detail.contains("Depends on")));
    assert!(!path.exists());
}

const CHECKLIST: &[u8] =
    include_bytes!("../../../../resources/actions/project-checklist.action.json");
const SHARE: &[u8] = include_bytes!("../../../../resources/actions/copy-project.action.json");

#[test]
fn prompted_templates_and_includes_preview_exact_text() {
    let dir = tempfile::tempdir().expect("temp");
    fs::write(dir.path().join("project-checklist.action.json"), CHECKLIST).expect("template");
    let chain = parse(SHARE)
        .expect("chain")
        .resolve(dir.path())
        .expect("resolve");
    assert_eq!(chain.prompts.len(), 2);
    let mut snapshot = fixture("Check\n  * [x] Sent\n\n* Review\n");
    assert!(chain.preview(&snapshot).is_err());
    snapshot
        .answers
        .insert("project".into(), "  [[draft]] β   ".into());
    snapshot.answers.insert("due".into(), "Monday".into());
    let rows = chain.preview(&snapshot).expect("preview");
    assert_eq!(rows.len(), 3);
    let expected = "## [[draft]] β · Monday\n\n- [ ] Check\n  - [x] Sent\n\n- [ ] Review\n";
    assert!(rows.iter().all(|r| r.detail == expected));
    let staged = parse(CHECKLIST)
        .expect("checklist")
        .run(dir.path(), &snapshot)
        .expect("run");
    assert_eq!(staged.replacement.as_deref(), Some(expected));
}

#[test]
fn invalid_prompts_and_dangerous_include_graphs_are_rejected() {
    for json in [
        r#"{"name":"bad","steps":[{"type":"template","text":"[[prompt:undefined]]"}]}"#,
        r#"{"name":"bad","steps":[{"type":"include","action":"../outside"}]}"#,
        r#"{"name":"bad","steps":[{"type":"append_draft"},{"type":"copy"}]}"#,
        r#"{"name":"bad","archive":true,"steps":[{"type":"append_draft"}]}"#,
        r#"{"name":"bad","prompts":[{"key":"a","label":"Name"},{"key":"a","label":"Other"}],"steps":[{"type":"copy"}]}"#,
    ] {
        assert!(parse(json.as_bytes()).is_err(), "{json}");
    }
    let dir = tempfile::tempdir().expect("dir");
    let json = br#"{"name":"cycle","steps":[{"type":"include","action":"loop"}]}"#;
    let action = parse(json).expect("valid reference");
    assert!(action.clone().resolve(dir.path()).is_err());
    let path = dir.path().join("loop.action.json");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("outside"), &path).expect("link");
        fs::write(dir.path().join("outside"), CHECKLIST).expect("write");
        assert!(action.clone().resolve(dir.path()).is_err());
        fs::remove_file(&path).expect("unlink");
    }
    fs::write(path, json).expect("write");
    assert!(action.resolve(dir.path()).is_err());
}

#[cfg(unix)]
#[test]
fn group_collection_includes_dependencies_and_never_overwrites() {
    let dir = tempfile::tempdir().expect("temp");
    let dest = tempfile::tempdir().expect("destination");
    fs::write(dir.path().join("project-checklist.action.json"), CHECKLIST).expect("template");
    fs::write(dir.path().join("copy-project.action.json"), SHARE).expect("share");
    fs::write(dir.path().join("extra.action.json"), CHECKLIST).expect("unrelated");
    fs::write(dir.path().join("script"), "#!/bin/sh").expect("script");
    let file = dir.path().join("work.actions.json");
    Management::ExportCollection {
        file: file.clone(),
        group: Some("Sharing".into()),
    }
    .execute(dir.path())
    .expect("export");
    let collection = Collection::read(&file).expect("read");
    assert_eq!(collection.len(), 2);
    assert!(collection.save(&file).is_err());
    let existing = dest.path().join("project-checklist.action.json");
    fs::write(&existing, b"local").expect("existing");
    assert!(collection.install(dest.path()).is_err());
    assert_eq!(
        definitions(dest.path()).expect("preserved"),
        ["project-checklist"]
    );
    assert_eq!(fs::read(&existing).expect("unchanged"), b"local");
    fs::remove_file(existing).expect("remove");
    Management::ImportCollection { file }
        .execute(dest.path())
        .expect("install");
    assert_eq!(
        definitions(dest.path()).expect("list"),
        ["copy-project", "project-checklist"]
    );
    assert!(!dest.path().join("script").exists());
    parse(SHARE)
        .expect("share")
        .resolve(dest.path())
        .expect("dependency");
}

#[cfg(unix)]
#[test]
fn collection_rejects_escaping_names_and_unbundled_references() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("collection.json");
    for (name, def) in [
        ("../escape", CHECKLIST),
        (".hidden", CHECKLIST),
        ("unresolved", SHARE),
    ] {
        let data = serde_json::json!({"version":1, "actions":[{"name":name,"definition":serde_json::from_slice::<serde_json::Value>(def).expect("example")}]});
        fs::write(&file, data.to_string()).expect("write");
        assert!(Collection::read(&file).is_err());
    }
}

#[test]
fn markdown_keeps_indentation_line_breaks_and_completed_tasks() {
    let snap = fixture("a\r\n  + b\r\n\r\n* [X] c");
    assert_eq!(
        snap.render("[[draft|markdown_tasks]]", "").expect("tasks"),
        "- [ ] a\r\n  - [ ] b\r\n\r\n- [X] c"
    );
    assert_eq!(
        snap.render("[[draft|markdown_bullets]]", "")
            .expect("bullets"),
        "- a\r\n  - b\r\n\r\n- [X] c"
    );
    assert_eq!(
        snap.render("[[draft|markdown_quote]]", "").expect("quote"),
        "> a\r\n  > + b\r\n>\r\n> * [X] c"
    );
}

#[test]
fn destination_action_stages_selection_and_refuses_the_source() {
    let mut snap = fixture("Source");
    snap.selection = 1..4;
    let action=parse(br#"{"name":"insert","steps":[{"type":"append_draft","prepend":true,"text":"[[selected_or_draft]]"}]}"#).expect("parse");
    snap.target = Some((snap.draft.id(), "Source".into()));
    assert!(action.run(Path::new("."), &snap).is_err());
    let other = fixture("Target").draft.id();
    snap.target = Some((other, "Target".into()));
    assert_eq!(
        action.run(Path::new("."), &snap).expect("run").insertion,
        Some((other, "our".into(), true))
    );
    snap.selection = 0..0;
    assert_eq!(
        action.run(Path::new("."), &snap).expect("run").insertion,
        Some((other, "Source".into(), true))
    );
}

#[test]
fn transforms_preview_and_replace_only_the_selected_occurrence() {
    let prefix = "📌 β\na\n";
    let selected = "β\na";
    let mut snap = fixture(&format!("{prefix}{selected} end"));
    snap.selection = prefix.len()..prefix.len() + selected.len();
    let (_, action) = Action::builtins()
        .find(|(id, _)| *id == "sort-lines")
        .expect("built-in");
    let preview = action.preview(&snap).expect("preview");
    assert_eq!(preview[0].title, "Replace Selection");
    assert_eq!(preview[0].detail, "a\nβ");
    let run = |snap: &Snapshot| action.run(Path::new("."), snap);
    assert_eq!(
        run(&snap).expect("sort").replacement.as_deref(),
        Some("📌 β\na\na\nβ end")
    );

    snap.selection = 1..4;
    assert!(action.preview(&snap).is_err());
    assert!(run(&snap).is_err());
    snap.selection = "📌".len().."📌 ".len();
    assert_eq!(
        run(&snap).expect("space").replacement.as_deref(),
        Some(snap.draft.content())
    );
}

#[test]
fn line_filters_preserve_blocks_spacing_and_final_newline() {
    let snap = fixture("z\r\na\r\nz\r\n \t\nβ\na\na\nA\na \nβ");
    assert_eq!(
        snap.render("[[draft|sort_lines]]", "").expect("sort"),
        "a\r\nz\r\nz\r\n \t\nA\na\na\na \nβ\nβ"
    );
    let expected = "z\r\na\r\n \t\nβ\na\nA\na ";
    assert_eq!(
        snap.render("[[draft|unique_lines]]", "").expect("unique"),
        expected
    );
    let action =
        parse(br#"{"name":"dedup","steps":[{"type":"transform","filter":"unique_lines"}]}"#)
            .expect("parse");
    assert_eq!(
        action
            .run(Path::new("."), &snap)
            .expect("dedup")
            .replacement
            .as_deref(),
        Some(expected)
    );
    assert_eq!(
        fixture("b\nb\n")
            .render("[[draft|unique_lines]]", "")
            .expect("final LF"),
        "b\n"
    );
    for invalid in [
        r#"{"name":"unknown","steps":[{"type":"transform","filter":"typo"}]}"#,
        r#"{"name":"both","steps":[{"type":"transform","filter":"sort_lines"},{"type":"append_draft","text":"a"}]}"#,
    ] {
        assert!(parse(invalid.as_bytes()).is_err());
    }
}

#[test]
fn toggle_tasks_only_flips_markdown_list_checkboxes() {
    let unchanged =
        "[x] prose\n- [x](link)\n~~~md\n- [x] code\n~~~\n````\n```\n- [ ] nested\n````\n";
    let snap = fixture(&format!(
        "{unchanged}  +  [X] done\r\n*\t[ ] open\n1. [x] ✅\n2) [ ]"
    ));
    let expected = format!("{unchanged}  +  [ ] done\r\n*\t[x] open\n1. [ ] ✅\n2) [x]");
    assert_eq!(
        snap.render("[[draft|toggle_tasks]]", "").expect("toggle"),
        expected
    );
    let (_, action) = Action::builtins()
        .find(|(id, _)| *id == "toggle-tasks")
        .expect("built-in");
    assert_eq!(
        action
            .run(Path::new("."), &snap)
            .expect("toggle")
            .replacement,
        Some(expected)
    );
}

#[test]
fn template_chain_preserves_surrounding_text_and_preflights_invalid_ranges() {
    let (_, action) = Action::builtins()
        .find(|(id, _)| *id == "sort-unique")
        .expect("chain");
    let mut snap = fixture("🎯 β\na\nβ end");
    snap.selection = "🎯 ".len().."🎯 β\na\nβ".len();
    let preview = action.preview(&snap).expect("preview");
    assert_eq!(preview[1].title, "Replace Selection");
    assert_eq!(preview[1].detail, "a\nβ");
    let run = |s: &Snapshot| action.run(Path::new("."), s);
    assert_eq!(
        run(&snap).expect("replace").replacement.as_deref(),
        Some("🎯 a\nβ end")
    );
    snap.selection = 4..5;
    assert!(run(&snap).is_err());
    assert!(action.preview(&snap).is_err());
    snap.selection = 1..4;
    assert!(run(&snap).is_err());
    assert!(action.preview(&snap).is_err());
    assert_eq!(
        run(&fixture("z\na\nz"))
            .expect("whole draft")
            .replacement
            .as_deref(),
        Some("a\nz")
    );
}

#[test]
fn reusable_templates_can_target_a_selection_without_erasing_it() {
    let dir = tempfile::tempdir().expect("temp");
    fs::write(dir.path().join("quote.action.json"), br#"{"name":"Quote","steps":[{"type":"template","text":"[[selected_or_draft|markdown_quote]]"}]}"#).expect("template");
    let action = parse(br#"{"name":"Quote Selection","steps":[{"type":"include","action":"quote"},{"type":"replace_selection","text":"[[result]]"}]}"#)
        .expect("action").resolve(dir.path()).expect("resolve");
    let mut snap = fixture("A\nB\nC");
    snap.selection = 2..3;
    assert_eq!(
        action
            .run(dir.path(), &snap)
            .expect("run")
            .replacement
            .as_deref(),
        Some("A\n> B\nC")
    );
    let empty =
        parse(br#"{"name":"Empty","steps":[{"type":"replace_selection","text":"[[result]]"}]}"#)
            .expect("parse");
    assert!(empty.run(dir.path(), &snap).is_err());
    assert!(parse(br#"{"name":"Both","steps":[{"type":"replace_selection","text":"ok"},{"type":"append_draft"}]}"#).is_err());
}

#[test]
fn preview_preserves_exact_output_and_range_only_for_pure_transforms() {
    let prefix = "Keep 📌 ";
    let selected = format!("β\na\na\n{}", "z".repeat(1400));
    let mut snap = fixture(&format!("{prefix}{selected} suffix"));
    snap.selection = prefix.len()..prefix.len() + selected.len();
    for (id, action) in Action::builtins() {
        if action.instruction().is_some() {
            let rows = action.preview(&snap).expect("preview");
            assert!(rows.iter().all(|r| r.replacement.is_none()));
            assert!(action.run(Path::new("."), &snap).is_err());
            continue;
        }
        if action.destination().is_some() {
            continue;
        }
        let mut rows = action.preview(&snap).expect("preview");
        let last = rows.pop().expect("result");
        let (range, text) = last.replacement.expect("routable");
        assert_eq!(last.detail, excerpt(&text));
        assert!(text.len() > last.detail.len());
        assert!(rows.iter().all(|row| row.replacement.is_none()));
        if id == "sort-unique" {
            assert_eq!(range, snap.selection);
            assert_eq!(text, format!("a\n{}\nβ", "z".repeat(1400)));
        }
        let mut expected = snap.draft.content().to_owned();
        expected.replace_range(range, &text);
        assert_eq!(
            action.run(Path::new("."), &snap).expect("run").replacement,
            Some(expected),
            "{id}"
        );
    }
    for definition in [
        r#"{"name":"Archive","archive":true,"steps":[{"type":"replace","text":"x"}]}"#,
        r#"{"name":"Copy first","steps":[{"type":"copy","text":"x"},{"type":"replace","text":"x"}]}"#,
    ] {
        let action = parse(definition.as_bytes()).expect("definition");
        assert!(
            action
                .preview(&snap)
                .expect("preview")
                .iter()
                .all(|row| row.replacement.is_none())
        );
    }
}

#[test]
fn ai_presets_open_only_for_review_and_have_stable_keys() {
    let actions: Vec<_> = Action::builtins()
        .filter(|(_, a)| a.instruction().is_some())
        .collect();
    let presets = ai_presets();
    assert_eq!(actions.len(), presets.len());
    // The dialog uses the first three presets. All others are picker actions.
    assert_eq!(
        actions
            .iter()
            .take(3)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        ["ai-tighten", "ai-tasks", "ai-summary"]
    );
    let mut ids = std::collections::HashSet::new();
    for ((id, action), (label, instruction)) in actions.iter().zip(presets) {
        assert!(id.starts_with("ai-") && ids.insert(*id));
        assert_eq!(action.group, "AI");
        assert_eq!(action.name, label);
        assert_eq!(action.instruction(), Some(instruction));
        action
            .validate_instruction(instruction)
            .expect("valid preset");
    }
    for key in [
        "ai-dictation",
        "ai-handoff",
        "ai-questions",
        "ai-notes",
        "ai-challenge",
        "ai-think",
        "ai-reply",
    ] {
        assert!(ids.contains(key), "missing saved shortcut target {key}");
    }
}

#[test]
fn assist_is_literal_and_cannot_be_automated() {
    let text = "Explain [[selection]] and [[missing]]";
    let dir = tempfile::tempdir().expect("dir");
    let (_, action) = save_instruction(dir.path(), "Explain", text, None).expect("new action");
    let snap = fixture("secret");
    let rows = action.preview(&snap).expect("preview");
    assert_eq!(rows[0].detail, text);
    assert!(rows[0].replacement.is_none());
    assert!(action.run(dir.path(), &snap).is_err());
    let wrapper = parse(br#"{"name":"Calls AI","steps":[{"type":"include","action":"ai"}]}"#)
        .expect("include");
    assert!(wrapper.expand(&mut |_| Ok(action.clone())).is_err());
    for invalid in [
        r#"{"name":"bad","archive":true,"steps":[{"type":"assist","instruction":"x"}]}"#,
        r#"{"name":"bad","prompts":[{"key":"x","label":"X"}],"steps":[{"type":"assist","instruction":"x"}]}"#,
        r#"{"name":"bad","steps":[{"type":"assist","instruction":"x"},{"type":"copy"}]}"#,
        r#"{"name":"bad","steps":[{"type":"assist","instruction":"x","model":"secret"}]}"#,
    ] {
        assert!(parse(invalid.as_bytes()).is_err());
    }
    for invalid in ["   ", "a\0b", &"β".repeat(2049)] {
        assert!(save_instruction(dir.path(), "Test", invalid, None).is_err());
    }
    assert_eq!(fs::read_dir(dir.path()).expect("files").count(), 1);
}

#[test]
fn saved_instructions_keep_identity_and_reject_stale_changes() {
    let dir = tempfile::tempdir().expect("dir");
    let (path, old) = save_instruction(dir.path(), "A/B", "Tidy", None).expect("save");
    assert_eq!(path.parent(), Some(dir.path()));
    let (renamed, new) =
        save_instruction(dir.path(), "Renamed", "Translate", Some((&path, &old))).expect("rename");
    assert_eq!(renamed, path);
    assert_eq!(new.name, "Renamed");
    assert!(save_instruction(dir.path(), "Stale", "Overwrite", Some((&path, &old))).is_err());
    assert_eq!(
        parse(&read_file(&path).expect("read"))
            .expect("parse")
            .instruction(),
        Some("Translate")
    );
    let special = br#"{"name":"Custom","group":"Work","shortcut":4,"steps":[{"type":"assist","instruction":"Think"}]}"#;
    fs::write(&path, special).expect("edit");
    let saved = parse(special).expect("parse");
    let (_, updated) =
        save_instruction(dir.path(), "Think again", "Explain", Some((&path, &saved)))
            .expect("edit");
    assert_eq!(updated.group, "Work");
    assert_eq!(updated.shortcut, Some(4));
}

#[cfg(unix)]
#[test]
fn collection_keeps_the_instruction_and_its_identity() {
    let source = tempfile::tempdir().expect("source");
    let target = tempfile::tempdir().expect("target");
    let file = source.path().join("collection.json");
    let (path, _) =
        save_instruction(source.path(), "Review", "Review [[literal]]", None).expect("save");
    Collection::from_dir(source.path(), Some("AI"))
        .expect("export")
        .save(&file)
        .expect("save");
    Collection::read(&file)
        .expect("read")
        .install(target.path())
        .expect("install");
    let restored = target.path().join(path.file_name().expect("id"));
    let action = parse(&read_file(&restored).expect("read")).expect("parse");
    assert_eq!(action.instruction(), Some("Review [[literal]]"));
}
