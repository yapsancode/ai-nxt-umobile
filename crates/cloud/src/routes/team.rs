//! The floor team: dispatching and acknowledging tasks, joining the room, and health.

use super::common::*;
use crate::auth::{self, ApiErr as ApiError, Ctx, Role};
use crate::state::{Shared, TASK_ZONE, Task, TaskStatus};
use axum::Extension;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse, Response};
use proto::WhatIfId;
use serde_json::{Value, json};

#[derive(serde::Deserialize)]
pub(super) struct DispatchBody {
    #[serde(with = "crate::ids")]
    action: WhatIfId,
}

pub(super) async fn dispatch(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
    Json(b): Json<DispatchBody>,
) -> ApiResult<Task> {
    let mut inner = s.lock();
    inner.note_dispatch();
    let task = Task {
        id: inner.next_task_id,
        action: b.action,
        title: b.action.task_title().to_string(),
        zone: TASK_ZONE.to_string(),
        status: TaskStatus::Sent,
        created: inner.sim.clock(),
        ack: None,
        done: None,
        sent_by: ctx.name.clone(),
        ack_by: None,
        acted_by: None,
    };
    inner.next_task_id += 1;
    inner.tasks.push(task.clone());
    inner.log("dispatch", format!("Sent to floor team: {}", task.title));
    Ok(Json(task))
}

pub(super) async fn get_tasks(State(s): State<Shared>) -> Json<Vec<Task>> {
    Json(s.lock().tasks.clone())
}

/// Move a task to `next` if its current status allows it.
pub(super) fn transition(s: &Shared, who: Option<String>, id: u32, next: TaskStatus) -> ApiResult<Task> {
    use TaskStatus::*;
    let mut inner = s.lock();
    let clock = inner.sim.clock();
    let task = inner
        .tasks
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no task {id}")))?;
    let allowed = match next {
        Acknowledged => task.status == Sent,
        Done => matches!(task.status, Sent | Acknowledged),
        Declined => matches!(task.status, Sent | Acknowledged),
        Sent => false,
    };
    if !allowed {
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!("task {id} is already {:?}", task.status).to_lowercase(),
        ));
    }
    task.status = next;
    task.acted_by = who.clone();
    match next {
        Acknowledged => {
            task.ack = Some(clock);
            task.ack_by = who;
        }
        Done => task.done = Some(clock),
        _ => {}
    }
    let task = task.clone();
    let (kind, text) = match next {
        Acknowledged => ("ack", format!("Floor team acknowledged: {}", task.title)),
        Done => ("done", format!("Floor team done: {}", task.title)),
        _ => ("check", format!("Floor team declined: {}", task.title)),
    };
    inner.log(kind, text);
    if next == Done {
        // The floor changes now; the sim logs the passage and entrance checks itself.
        inner.sim.apply_action(task.action);
        inner.drain();
    }
    Ok(Json(task))
}

pub(super) async fn ack(State(s): State<Shared>, Extension(c): Extension<Ctx>, Path(id): Path<u32>) -> ApiResult<Task> {
    transition(&s, c.name, id, TaskStatus::Acknowledged)
}
pub(super) async fn done(
    State(s): State<Shared>,
    Extension(c): Extension<Ctx>,
    Path(id): Path<u32>,
) -> ApiResult<Task> {
    transition(&s, c.name, id, TaskStatus::Done)
}
pub(super) async fn decline(
    State(s): State<Shared>,
    Extension(c): Extension<Ctx>,
    Path(id): Path<u32>,
) -> ApiResult<Task> {
    transition(&s, c.name, id, TaskStatus::Declined)
}

#[derive(serde::Deserialize)]
pub(super) struct JoinBody {
    code: String,
    name: String,
    role: Role,
}

pub(super) fn me_json(name: &str, role: Role, room: Option<&str>) -> Value {
    json!({ "name": name, "role": role, "room": room })
}

