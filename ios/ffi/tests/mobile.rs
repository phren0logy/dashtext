use std::ffi::CStr;
use std::ffi::CString;

use dashtext_mobile::dashtext_free;
use dashtext_mobile::dashtext_request;
use serde_json::Value;
use serde_json::json;

struct Phone(tempfile::TempDir);

impl Phone {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn call(&self, request: Value) -> Value {
        let path = CString::new(self.0.path().join("library.db").to_str().unwrap()).unwrap();
        let input = CString::new(request.to_string()).unwrap();
        // SAFETY: Both input buffers live until the request completes.
        let ptr = unsafe { dashtext_request(path.as_ptr(), input.as_ptr()) };
        assert!(!ptr.is_null());
        // SAFETY: Rust owns the C string until the matching free below.
        let result = serde_json::from_slice(unsafe { CStr::from_ptr(ptr) }.to_bytes());
        // SAFETY: This is the sole release of this owned reply.
        unsafe { dashtext_free(ptr) };
        result.unwrap()
    }
}

#[test]
fn capture_survives_reopen_then_commits_once_with_exact_markdown() {
    let phone = Phone::new();
    let text = "# Café 🧑🏽‍💻  \n\n> - שלום\n\t* item  \n";
    assert_eq!(phone.call(json!({"op":"stash","text":text})), json!({}));
    assert_eq!(
        phone.call(json!({"op":"inbox"})),
        json!({"pending":text,"items":[]})
    );
    assert!(phone.call(json!({"op":"capture","text":"  "}))["error"].is_string());
    assert_eq!(phone.call(json!({"op":"inbox"}))["pending"], text);
    let saved = phone.call(json!({"op":"capture","text":text}));
    let inbox = phone.call(json!({"op":"inbox"}));
    assert_eq!(inbox["pending"], "");
    assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
    assert_eq!(inbox["items"][0]["id"], saved["id"]);
    assert!(inbox["items"][0].get("text").is_none());
    assert_eq!(phone.call(json!({"op":"open","id":saved["id"]})), saved);
    assert_eq!(saved["text"], text);
}

#[test]
fn stale_edits_and_duplicate_titles_leave_newer_text_alone() {
    let phone = Phone::new();
    let first = phone.call(json!({"op":"capture","text":"Same\nOne"}));
    let second = phone.call(json!({"op":"capture","text":"Same\nTwo"}));
    let edit = |text: &str| {
        phone.call(json!({"op":"edit","id":first["id"],"hash":first["hash"],"text":text}))
    };
    let saved = edit("Same\nThree");
    assert_eq!(saved["text"], "Same\nThree");
    assert!(edit("Stale")["error"].is_string());
    assert_eq!(phone.call(json!({"op":"open","id":first["id"]})), saved);
    assert_eq!(phone.call(json!({"op":"open","id":second["id"]})), second);
    let store = dashtext_core::Store::open(&phone.0.path().join("library.db")).unwrap();
    assert_eq!(
        store
            .history(first["id"].as_str().unwrap().parse().unwrap())
            .unwrap()[0]
            .2,
        "Same\nOne"
    );
}

#[test]
fn invalid_requests_do_not_mutate_the_library() {
    let phone = Phone::new();
    for request in [
        json!({"op":"open","id":"oops"}),
        json!({"op":"other"}),
        json!({"op":"edit","text":"oops"}),
    ] {
        assert!(phone.call(request)["error"].is_string());
    }
    assert_eq!(
        phone.call(json!({"op":"inbox"})),
        json!({"pending":"","items":[]})
    );
}

