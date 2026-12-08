//! Shared helpers for the route tests: an in-memory app, a room app and request builders.

pub(super) use crate::settings::SettingsStore;
pub(super) use crate::state::{AppState, Frame, Shared};
pub(super) use axum::Router;
pub(super) use axum::body::Body;
pub(super) use axum::http::{Request, StatusCode};
pub(super) use serde_json::{Value, json};
pub(super) use tower::ServiceExt;

use super::router;

pub(super) fn app() -> (Router, Shared) {
    let state = AppState::new(space::Space::demo_concourse(), SettingsStore::load(None, None));
    (router(state.clone(), None), state)
}

pub(super) async fn call(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 24).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

pub(super) fn post_json(uri: &str, body: Value) -> Request<Body> {
    Request::post(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

pub(super) fn room_app() -> (Router, Shared) {
    let auth = crate::auth::Auth::new(Some("4821".into()), Some("0000".into()));
    let state = AppState::with_auth(space::Space::demo_concourse(), SettingsStore::load(None, None), auth);
    (router(state.clone(), None), state)
}

/// (status, body, cookie) for a request, optionally with a session cookie and extra headers.
pub(super) async fn call_as(
    app: &Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Option<Value>,
    extra: &[(&str, &str)],
) -> (StatusCode, Value, Option<String>) {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(c) = cookie {
        b = b.header("cookie", format!("flowline_session={c}"));
    }
    for (k, v) in extra {
        b = b.header(*k, *v);
    }
    let req = match body {
        Some(v) => b
            .header("content-type", "application/json")
            .body(Body::from(v.to_string())),
        None => b.body(Body::empty()),
    }
    .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let set = res
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 24).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), set)
}

pub(super) async fn join_as(app: &Router, name: &str, role: &str) -> String {
    let (st, v, set) = call_as(
        app,
        "POST",
        "/api/join",
        None,
        Some(json!({"code": "4821", "name": name, "role": role})),
        &[],
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["name"], name);
    assert_eq!(v["room"], "4821");
    let set = set.expect("join sets a cookie");
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax"), "{set}");
    assert!(!set.contains("Secure"), "plain http must not be Secure: {set}");
    set.split(';')
        .next()
        .unwrap()
        .trim_start_matches("flowline_session=")
        .to_string()
}

pub(super) fn get(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).unwrap()
}

pub(super) fn delete(uri: String) -> Request<Body> {
    Request::delete(uri).body(Body::empty()).unwrap()
}