/// Open a session. The code is the only secret; the cookie it sets is HttpOnly.
pub(super) async fn join(
    State(s): State<Shared>,
    headers: HeaderMap,
    Json(b): Json<JoinBody>,
) -> Result<Response, ApiError> {
    let (token, name) = s.auth.join(&b.code, &b.name, b.role)?;
    let body = Json(me_json(&name, b.role, s.auth.room()));
    Ok((
        AppendHeaders([(header::SET_COOKIE, auth::set_cookie(&token, &headers))]),
        body,
    )
        .into_response())
}

pub(super) async fn me(State(s): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    if s.auth.room().is_none() {
        return Ok(Json(me_json("This device", Role::Manager, None)));
    }
    s.auth
        .whoami(&auth::token_from(&headers).unwrap_or_default())
        .map(|(n, r)| Json(me_json(&n, r, s.auth.room())))
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "join required"))
}

pub(super) async fn leave(State(s): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(t) = auth::token_from(&headers) {
        s.auth.leave(&t);
    }
    (
        AppendHeaders([(header::SET_COOKIE, auth::clear_cookie(&headers))]),
        Json(json!({ "ok": true })),
    )
        .into_response()
}

/// Public. Never carries the room code.
pub(super) async fn health(State(s): State<Shared>) -> Response {
    (
        AppendHeaders([(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"))]),
        Json(json!({
            "ok": true,
            "room_required": s.auth.room_required(),
            "started_at": s.auth.started_at,
            "devices": s.auth.devices().len(),
        })),
    )
        .into_response()
}

pub(super) async fn health_options() -> Response {
    (
        StatusCode::NO_CONTENT,
        AppendHeaders([
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            (header::ACCESS_CONTROL_ALLOW_METHODS, "GET, OPTIONS"),
            (header::ACCESS_CONTROL_ALLOW_HEADERS, "content-type"),
        ]),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    #[tokio::test]
    async fn dispatch_ack_done_applies_the_action() {
        let (app, state) = app();
        let (st, t) = call(&app, post_json("/api/dispatch", json!({"action": "open_lane_2"}))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(t["status"], "sent");
        assert_eq!(t["zone"], "checkout_a");
        let id = t["id"].as_u64().unwrap();
        let (_, t) = call(&app, post_json(&format!("/api/tasks/{id}/ack"), json!({}))).await;
        assert_eq!(t["status"], "acknowledged");
        assert!(!state.lock().sim.controls().lane2);
        let (_, t) = call(&app, post_json(&format!("/api/tasks/{id}/done"), json!({}))).await;
        assert_eq!(t["status"], "done");
        assert!(state.lock().sim.controls().lane2, "done applies the action");
        let (st, _) = call(&app, post_json(&format!("/api/tasks/{id}/decline"), json!({}))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let (st, _) = call(&app, post_json("/api/tasks/999/ack", json!({}))).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn open_mode_needs_no_join() {
        let (app, _) = app();
        let (st, v, _) = call_as(&app, "GET", "/api/me", None, None, &[]).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["role"], "manager");
        assert!(v["room"].is_null());
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/scenario",
            None,
            Some(json!({"preset": "spot"})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, _, _) = call_as(&app, "POST", "/api/settings", None, Some(json!({})), &[]).await;
        assert_eq!(st, StatusCode::OK, "settings need no PIN in open mode");
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/join",
            None,
            Some(json!({"code":"1","name":"x","role":"staff"})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "no room to join");
    }

    #[tokio::test]
    async fn room_requires_a_session_and_the_right_code() {
        let (app, _) = room_app();
        for (m, u) in [
            ("GET", "/api/space"),
            ("GET", "/api/tasks"),
            ("POST", "/api/scenario"),
            ("GET", "/api/stream"),
        ] {
            let (st, v, _) = call_as(&app, m, u, None, if m == "POST" { Some(json!({})) } else { None }, &[]).await;
            assert_eq!(st, StatusCode::UNAUTHORIZED, "{m} {u}");
            assert_eq!(v["error"], "join required");
        }
        let (st, _, _) = call_as(&app, "GET", "/api/me", None, None, &[]).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        let (st, _, set) = call_as(
            &app,
            "POST",
            "/api/join",
            None,
            Some(json!({"code": "9999", "name": "Eve", "role": "manager"})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert!(set.is_none(), "a wrong code sets no cookie");
        let (st, _, _) = call_as(&app, "GET", "/api/space", Some("deadbeef"), None, &[]).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "a made-up token is refused");
    }

    #[tokio::test]
    async fn join_cookie_is_secure_behind_https_and_leave_clears_it() {
        let (app, _) = room_app();
        let (_, _, set) = call_as(
            &app,
            "POST",
            "/api/join",
            None,
            Some(json!({"code": "4821", "name": "Tuan", "role": "manager"})),
            &[("x-forwarded-proto", "https")],
        )
        .await;
        assert!(set.unwrap().contains("; Secure"));
        let tok = join_as(&app, "Tuan", "manager").await;
        let (st, v, _) = call_as(&app, "GET", "/api/me", Some(&tok), None, &[]).await;
        assert_eq!((st, v["name"].as_str()), (StatusCode::OK, Some("Tuan")));
        let (_, _, set) = call_as(&app, "POST", "/api/leave", Some(&tok), Some(json!({})), &[]).await;
        assert!(set.unwrap().contains("Max-Age=0"));
        let (st, _, _) = call_as(&app, "GET", "/api/me", Some(&tok), None, &[]).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "leaving ends the session");
    }

    #[tokio::test]
    async fn staff_can_ack_a_task_but_not_steer_the_floor() {
        let (app, state) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let aina = join_as(&app, "Aina", "staff").await;
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/scenario",
            Some(&aina),
            Some(json!({"preset": "spot"})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        for (m, u) in [
            ("POST", "/api/dispatch"),
            ("POST", "/api/plan"),
            ("POST", "/api/recommend"),
            ("GET", "/api/whatif"),
            ("GET", "/api/settings"),
            ("GET", "/api/evaluation"),
        ] {
            let (st, _, _) = call_as(
                &app,
                m,
                u,
                Some(&aina),
                if m == "POST" { Some(json!({})) } else { None },
                &[("x-admin-pin", "0000")],
            )
            .await;
            assert_eq!(st, StatusCode::FORBIDDEN, "staff {m} {u}");
        }
        let (st, _, _) = call_as(&app, "GET", "/api/tasks", Some(&aina), None, &[]).await;
        assert_eq!(st, StatusCode::OK);

        let (st, t, _) = call_as(
            &app,
            "POST",
            "/api/dispatch",
            Some(&boss),
            Some(json!({"action": "open_lane_2"})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(t["sent_by"], "Tuan");
        let id = t["id"].as_u64().unwrap();
        let (st, t, _) = call_as(
            &app,
            "POST",
            &format!("/api/tasks/{id}/ack"),
            Some(&aina),
            Some(json!({})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            (t["ack_by"].as_str(), t["acted_by"].as_str()),
            (Some("Aina"), Some("Aina"))
        );
        let (_, t, _) = call_as(
            &app,
            "POST",
            &format!("/api/tasks/{id}/done"),
            Some(&aina),
            Some(json!({})),
            &[],
        )
        .await;
        assert_eq!(t["status"], "done");
        assert!(state.lock().sim.controls().lane2);
    }

    #[tokio::test]
    async fn health_is_public_and_never_has_the_code() {
        let (app, _) = room_app();
        let res = app
            .clone()
            .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()["access-control-allow-origin"], "*");
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(!text.contains("4821"), "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            (v["ok"].clone(), v["room_required"].clone()),
            (json!(true), json!(true))
        );
        assert!(v["started_at"].is_string() && v["devices"] == 0);
        let (st, _, _) = call_as(&app, "OPTIONS", "/api/health", None, None, &[]).await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        // /api/me with a bad session must not leak the code either
        let (_, v, _) = call_as(&app, "GET", "/api/me", None, None, &[]).await;
        assert!(!v.to_string().contains("4821"));
    }
}