#[test]
fn organize_and_find_by_scope_body_and_tag_without_changing_content() {
    let phone = Phone::new();
    let saved = phone.call(json!({"op":"capture","text":"# Minutes\nAction items"}));
    let id = &saved["id"];
    let find = |scope: &str, query: &str| {
        phone.call(json!({"op":"inbox","scope":scope,"query":query}))["items"].clone()
    };
    let action = |action: &str| phone.call(json!({"op":"organize","action":action,"id":id}));
    let retag = |original: &str, tags: &str| {
        phone.call(json!({"op":"retag","id":id,"original":original,"tags":tags}))
    };
    assert_eq!(find("flagged", ""), json!([]));
    assert_eq!(retag("", "Work, #work, Home / Trip"), json!({}));
    assert_eq!(
        phone.call(json!({"op":"tags"})),
        json!(["home/trip", "work"])
    );
    assert_eq!(find("inbox", "tag:home \"action items\"")[0]["id"], *id);
    assert_eq!(find("inbox", "-action"), json!([]));
    assert_eq!(action("flag"), json!({}));
    assert_eq!(action("archive"), json!({}));
    assert_eq!(find("inbox", ""), json!([]));
    assert_eq!(find("flagged", "tag:work")[0]["archived"], true);
    assert_eq!(find("archive", "")[0]["flagged"], true);
    // A stale tag sheet knows only about "work".
    assert_eq!(retag("work", "new"), json!({}));
    assert_eq!(
        find("all", "tag:new")[0]["tags"],
        json!(["home/trip", "new"])
    );
    assert_eq!(action("unflag"), json!({}));
    assert_eq!(action("unarchive"), json!({}));
    assert_eq!(find("inbox", "")[0]["flagged"], false);
    assert_eq!(find("archive", ""), json!([]));
    assert_eq!(phone.call(json!({"op":"open","id":id})), saved);
    assert!(action("trash")["error"].is_string());
}

#[test]
fn a_trashed_draft_cannot_be_organized_from_an_outdated_list() {
    let phone = Phone::new();
    let saved = phone.call(json!({"op":"capture","text":"Test"}));
    let id = &saved["id"];
    let store = dashtext_core::Store::open(&phone.0.path().join("library.db")).unwrap();
    let draft_id = id.as_str().unwrap().parse().unwrap();
    store
        .move_to(draft_id, dashtext_core::Folder::Trash)
        .unwrap();
    for request in [
        json!({"op":"open","id":id}),
        json!({"op":"organize","id":id,"action":"unarchive"}),
        json!({"op":"retag","id":id,"original":"","tags":"test"}),
    ] {
        assert!(phone.call(request)["error"].is_string());
    }
    assert_eq!(
        store.draft(draft_id).unwrap().unwrap().folder(),
        dashtext_core::Folder::Trash
    );
}

#[cfg(feature = "phone-sync")]
#[test]
fn no_node_or_discovery_in_host_tests() {
    let phone = Phone::new();
    assert!(!dashtext_mobile::dashtext_sync_available());
    for request in [json!({"op":"sync"}), json!({"op":"sync","peer":"fixture"})] {
        assert_eq!(
            phone.call(request)["error"],
            "Sync is disabled on this build."
        );
        assert!(!phone.0.path().join("PhoneSync").exists());
    }
    dashtext_mobile::dashtext_interrupt();
}

#[test]
fn shortcuts_keep_unfinished_capture_and_address_duplicates_by_id() {
    let phone = Phone::new();
    phone.call(json!({"op":"stash","text":"unfinished"}));
    let a = phone.call(json!({"op":"save","text":"Same\n"}));
    let b = phone.call(json!({"op":"save","text":"Same"}));
    assert_ne!(a["id"], b["id"]);
    for d in [&a, &b] {
        let id = &d["id"];
        assert_eq!(
            phone.call(json!({"op":"append","id":id,"text":"  café 🎙  \n"}))["id"],
            *id
        );
        assert_eq!(
            phone.call(json!({"op":"open","id":id}))["text"],
            "Same\n  café 🎙  \n"
        );
        assert!(phone.call(json!({"op":"append","id":id,"text":"  "}))["error"].is_string());
    }
    assert!(phone.call(json!({"op":"save","text":""}))["error"].is_string());
    let inbox = phone.call(json!({"op":"inbox"}));
    assert_eq!(inbox["pending"], "unfinished");
    assert_eq!(inbox["items"].as_array().unwrap().len(), 2);
}

