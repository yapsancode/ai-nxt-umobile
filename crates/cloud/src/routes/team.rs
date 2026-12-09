//! The floor team: dispatching and acknowledging tasks, joining the room, and health.
//! The roster endpoints (who is on shift, where, nearest free person) are in `roster.rs`.

use super::common::*;
use crate::auth::{self, ApiErr as ApiError, Ctx, Role};
use crate::state::{Inner, Shared, TASK_ZONE, Task, TaskState, TaskStatus};
use crate::team::{MemberStatus, pin_for};
use crate::telegram::{Delivery, DispatchNotice};
use axum::Extension;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse, Response};
use proto::WhatIfId;
use serde_json::{Value, json};

#[derive(serde::Deserialize)]
pub(super) struct DispatchBody {
    #[serde(with = "crate::ids")]
    action: WhatIfId,
    /// Team member id. Absent = everyone: the first to accept takes it.
    #[serde(default)]
    assignee: Option<String>,
}

pub(super) async fn dispatch(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
    Json(b): Json<DispatchBody>,
) -> ApiResult<Task> {
    s.sweep_team();
    let config = s.settings().ai_config();
    let telegram_on = s.telegram().is_some();
    let mut inner = s.lock();
    let who = match &b.assignee {
        None => None,
        Some(id) => {
            let m = inner
                .roster
                .get(id)
                .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no team member {id}")))?;
            match m.status {
                MemberStatus::Offline => {
                    return Err(ApiError(StatusCode::CONFLICT, format!("{} is offline", m.name)));
                }
                MemberStatus::OnTask => {
                    return Err(ApiError(
                        StatusCode::CONFLICT,
                        format!("{} is already on a task", m.name),
                    ));
                }
                MemberStatus::Free => Some((m.id.clone(), m.name.clone())),
            }
        }
    };
    // closing: name the checkout the quiet-time advice picked, and put the pin on it
    let closing = (b.action == WhatIfId::CloseLane)
        .then(|| inner.sim.quietest_open())
        .flatten()
        .map(|i| (inner.sim.layout.lane_label(i), inner.sim.layout.lanes[i]));
    if b.action == WhatIfId::CloseLane && closing.is_none() {
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!(
                "Only one {} is open (or the others just opened), so there is none to close.",
                inner.sim.layout.lane_noun()
            ),
        ));
    }
    inner.note_dispatch();
    let pin = match &closing {
        Some((label, pos)) => crate::team::Place {
            label: label.clone(),
            x: (pos[0] * 10.0).round() / 10.0,
            y: (pos[1] * 10.0).round() / 10.0,
        },
        None => pin_for(&inner.sim.space, b.action),
    };
    let title = match &closing {
        Some((label, _)) => format!("Close {label} after the last customer, then restock or help on the floor"),
        None => inner.sim.layout.reword(b.action.task_title()),
    };
    let task = Task {
        id: inner.next_task_id,
        action: b.action,
        title,
        zone: TASK_ZONE.to_string(),
        status: TaskStatus::Sent,
        telegram: telegram_on.then_some(Delivery::Pending),
        state: TaskState::Sent,
        cant_reason: None,
        assignee: who.as_ref().map(|w| w.0.clone()),
        assignee_name: who.as_ref().map(|w| w.1.clone()),
        pin,
        created: inner.sim.clock(),
        ack: None,
        done: None,
        route_check: None,
        sent_by: ctx.name.clone(),
        ack_by: None,
        acted_by: None,
    };
    inner.next_task_id += 1;
    inner.tasks.push(task.clone());
    let text = match &who {
        Some((_, name)) => format!("Sent to {name}: {}", task.title),
        None => format!("Sent to floor team: {}", task.title),
    };
    if let Some((id, _)) = &who
        && let Some(m) = inner.roster.get_mut(id)
    {
        m.status = MemberStatus::OnTask;
        m.task_id = Some(task.id);
        m.task_since = Some(auth::iso_now());
    }
    inner.log("dispatch", text);
    if telegram_on {
        // Same observation the floor alerts use; the message is sent after this reply.
        let brief = inner
            .floor_alerts
            .queue_brief(task.action, inner.sim.t(), std::time::Instant::now())
            .map(|f| f.with_noun(inner.sim.layout.lane_noun()));
        let notice = DispatchNotice::new(&task, &inner.sim, brief, config);
        drop(inner);
        tokio::spawn(notice.deliver(s));
    }
    Ok(Json(task))
}

pub(super) async fn get_tasks(State(s): State<Shared>) -> Json<Vec<Task>> {
    s.sweep_team();
    Json(s.lock().tasks.clone())
}

