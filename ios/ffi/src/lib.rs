//! Stateless C boundary. Swift serializes requests off the main thread.
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::path::Path;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Scope;
use dashtext_core::Sort;
use dashtext_core::Store;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Inbox,
    Open {
        id: String,
    },
    Stash {
        text: String,
    },
    Capture {
        text: String,
    },
    Edit {
        id: String,
        hash: String,
        text: String,
    },
}

fn document(d: &Draft) -> Value {
    json!({"id": d.id().to_string(), "text": d.content(), "hash": d.content_hash()})
}

fn execute(path: &Path, request: Request) -> Result<Value, Box<dyn std::error::Error>> {
    let store = Store::open(path)?;
    Ok(match request {
        Request::Inbox => {
            let items: Vec<_> = store.drafts(Scope::Inbox, Sort::default())?.iter().map(|d| {
                json!({"id":d.id().to_string(), "title":d.title().chars().take(120).collect::<String>(),
                       "preview":d.preview(140), "modified":d.modified_at().as_millis()})
            }).collect();
            json!({"items":items, "pending":store.capture_state()?.0})
        }
        Request::Open { id } => {
            let draft = store
                .draft(id.parse::<DraftId>()?)?
                .ok_or("Draft unavailable.")?;
            document(&draft)
        }
        Request::Stash { text } => {
            store.stash_capture(&text, "", false)?;
            json!({})
        }
        Request::Capture { text } => {
            if text.trim().is_empty() {
                return Err("Enter some text first.".into());
            }
            document(&store.commit_capture(&text, "", false)?)
        }
        Request::Edit { id, hash, text } => {
            document(&store.replace_content_if_hash(id.parse()?, &hash, &text)?)
        }
    })
}

/// # Safety
/// Inputs must be valid NUL-terminated UTF-8 strings for this call.
/// Release the returned pointer exactly once using dashtext_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dashtext_request(
    path: *const c_char,
    input: *const c_char,
) -> *mut c_char {
    let reply = std::panic::catch_unwind(|| -> Result<Value, Box<dyn std::error::Error>> {
        if path.is_null() || input.is_null() {
            return Err("Missing request.".into());
        }
        // SAFETY: The caller keeps both strings alive for this call.
        let path = unsafe { CStr::from_ptr(path) }.to_str()?;
        // SAFETY: Same input lifetime contract as path.
        let input = unsafe { CStr::from_ptr(input) };
        execute(Path::new(path), serde_json::from_slice(input.to_bytes())?)
    });
    let response = match reply {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => json!({"error": error.to_string()}),
        Err(_) => json!({"error": "Library operation failed."}),
    };
    CString::new(response.to_string()).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// # Safety
/// Pass only a live pointer returned by dashtext_request, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dashtext_free(reply: *mut c_char) {
    if !reply.is_null() {
        // SAFETY: Ownership transfers back to Rust once per reply.
        drop(unsafe { CString::from_raw(reply) });
    }
}
