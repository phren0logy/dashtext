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