/// Who is acting on a task.
pub(super) struct Actor {
    pub name: Option<String>,
    /// Their team member id (room mode, staff).
    pub member: Option<String>,
    /// Managers (and the single local user in open mode) may act for anyone.
    pub manager: bool,
}

pub(super) fn actor(s: &Shared, ctx: &Ctx) -> Actor {
    let manager = s.auth.whoami(&ctx.key).map(|(_, r)| r == Role::Manager).unwrap_or(true);
    Actor {
        name: ctx.name.clone(),
        member: s.lock().roster.by_token(&ctx.key).map(|m| m.id.clone()),
        manager,
    }
}

pub(super) enum Step {
    Accept,
    OnWay,
    Done,
    Cant(Option<String>),
}

fn state_word(t: &Task) -> String {
    format!("{:?}", t.status).to_lowercase()
}

/// Move a task one step if its current state allows it.
pub(super) fn transition(s: &Shared, who: &Actor, id: u32, step: Step) -> ApiResult<Task> {
    s.sweep_team();
    let mut guard = s.lock();
    let inner: &mut Inner = &mut guard;
    let clock = inner.sim.clock();
    let task = inner
        .tasks
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no task {id}")))?;
    // first to accept wins: anyone later is told it is taken (not "this task is for ...")
    if matches!(step, Step::Accept) && task.status != TaskStatus::Sent {
        let by = task
            .assignee_name
            .as_deref()
            .map(|n| format!(" by {n}"))
            .unwrap_or_default();
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!("task {id} is already {}{by}", state_word(task)),
        ));
    }
    if let Some(a) = &task.assignee
        && !who.manager
        && who.member.as_deref() != Some(a)
    {
        let name = task.assignee_name.clone().unwrap_or_default();
        return Err(ApiError(StatusCode::FORBIDDEN, format!("This task is for {name}")));
    }
    let allowed = match &step {
        Step::Accept => task.status == TaskStatus::Sent,
        Step::OnWay => task.state == TaskState::Accepted,
        Step::Done | Step::Cant(_) => matches!(task.status, TaskStatus::Sent | TaskStatus::Acknowledged),
    };
    if !allowed {
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!("task {id} is already {}", state_word(task)),
        ));
    }
    if matches!(step, Step::Accept)
        && task.assignee.is_none()
        && let Some(mid) = &who.member
    {
        // first to accept takes an everyone-task, unless they are already busy
        let m = inner.roster.get_mut(mid);
        match m {
            Some(m) if m.task_id.is_some() => {
                return Err(ApiError(
                    StatusCode::CONFLICT,
                    "finish your current task first".to_string(),
                ));
            }
            Some(m) => {
                m.status = MemberStatus::OnTask;
                m.task_id = Some(task.id);
                m.task_since = Some(auth::iso_now());
                task.assignee = Some(m.id.clone());
                task.assignee_name = Some(m.name.clone());
            }
            None => {}
        }
    }
    task.acted_by = who.name.clone();
    match &step {
        Step::Accept => {
            task.status = TaskStatus::Acknowledged;
            task.state = TaskState::Accepted;
            task.ack = Some(clock);
            task.ack_by = who.name.clone();
        }
        Step::OnWay => task.state = TaskState::OnWay,
        Step::Done => {
            task.status = TaskStatus::Done;
            task.state = TaskState::Done;
            task.done = Some(clock);
        }
        Step::Cant(reason) => {
            task.status = TaskStatus::Declined;
            task.state = TaskState::Cant;
            task.cant_reason = reason.clone();
        }
    }
    let task = task.clone();
    if matches!(step, Step::Done | Step::Cant(_))
        && let Some(m) = task.assignee.as_deref().and_then(|a| inner.roster.get_mut(a))
        && m.task_id == Some(task.id)
    {
        m.task_id = None;
        m.task_since = None;
        if m.status == MemberStatus::OnTask {
            m.status = MemberStatus::Free;
        }
    }
    let by = task.assignee_name.clone().unwrap_or_else(|| "Floor team".into());
    let (kind, text) = match &step {
        Step::Accept => ("ack", format!("{by} acknowledged: {}", task.title)),
        Step::OnWay => ("ack", format!("{by} is on the way: {}", task.title)),
        Step::Done => ("done", format!("{by} done: {}", task.title)),
        Step::Cant(r) => (
            "check",
            match r {
                Some(r) => format!("{by} can't: {} ({r})", task.title),
                None => format!("{by} declined: {}", task.title),
            },
        ),
    };
    inner.log(kind, text);
    if matches!(step, Step::Done) {
        // The floor changes now; the sim logs the passage and entrance checks itself.
        inner.sim.apply_task(task.id, task.action);
        inner.drain();
    }
    Ok(Json(task))
}