#[test]
fn group_migration_and_direct_shares_preserve_local_edits() {
    let private = Phone::new();
    let group = Phone::new();
    private.call(json!({"op":"stash","text":"unfinished"}));
    let before = private.call(json!({"op":"save","text":"# Same\nfirst"}));
    let source = private.0.path().join("library.db");
    let _open = dashtext_core::Store::open(&source).unwrap();
    let migrate = json!({"op":"migrate","source":source});
    assert_eq!(group.call(migrate.clone()), json!({}));
    let new =
        group.call(json!({"op":"save","text":"# Same\nsecond","tags":"work,work","flagged":"1"}));
    assert_eq!(new["tags"], json!(["work"]));
    assert_eq!(new["flagged"], true);
    let hits = group.call(json!({"op":"targets","query":"second"}));
    assert_eq!(hits, json!([new]));
    assert_eq!(
        group.call(json!({"op":"append","id":before["id"],"text":"more"}))["id"],
        before["id"]
    );
    assert!(group.call(migrate)["error"].is_string());
    assert_eq!(
        group.call(json!({"op":"open","id":before["id"]}))["text"],
        "# Same\nfirst\nmore"
    );
    assert_eq!(
        group.call(json!({"op":"open","id":new["id"]}))["text"],
        "# Same\nsecond"
    );
    assert_eq!(group.call(json!({"op":"inbox"}))["pending"], "unfinished");
    assert_eq!(
        private.call(json!({"op":"open","id":before["id"]}))["text"],
        "# Same\nfirst"
    );
}

#[test]
fn separate_return_keeps_the_exact_reply_and_unfinished_capture() {
    let phone = Phone::new();
    let pending = "Unrelated capture  \n";
    let reply = "Cedar test 417 🌱  \r\nMeet in the garden.\n";
    phone.call(json!({"op":"stash","text":pending}));
    let saved = phone.call(json!({"op":"save","text":reply}));
    let reopened = phone.call(json!({"op":"open","id":saved["id"]}));
    assert_eq!(reopened["text"], reply);
    let inbox = phone.call(json!({"op":"inbox"}));
    assert_eq!(inbox["pending"], pending);
    assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
}

#[test]
fn backup_preview_and_restore_support_missing_and_open_libraries() {
    let original = Phone::new();
    let target = Phone::new();
    let source = original.0.path().join("library.db");
    let live = target.0.path().join("library.db");
    original.call(json!({"op":"capture","text":"Recovered"}));
    original.call(json!({"op":"stash","text":"unfinished"}));
    let expected = original.call(json!({"op":"inbox"}));
    let sender = dashtext_core::Store::open(&source).unwrap();
    sender.add_client("old client", &[17; 32]).unwrap();
    let report = target.call(json!({"op":"verifyBackup","source":source}));
    assert!(report["report"].as_str().unwrap().starts_with("1 drafts"));
    assert!(!live.exists());

    let restore = || target.call(json!({"op":"restoreBackup","source":source}));
    assert_eq!(restore(), report);
    assert_eq!(target.call(json!({"op":"inbox"})), expected);
    let opened = dashtext_core::Store::open(&live).unwrap();
    target.call(json!({"op":"stash","text":"different"}));
    let bad = target.0.path().join("bad.db");
    std::fs::write(&bad, b"broken").unwrap();
    for op in ["verifyBackup", "restoreBackup"] {
        assert!(target.call(json!({"op":op,"source":bad}))["error"].is_string());
        assert_eq!(opened.capture_state().unwrap().0, "different");
    }
    assert_eq!(restore(), report);
    assert_eq!(opened.capture_state().unwrap().0, "unfinished");
    assert!(sender.recognizes_client(&[17; 32]).unwrap());
    assert!(!opened.recognizes_client(&[17; 32]).unwrap());
    assert_eq!(target.call(json!({"op":"inbox"})), expected);
}
