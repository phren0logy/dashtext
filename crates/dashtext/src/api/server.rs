use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use axum::Router;
use axum::body::to_bytes;
use axum::extract::Request;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use dashtext_core::Receipt;
use dashtext_core::Store;
use http::StatusCode;
use http::header;
use serde_json::json;
use sha2::Digest as _;
use sha2::Sha256;
use tokio::sync::Semaphore;

use crate::instance;
use crate::paths::Paths;

const MAX_BODY: usize = 1024 * 1024;

struct Service {
    store: Mutex<Store>,
    paths: Paths,
    slots: Arc<Semaphore>,
}

pub(super) fn serve(store: Store, paths: Paths, port: u16) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        eprintln!(
            "Dashtext capture listening at http://{}/api/drafts",
            listener.local_addr()?
        );
        let state = Arc::new(Service {
            store: Mutex::new(store),
            paths,
            slots: Arc::new(Semaphore::new(16)),
        });
        let router = Router::new()
            .route("/api/drafts", post(submit))
            .route("/api/connection", get(connection))
            .with_state(state);
        axum::serve(listener, router).await
    })?;
    Ok(())
}

fn reply(status: StatusCode, value: &serde_json::Value) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        value.to_string(),
    )
        .into_response()
}

struct Failure(StatusCode, &'static str);
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let mut response = reply(self.0, &json!({"error":self.1}));
        if self.0 == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                http::HeaderValue::from_static("Bearer"),
            );
        }
        if self.0 == StatusCode::TOO_MANY_REQUESTS {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, http::HeaderValue::from_static("60"));
        }
        response
    }
}

const UNAUTHORIZED: Failure = Failure(StatusCode::UNAUTHORIZED, "A valid bearer token is required");
const UNAVAILABLE: Failure = Failure(
    StatusCode::SERVICE_UNAVAILABLE,
    "Library busy or unavailable",
);
const UNSUPPORTED: Failure = Failure(
    StatusCode::UNSUPPORTED_MEDIA_TYPE,
    "Use JSON, text/plain or a URL-encoded form",
);

fn bearer(headers: &http::HeaderMap) -> Result<[u8; 32], Failure> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let (scheme, token) = values
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split_once(' '))
        .ok_or(UNAUTHORIZED)?;
    if values.next().is_some()
        || !scheme.eq_ignore_ascii_case("bearer")
        || !token.starts_with("dt_")
        || token.len() != 46
    {
        return Err(UNAUTHORIZED);
    }
    Ok(Sha256::digest(token.as_bytes()).into())
}

async fn authenticate(
    state: &Arc<Service>,
    headers: &http::HeaderMap,
) -> Result<[u8; 32], Failure> {
    let digest = bearer(headers)?;
    let auth = Arc::clone(state);
    let known = tokio::task::spawn_blocking(move || {
        auth.store
            .lock()
            .map_err(|_poisoned| UNAVAILABLE)?
            .recognizes_client(&digest)
            .map_err(|_err| UNAVAILABLE)
    })
    .await
    .map_err(|_join| UNAVAILABLE)??;
    if !known {
        return Err(UNAUTHORIZED);
    }
    Ok(digest)
}

// Pair without sending page data, reading drafts or creating a test draft.
async fn connection(
    State(state): State<Arc<Service>>,
    headers: http::HeaderMap,
) -> Result<Response, Failure> {
    let _permit = Arc::clone(&state.slots)
        .try_acquire_owned()
        .map_err(|_busy| UNAVAILABLE)?;
    authenticate(&state, &headers).await?;
    Ok(reply(StatusCode::OK, &json!({"connected":true})))
}