pub(super) async fn ack(State(s): State<Shared>, Extension(c): Extension<Ctx>, Path(id): Path<u32>) -> ApiResult<Task> {
    transition(&s, &actor(&s, &c), id, Step::Accept)
}
pub(super) async fn on_way(
    State(s): State<Shared>,
    Extension(c): Extension<Ctx>,
    Path(id): Path<u32>,
) -> ApiResult<Task> {
    transition(&s, &actor(&s, &c), id, Step::OnWay)
}
pub(super) async fn done(
    State(s): State<Shared>,
    Extension(c): Extension<Ctx>,
    Path(id): Path<u32>,
) -> ApiResult<Task> {
    transition(&s, &actor(&s, &c), id, Step::Done)
}
/// "Can't": the body may carry `{ "reason": "..." }` (at most 120 characters).
pub(super) async fn decline(
    State(s): State<Shared>,
    Extension(c): Extension<Ctx>,
    Path(id): Path<u32>,
    body: Bytes,
) -> ApiResult<Task> {
    let reason = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("reason")
                .and_then(Value::as_str)
                .map(crate::team::clean_name_long)
        })
        .filter(|r| !r.is_empty());
    transition(&s, &actor(&s, &c), id, Step::Cant(reason))
}

#[derive(serde::Deserialize)]
pub(super) struct JoinBody {
    code: String,
    name: String,
    role: Role,
}

/// `member` is the caller's team member id (staff in a room), else null.
pub(super) fn me_json(name: &str, role: Role, room: Option<&str>, member: Option<&str>) -> Value {
    json!({ "name": name, "role": role, "room": room, "member": member })
}

/// Open a session. The code is the only secret; the cookie it sets is HttpOnly.
pub(super) async fn join(
    State(s): State<Shared>,
    headers: HeaderMap,
    Json(b): Json<JoinBody>,
) -> Result<Response, ApiError> {
    let (token, name) = s.auth.join(&b.code, &b.name, b.role)?;
    // staff become team members (claiming a name the manager typed, if it matches)
    let member = (b.role == Role::Staff)
        .then(|| s.lock().roster.join(&name, &token))
        .flatten();
    let body = Json(me_json(&name, b.role, s.auth.room(), member.as_deref()));
    Ok((
        AppendHeaders([(header::SET_COOKIE, auth::set_cookie(&token, &headers))]),
        body,
    )
        .into_response())
}

pub(super) async fn me(State(s): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    if s.auth.room().is_none() {
        return Ok(Json(me_json("This device", Role::Manager, None, None)));
    }
    let token = auth::token_from(&headers).unwrap_or_default();
    s.auth
        .whoami(&token)
        .map(|(n, r)| {
            let member = s.lock().roster.by_token(&token).map(|m| m.id.clone());
            Json(me_json(&n, r, s.auth.room(), member.as_deref()))
        })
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
    async fn completed_tasks_keep_their_own_recorded_route_checks() {
        let (app, state) = app();
        for action in ["fold_line", "reroute"] {
            let (_, t) = call(&app, post_json("/api/dispatch", json!({ "action": action }))).await;
            let id = t["id"].as_u64().unwrap();
            let (_, done) = call(&app, post_json(&format!("/api/tasks/{id}/done"), json!({}))).await;
            assert!(done.get("route_check").is_none());
            state.lock().advance(200);
        }
        // Lose the passage camera across the first check; the entrance is still observed.
        state.lock().sim.trigger(sim::ScenarioEvent::CameraDrop);
        state.lock().advance(220);
        let (_, tasks) = call(&app, Request::get("/api/tasks").body(Body::empty()).unwrap()).await;
        let first = &tasks[0]["route_check"];
        assert_eq!(first["task_ids"], json!([tasks[0]["id"]]));
        assert!(first["passage"].is_null() && first["entrance"]["los"].is_string());
        assert!(tasks[1].get("route_check").is_none());
        state.lock().advance(2000);
        let frame = serde_json::to_value(state.lock().frame()).unwrap();
        assert_eq!(frame["tasks"][0]["route_check"], *first);
        let second = &frame["tasks"][1]["route_check"];
        assert_eq!(second["task_ids"], json!([tasks[1]["id"]]));
        assert!(second["passage"]["density"].is_number() && second["entrance"]["density"].is_number());
        assert_ne!(first["checked_at"], second["checked_at"]);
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
