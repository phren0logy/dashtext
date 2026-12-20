//! Swift serializes library requests off the main thread.
#[cfg(feature = "phone-sync")]
#[path = "../../../crates/dashtext/src/sync"]
mod sync {
    mod exchange;
    mod merge;
    mod round;
    mod tombstones;
    include!("phone.rs");
}

#[unsafe(no_mangle)]
pub extern "C" fn dashtext_sync_available() -> bool {
    cfg!(all(
        feature = "phone-sync",
        target_os = "ios",
        not(target_abi = "sim"),
        not(test)
    )) && std::env::var("DASHTEXT_SYNC_OFF").as_deref() != Ok("1")
}

// Arm a single foreground request before queuing it. An interrupt during
// discovery or before the worker starts must also prevent a later connection.
#[unsafe(no_mangle)]
pub extern "C" fn dashtext_begin_sync() {
    #[cfg(feature = "phone-sync")]
    sync::ACTIVE.store(true, std::sync::atomic::Ordering::Release);
}

#[unsafe(no_mangle)]
pub extern "C" fn dashtext_interrupt() {
    #[cfg(feature = "phone-sync")]
    sync::ACTIVE.store(false, std::sync::atomic::Ordering::Release);
    #[cfg(feature = "phone-sync")]
    if let Some(node) = sync::NODE.get() {
        node.interrupt();
    }
}

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::path::Path;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Folder;
use dashtext_core::Scope;
use dashtext_core::SearchQuery;
use dashtext_core::Store;
use dashtext_core::parse_tags;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Review {
        #[serde(flatten)]
        pair: dashtext_core::Comparison,
        choice: Option<dashtext_core::ReviewChoice>,
    },
    Filter {
        query: String,
        cards: std::collections::BTreeMap<String, dashtext_core::collection::Card>,
    },
    Discover {
        name: String,
        prefix: String,
    },
    #[cfg(feature = "phone-sync")]
    Sync {
        peer: Option<String>,
        private: Option<std::path::PathBuf>,
    },
    #[serde(rename = "verifyBackup")]
    VerifyBackup {
        source: std::path::PathBuf,
    },
    #[serde(rename = "restoreBackup")]
    RestoreBackup {
        source: std::path::PathBuf,
    },
    Migrate {
        source: std::path::PathBuf,
    },
    Targets {
        query: String,
    },
    Inbox {
        #[serde(default)]
        scope: Scope,
        #[serde(default)]
        query: String,
    },
    Tags,
    Retag {
        id: String,
        original: String,
        tags: String,
    },
    Organize {
        id: String,
        action: Action,
    },
    Open {
        id: String,
    },
    Stash {
        text: String,
    },
    Save {
        text: String,
        #[serde(default)]
        tags: String,
        #[serde(default)]
        flagged: String,
    },
    Append {
        id: String,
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

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Flag,
    Unflag,
    Archive,
    Unarchive,
}

fn summary(d: &Draft) -> Value {
    json!({
        "id": d.id().to_string(),
        "title": d.title().chars().take(120).collect::<String>(),
        "preview": d.preview(140),
        "modified": d.modified_at().as_millis(),
        "archived": d.folder() == Folder::Archive,
        "flagged": d.is_flagged(),
        "tags": d.tags(),
    })
}

fn document(d: &Draft) -> Value {
    json!({"id": d.id().to_string(), "text": d.content(), "hash": d.content_hash()})
}