async fn submit(State(state): State<Arc<Service>>, request: Request) -> Result<Response, Failure> {
    let _permit = Arc::clone(&state.slots)
        .try_acquire_owned()
        .map_err(|_busy| UNAVAILABLE)?;
    let (parts, body) = request.into_parts();
    let digest = authenticate(&state, &parts.headers).await?;
    let kind = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .ok_or(UNSUPPORTED)?
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        kind.as_str(),
        "application/json" | "text/plain" | "application/x-www-form-urlencoded"
    ) {
        return Err(UNSUPPORTED);
    }
    let mut keys = parts.headers.get_all("idempotency-key").iter();
    let key = keys.next().map(http::HeaderValue::as_bytes);
    if keys.next().is_some()
        || key.is_some_and(|k| k.is_empty() || k.len() > 128 || !k.iter().all(u8::is_ascii_graphic))
    {
        return Err(Failure(StatusCode::BAD_REQUEST, "Invalid Idempotency-Key"));
    }
    let key = key.map(|k| Sha256::digest(k).into());
    let bytes = tokio::time::timeout(Duration::from_secs(10), to_bytes(body, MAX_BODY))
        .await
        .map_err(|_timeout| Failure(StatusCode::REQUEST_TIMEOUT, "Capture timed out"))?
        .map_err(|_err| Failure(StatusCode::PAYLOAD_TOO_LARGE, "Send at most 1 MiB"))?;
    let submission = super::payload::parse(&kind, &bytes)
        .map_err(|why| Failure(StatusCode::BAD_REQUEST, why))?;
    let fingerprint = Sha256::new()
        .chain_update(kind.as_bytes())
        .chain_update([0])
        .chain_update(&bytes)
        .finalize()
        .into();
    let receipt = tokio::task::spawn_blocking(move || {
        let receipt = state
            .store
            .lock()
            .map_err(|_poisoned| UNAVAILABLE)?
            .submit(&digest, submission, key.as_ref(), &fingerprint)
            .map_err(|_err| UNAVAILABLE)?;
        if matches!(receipt, Receipt::Created(_)) {
            crate::widget::emit(Some("inbox"), None);
            instance::notify(&state.paths, instance::Request::Reload);
        }
        Ok(receipt)
    })
    .await
    .map_err(|_join| UNAVAILABLE)??;
    match receipt {
        Receipt::Created(id) => Ok(reply(StatusCode::CREATED, &json!({"id":id.to_string()}))),
        Receipt::Duplicate(id) => Ok(reply(
            StatusCode::OK,
            &json!({"id":id.to_string(),"duplicate":true}),
        )),
        Receipt::Unauthorized => Err(UNAUTHORIZED),
        Receipt::Conflict => Err(Failure(
            StatusCode::CONFLICT,
            "This key already identified another request",
        )),
        Receipt::Limited => Err(Failure(
            StatusCode::TOO_MANY_REQUESTS,
            "Capture limit reached",
        )),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    fn post_text(token: &str, text: &str) -> Request {
        Request::post("/api/drafts")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header("Idempotency-Key", "unique")
            .body(Body::from(text.to_owned()))
            .expect("request")
    }

    #[test]
    fn handler_rejects_revoked_tokens_and_conflicts_without_exposing_content() {
        let dir = tempfile::tempdir().expect("dir");
        let paths = Paths::in_dir(dir.path());
        let store = Store::open(&paths.library()).expect("open");
        let token = crate::api::create_token(&store, "Reader").expect("create");
        let state = Arc::new(Service {
            store: Mutex::new(store),
            paths,
            slots: Arc::new(Semaphore::new(4)),
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let check = |token: &str| {
            let headers = post_text(token, "").into_parts().0.headers;
            rt.block_on(connection(State(Arc::clone(&state)), headers))
                .into_response()
                .status()
        };
        assert_eq!(check("invalid"), StatusCode::UNAUTHORIZED);
        assert_eq!(check(&token), StatusCode::OK);
        assert!(
            state
                .store
                .lock()
                .expect("db")
                .recent_captures()
                .expect("events")
                .is_empty()
        );
        let send = |request| {
            rt.block_on(async {
                let response = submit(State(Arc::clone(&state)), request)
                    .await
                    .into_response();
                let status = response.status();
                let bytes = to_bytes(response.into_body(), 4096)
                    .await
                    .expect("response body");
                let body = serde_json::from_slice::<serde_json::Value>(&bytes).expect("json");
                assert!(!body.to_string().contains("private note"));
                (status, body)
            })
        };
        assert_eq!(
            send(post_text("unknown", "private note")).0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(post_text(&token, &"x".repeat(MAX_BODY + 1))).0,
            StatusCode::PAYLOAD_TOO_LARGE
        );
        let (status, created) = send(post_text(&token, "private note"));
        assert_eq!(status, StatusCode::CREATED);
        let (status, duplicate) = send(post_text(&token, "private note"));
        assert_eq!(status, StatusCode::OK);
        assert_eq!(created["id"], duplicate["id"]);
        assert_eq!(send(post_text(&token, "changed")).0, StatusCode::CONFLICT);
        let store = state.store.lock().expect("db");
        let events = store.recent_captures().expect("events");
        assert_eq!(events.len(), 1);
        assert_eq!(events.first().expect("event").client, "Reader");
        assert!(store.revoke_client(1).expect("revoke"));
        assert!(store.recent_captures().expect("revoked").is_empty());
        drop(store);
        assert_eq!(check(&token), StatusCode::UNAUTHORIZED);
        assert_eq!(
            send(post_text(&token, "private note")).0,
            StatusCode::UNAUTHORIZED
        );
    }
}