fn execute(path: &Path, request: Request) -> Result<Value, Box<dyn std::error::Error>> {
    if let Request::Filter { query, cards } = request {
        let mut catalog = dashtext_core::collection::Catalog::default();
        for (name, card) in cards {
            catalog.insert(name, card);
        }
        return Ok(json!({
            "names": catalog.search(&query),
            "suggestions": catalog.suggestions(&query),
        }));
    }
    if let Request::Discover { name, prefix } = request {
        return Ok(serde_json::to_value(
            dashtext_core::collection::Card::read(&name, &prefix),
        )?);
    }
    if let Request::Migrate { source } = request {
        // Use SQLite backup for committed WAL pages. Never overwrite a group library.
        Store::backup_library(&source, path)?;
        return Ok(json!({}));
    }
    if let Request::VerifyBackup { source } = request {
        return Ok(json!({"report": Store::verify_library(&source)?.to_string()}));
    }
    if let Request::RestoreBackup { source } = request {
        return Ok(json!({"report": Store::restore_library(&source, path)?.to_string()}));
    }
    let store = Store::open_with_migration_backup(path)?;
    Ok(match request {
        #[cfg(feature = "phone-sync")]
        Request::Sync { peer, private } => {
            if !dashtext_sync_available() {
                return Err("Sync is disabled on this build.".into());
            }
            sync::request(
                path,
                private.as_deref().ok_or("Missing private directory.")?,
                &store,
                peer.as_deref(),
            )?
        }
        Request::Filter { .. }
        | Request::VerifyBackup { .. }
        | Request::RestoreBackup { .. }
        | Request::Migrate { .. }
        | Request::Discover { .. } => {
            return Err("Invalid request.".into());
        }
        Request::Targets { query } => {
            let drafts = store.search(Scope::All, &SearchQuery::parse(&query), 30)?;
            Value::Array(drafts.iter().map(summary).collect())
        }
        Request::Inbox { scope, query } => {
            if scope == Scope::Trash {
                return Err("Unsupported folder.".into());
            }
            let drafts = store.search(scope, &SearchQuery::parse(&query), usize::MAX)?;
            let items: Vec<_> = drafts.iter().map(summary).collect();
            json!({"items":items, "pending":store.capture_state()?.0})
        }
        Request::Tags => json!(store.tags()?),
        Request::Retag { id, original, tags } => {
            // Apply only the user's changes so unrelated incoming tags survive.
            let before = parse_tags(&original);
            let after = parse_tags(&tags);
            let added: Vec<_> = after
                .iter()
                .filter(|t| !before.contains(t))
                .cloned()
                .collect();
            let removed: Vec<_> = before
                .iter()
                .filter(|t| !after.contains(t))
                .cloned()
                .collect();
            if !added.is_empty() || !removed.is_empty() {
                store.edit_tags(id.parse()?, &added, &removed)?;
            }
            json!({})
        }
        Request::Organize { id, action } => {
            let id = id.parse()?;
            if !store.draft(id)?.is_some_and(|d| Scope::All.contains(&d)) {
                return Err("Draft unavailable.".into());
            }
            match action {
                Action::Flag => store.set_flagged(id, true)?,
                Action::Unflag => store.set_flagged(id, false)?,
                Action::Archive => store.move_to(id, Folder::Archive)?,
                Action::Unarchive => store.move_to(id, Folder::Inbox)?,
            };
            json!({})
        }
        Request::Open { id } => {
            let draft = store
                .draft(id.parse::<DraftId>()?)?
                .filter(|draft| Scope::All.contains(draft))
                .ok_or("Draft unavailable.")?;
            document(&draft)
        }
        Request::Stash { text } => {
            store.stash_capture(&text, "", false)?;
            json!({})
        }
        Request::Review { pair, choice } => {
            let copy = choice
                .map(|c| store.decide(&pair, c))
                .transpose()?
                .flatten();
            json!({"eligible":pair.eligible(), "choice":store.reviewed(&pair)?, "copy":copy.as_ref().map(document)})
        }
        Request::Save {
            text,
            tags,
            flagged,
        } => {
            if text.trim().is_empty() {
                return Err("Enter some text first.".into());
            }
            // Incoming shares must leave an unfinished Quick Capture intact.
            summary(&store.create_tagged(&text, Folder::Inbox, flagged == "1", &tags)?)
        }
        Request::Append { id, text } => {
            if text.trim().is_empty() {
                return Err("Enter some text first.".into());
            }
            let draft = store
                .draft(id.parse()?)?
                .filter(|d| Scope::All.contains(d))
                .ok_or("Draft unavailable.")?;
            let mut combined = draft.content().to_owned();
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str(&text);
            summary(&store.replace_content_if_hash(draft.id(), &draft.content_hash(), &combined)?)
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

#[test]
fn discovery_never_opens_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("absent.db");
    let result = execute(
        &path,
        Request::Discover {
            name: "file.md".into(),
            prefix: "---\ntype: Note\ntitle: Pilot\ntags: [work]\n---\nprivate".into(),
        },
    )
    .unwrap();
    assert_eq!(
        result,
        json!({"title":"Pilot","tags":["work"],"status":"stable","replacement":null})
    );
    let query = json!({"op":"filter","query":"pilot #WORK","cards":{"file.md":result,"other.md":{"title":"Pilot","tags":[]}}});
    assert_eq!(
        execute(&path, serde_json::from_value(query).unwrap()).unwrap(),
        json!({"names":["file.md"], "suggestions":[{"tag":"work", "count":1, "query":"pilot #work "}]})
    );
    assert!(!path.exists());
}

#[test]
fn reviewing_an_exact_pair_records_one_local_decision() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("private.db");
    let mut input = json!({"op":"review","folder":"local","name":"proposal.md","source":"source.md","original":"a","text":"---\nstatus: draft\nsources:\n  - resource: ./source.md\n---\nb"});
    let request = |value: &Value| execute(&path, serde_json::from_value(value.clone()).unwrap());
    assert!(request(&input).unwrap()["choice"].is_null());
    input["choice"] = json!("revise");
    let result = request(&input).unwrap();
    assert_eq!(result["choice"], "revise");
    assert_eq!(result["copy"]["text"], input["text"]);
    assert!(request(&input).is_err());
    input["choice"] = json!("reopen");
    assert!(request(&input).unwrap()["choice"].is_null());
    input["choice"] = json!("reject");
    assert!(request(&input).unwrap()["copy"].is_null());
}
