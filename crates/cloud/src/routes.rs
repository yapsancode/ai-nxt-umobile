//! REST + SSE routes: exactly the endpoints listed at the bottom of `web/src/api/types.ts`.

use crate::ai;
use crate::auth::{self, ApiErr as ApiError, Ctx, Role};
use crate::settings::{PRESETS, Settings, SettingsUpdate};
use crate::state::{Shared, Task, TaskStatus};
use crate::telegram::{Delivery, DispatchNotice};
use axum::Extension;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use proto::{WhatIf, WhatIfId};
use serde::Serialize;
use serde_json::{Value, json};
use sim::{Controls, Evaluation, HistoryEvent, Preset, ScenarioEvent};
use std::convert::Infallible;
use std::path::PathBuf;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::services::{ServeDir, ServeFile};

/// Horizon and seeds for the live what-if (10 min ahead, two seeded forks per option).
const HORIZON_S: f64 = 600.0;
const SEEDS: [u64; 2] = [1, 2];

#[derive(Serialize)]
pub struct SettingsTest {
    pub ok: bool,
    pub latency_ms: u64,
    pub model: String,
    pub message: String,
}

#[derive(Serialize)]
struct DataKept {
    stored: Vec<&'static str>,
    never_stored: Vec<&'static str>,
    retention: Vec<&'static str>,
}

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}
fn internal(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, msg.into())
}

type ApiResult<T> = Result<Json<T>, ApiError>;

pub fn router(state: Shared, dist: Option<PathBuf>) -> Router {
    let durable = axum::middleware::from_fn_with_state(state.clone(), durable_response);
    let api = Router::new()
        .route("/space", get(get_space))
        .route("/sites", get(get_sites))
        .route("/site", post(post_site))
        .route("/stream", get(stream))
        .route(
            "/scenario",
            get(get_scenario).merge(post(post_scenario).route_layer(durable.clone())),
        )
        .route("/whatif", get(get_whatif))
        .route("/recommend", post(recommend))
        .route("/dispatch", post(dispatch).route_layer(durable.clone()))
        .route("/tasks", get(get_tasks))
        .route("/tasks/{id}/ack", post(ack).route_layer(durable.clone()))
        .route("/tasks/{id}/done", post(done).route_layer(durable.clone()))
        .route("/tasks/{id}/decline", post(decline).route_layer(durable))
        .route("/history", get(get_history))
        .route("/evaluation", get(get_evaluation))
        .route("/settings", get(get_settings).post(post_settings))
        .route("/settings/test", post(test_settings))
        .route("/ai/providers", get(async || Json(PRESETS)))
        .route("/ai/team", get(team_models))
        .route("/data-kept", get(data_kept))
        .route("/plan", post(post_plan))
        .route("/health", get(health).options(health_options))
        .route("/join", post(join))
        .route("/me", get(me))
        .route("/leave", post(leave))
        .fallback(|| async { ApiError(StatusCode::NOT_FOUND, "unknown endpoint".into()) })
        // Added last so it wraps every route above (join/me/leave/health are let through inside).
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth::guard));
    let app = Router::new().nest("/api", api).with_state(state);
    match dist {
        // SPA: unknown paths serve index.html so client-side routes survive a refresh.
        Some(d) => app.fallback_service(ServeDir::new(&d).fallback(ServeFile::new(d.join("index.html")))),
        None => app.route(
            "/",
            get(|| async { "Flowline API is running. Start the dashboard with: cd web && npm run dev" }),
        ),
    }
}

/// Incident writes are acknowledged only after their history is on disk (when recording).
async fn durable_response(
    State(s): State<Shared>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let failure = || {
        ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Cannot save incident history; check the host disk and refresh before retrying".into(),
        )
        .into_response()
    };
    if s.flush().await.is_err() {
        return failure();
    }
    let mut res = next.run(req).await;
    let notice = res.extensions_mut().remove::<DispatchNotice>();
    if res.status().is_success() && s.flush().await.is_err() {
        if let Some(notice) = notice {
            notice.set_delivery(&s, Delivery::Unconfirmed);
        }
        return failure();
    }
    if let Some(notice) = notice {
        tokio::spawn(notice.deliver(s));
    }
    res
}

async fn get_space(State(s): State<Shared>) -> Json<space::Space> {
    Json(s.space())
}

/// One built-in site as the site picker lists it.
#[derive(Serialize)]
struct SiteInfo {
    id: String,
    name: String,
    width_m: f64,
    depth_m: f64,
    /// Staffed tills a supervisor can open.
    tills: usize,
    self_checkouts: usize,
    /// The site the live floor is running now.
    active: bool,
}

fn site_info(sp: &space::Space, active: &str) -> SiteInfo {
    let (tills, self_checkouts) = sp.till_counts();
    SiteInfo {
        id: sp.id.clone(),
        name: sp.name.clone(),
        width_m: sp.width_m,
        depth_m: sp.depth_m,
        tills,
        self_checkouts,
        active: sp.id == active,
    }
}

async fn get_sites(State(s): State<Shared>) -> Json<Vec<SiteInfo>> {
    let active = s.space().id;
    Json(
        space::Space::SITE_IDS
            .iter()
            .filter_map(|id| space::Space::by_id(id))
            .map(|sp| site_info(&sp, &active))
            .collect(),
    )
}

#[derive(serde::Deserialize)]
struct SiteBody {
    id: String,
}

/// Manager only (staff are refused by the guard): reset the live floor to another site.
async fn post_site(State(s): State<Shared>, Json(b): Json<SiteBody>) -> ApiResult<SiteInfo> {
    let sp = s.switch_site(b.id.trim()).map_err(bad)?;
    Ok(Json(site_info(&sp, &sp.id)))
}

/// Counts this stream as a connected device until it is dropped.
struct StreamGuard {
    state: Shared,
    key: String,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.state.auth.stream_closed(&self.key);
    }
}

async fn stream(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    s.auth.stream_opened(&ctx.key);
    let guard = StreamGuard {
        state: s.clone(),
        key: ctx.key,
    };
    let frames = BroadcastStream::new(s.tx.subscribe()).filter_map(move |r| {
        let _held = &guard;
        // A lagging client just skips frames.
        r.ok()
            .map(|json| Ok(Event::default().event("frame").data(json.as_str())))
    });
    Sse::new(frames).keep_alive(KeepAlive::default())
}

async fn get_scenario(State(s): State<Shared>) -> Json<Controls> {
    Json(s.lock().sim.controls().clone())
}

async fn post_scenario(State(s): State<Shared>, Json(body): Json<Value>) -> ApiResult<Controls> {
    let obj = body.as_object().ok_or_else(|| bad("expected a JSON object"))?;
    let preset = match obj.get("preset").filter(|v| !v.is_null()) {
        Some(v) => Some(
            serde_json::from_value::<Preset>(v.clone()).map_err(|_| bad("unknown preset (observe|spot|respond)"))?,
        ),
        None => None,
    };
    let event = match obj.get("event").filter(|v| !v.is_null()) {
        Some(v) => Some(
            serde_json::from_value::<ScenarioEvent>(v.clone())
                .map_err(|_| bad("unknown event (rush|stationary_group|camera_drop|staff_break)"))?,
        ),
        None => None,
    };
    let reset = obj.get("reset").and_then(Value::as_bool).unwrap_or(false);

    let mut inner = s.lock();
    let max_tills = inner.sim.max_tills();
    // Merge the supplied control fields onto the current controls.
    let mut merged = serde_json::to_value(inner.sim.controls()).map_err(|e| internal(e.to_string()))?;
    for (k, v) in obj {
        if let Some(slot) = merged.get_mut(k.as_str()) {
            *slot = v.clone();
        }
    }
    let merged: Controls = serde_json::from_value(merged).map_err(|e| bad(format!("invalid controls: {e}")))?;
    if !(0.1..=20.0).contains(&merged.speed) {
        return Err(bad("speed must be between 0.1 and 20"));
    }
    if [
        merged.checkout_per_min,
        merged.passers_per_min,
        merged.service_s,
        merged.walk_speed,
    ]
    .iter()
    .any(|v| !v.is_finite() || *v < 0.0)
    {
        return Err(bad("rates, service_s and walk_speed must be non-negative numbers"));
    }
    if merged.service_s <= 0.0 || merged.walk_speed <= 0.0 {
        return Err(bad("service_s and walk_speed must be above 0"));
    }
    if merged.tills < 1 || merged.tills > max_tills {
        return Err(bad(format!("tills must be between 1 and {max_tills} for this site")));
    }

    if reset {
        inner.reset();
    }
    if &merged != inner.sim.controls() {
        inner.sim.set_controls(merged);
    }
    if let Some(p) = preset {
        inner.sim.apply_preset(p);
    }
    if let Some(e) = event {
        inner.sim.trigger(e);
    }
    inner.drain();
    Ok(Json(inner.sim.controls().clone()))
}

/// Run the what-if on a clone so the live floor is untouched and the lock is released.
async fn compute_whatif(s: &Shared) -> Result<(sim::Snapshot, WhatIf), ApiError> {
    let (clone, snap) = {
        let inner = s.lock();
        (inner.sim.clone(), inner.sim.snapshot())
    };
    let w = tokio::task::spawn_blocking(move || sim::whatif(&clone, HORIZON_S, &SEEDS))
        .await
        .map_err(|e| internal(format!("what-if failed: {e}")))?;
    Ok((snap, w))
}

/// Owner planning: run the next N minutes with no action and with each response, side by side.
/// CPU-bound (~0.2-3 s), so it runs on the blocking pool against a clone of the live floor.
/// With `from: live`, plans start from a frozen copy of the floor; `recopy: true` (or no copy yet)
/// takes a fresh one. The response carries `copied_at`, the clock of that copy.
async fn post_plan(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
    Json(body): Json<Value>,
) -> ApiResult<Value> {
    // one plan at a time per visitor, 20 a minute; released when this handler returns
    let _slot = auth::plan_slot(&s, &ctx.key)?;
    let recopy = body.get("recopy").and_then(Value::as_bool).unwrap_or(false);
    let req: sim::plan::PlanRequest =
        serde_json::from_value(body).map_err(|e| bad(format!("bad plan request: {e}")))?;
    if !(5.0..=30.0).contains(&req.minutes) {
        return Err(bad("minutes must be between 5 and 30"));
    }
    let space = s.space();
    let max_tills = space.till_counts().0 as u32;
    if req.lanes < 1 || req.lanes > max_tills {
        return Err(bad(format!("lanes must be between 1 and {max_tills} for this site")));
    }
    let live = s.snapshot_for(&ctx.key, recopy);
    let copied_at = live.clock();
    let r = tokio::task::spawn_blocking(move || sim::plan::plan(&space, Some(&live), &req))
        .await
        .map_err(|e| internal(format!("plan failed: {e}")))?;
    // action ids on the wire use the contract spelling
    let mut v = serde_json::to_value(&r).map_err(|e| internal(e.to_string()))?;
    for run in ["baseline", "suggested"] {
        v[run]["action"] = Value::from(r_action(&r, run).id_str());
    }
    if let Some(others) = v.get_mut("others").and_then(Value::as_array_mut) {
        for (o, src) in others.iter_mut().zip(&r.others) {
            o["action"] = Value::from(src.action.id_str());
        }
    }
    v["copied_at"] = Value::from(copied_at);
    Ok(Json(v))
}

fn r_action(r: &sim::plan::PlanResult, run: &str) -> proto::WhatIfId {
    if run == "baseline" {
        r.baseline.action
    } else {
        r.suggested.action
    }
}

async fn get_whatif(State(s): State<Shared>) -> ApiResult<Value> {
    Ok(Json(crate::ids::whatif_json(&compute_whatif(&s).await?.1)))
}

#[derive(serde::Deserialize)]
struct AdviceBody {
    // Older tabs may still send a private key. Require a refresh before using the team's quota.
    personal: Option<serde::de::IgnoredAny>,
}

fn require_team_connection(personal: Option<serde::de::IgnoredAny>) -> Result<(), ApiError> {
    if personal.is_some() {
        return Err(bad("Refresh Flowline to use the shared team connection"));
    }
    Ok(())
}

async fn recommend(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
    body: Option<Json<AdviceBody>>,
) -> ApiResult<ai::Recommendation> {
    require_team_connection(body.and_then(|b| b.0.personal))?;
    if !s
        .auth
        .rate_ok(&ctx.key, "recommend", 5, std::time::Duration::from_secs(60))
    {
        return Err(ApiError::busy());
    }
    let cfg = s.settings().ai_config();
    let (snap, w) = compute_whatif(&s).await?;
    let rec = ai::recommend(&s.http, &cfg, &snap, &w).await;
    let source = match rec.source {
        ai::Source::Hy4 => "hy4",
        ai::Source::Api => rec.model.as_deref().unwrap_or("API"),
        ai::Source::Codebuddy => "codebuddy",
        ai::Source::Fallback => "fallback",
    };
    s.lock()
        .log("check", format!("Recommendation ({source}): {}", rec.title));
    Ok(Json(rec))
}

#[derive(serde::Deserialize)]
struct DispatchBody {
    #[serde(with = "crate::ids")]
    action: WhatIfId,
    personal: Option<serde::de::IgnoredAny>,
}

async fn dispatch(State(s): State<Shared>, Extension(ctx): Extension<Ctx>, Json(b): Json<DispatchBody>) -> Response {
    if let Err(e) = require_team_connection(b.personal) {
        return e.into_response();
    }
    let config = s.settings().ai_config();
    let mut inner = s.lock();
    inner.note_dispatch();
    let task = Task {
        id: inner.next_task_id,
        action: b.action,
        title: b.action.task_title().to_string(),
        zone: inner.sim.layout.queue_zone_id.clone(),
        status: TaskStatus::Sent,
        telegram: s.telegram.as_ref().map(|_| Delivery::Pending),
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
    inner.log("dispatch", format!("Sent to floor team: {}", task.title));
    let mut response = Json(&task).into_response();
    if s.telegram.is_some() {
        let brief = inner
            .floor_alerts
            .queue_brief(task.action, inner.sim.t(), std::time::Instant::now());
        response
            .extensions_mut()
            .insert(DispatchNotice::new(&task, &inner.sim, brief, config));
    }
    response
}

async fn get_tasks(State(s): State<Shared>) -> Json<Vec<Task>> {
    Json(s.lock().tasks.clone())
}

/// Move a task to `next` if its current status allows it.
fn transition(s: &Shared, who: Option<String>, id: u32, next: TaskStatus) -> ApiResult<Task> {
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
        inner.sim.apply_task(task.id, task.action);
        inner.drain();
    }
    Ok(Json(task))
}

async fn ack(State(s): State<Shared>, Extension(c): Extension<Ctx>, Path(id): Path<u32>) -> ApiResult<Task> {
    transition(&s, c.name, id, TaskStatus::Acknowledged)
}
async fn done(State(s): State<Shared>, Extension(c): Extension<Ctx>, Path(id): Path<u32>) -> ApiResult<Task> {
    transition(&s, c.name, id, TaskStatus::Done)
}
async fn decline(State(s): State<Shared>, Extension(c): Extension<Ctx>, Path(id): Path<u32>) -> ApiResult<Task> {
    transition(&s, c.name, id, TaskStatus::Declined)
}

async fn get_history(State(s): State<Shared>) -> Json<Vec<HistoryEvent>> {
    let mut inner = s.lock();
    inner.drain();
    Json(inner.history.clone())
}

async fn get_evaluation(State(s): State<Shared>) -> ApiResult<Evaluation> {
    let space = s.space();
    let cached = s.lock().evals.get(&space.id).cloned();
    let mut ev = match cached {
        Some(e) => e,
        None => {
            // ~2 s of CPU; computed once per site, then cached.
            let id = space.id.clone();
            let e = tokio::task::spawn_blocking(move || sim::evaluate(&space, &[1, 2, 3]))
                .await
                .map_err(|e| internal(format!("evaluation failed: {e}")))?;
            s.lock().evals.insert(id, e.clone());
            e
        }
    };
    // The one number that is not simulated: measured from live use.
    ev.operator_decision_s = s.lock().operator_decision_s();
    Ok(Json(ev))
}

#[derive(serde::Deserialize)]
struct JoinBody {
    code: String,
    name: String,
    role: Role,
}

fn me_json(name: &str, role: Role, room: Option<&str>) -> Value {
    json!({ "name": name, "role": role, "room": room })
}

/// Open a session. The code is the only secret; the cookie it sets is HttpOnly.
async fn join(State(s): State<Shared>, headers: HeaderMap, Json(b): Json<JoinBody>) -> Result<Response, ApiError> {
    let (token, name) = s.auth.join(&b.code, &b.name, b.role)?;
    let body = Json(me_json(&name, b.role, s.auth.room()));
    Ok((
        AppendHeaders([(header::SET_COOKIE, auth::set_cookie(&token, &headers))]),
        body,
    )
        .into_response())
}

async fn me(State(s): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    if s.auth.room().is_none() {
        return Ok(Json(me_json("This device", Role::Manager, None)));
    }
    s.auth
        .whoami(&auth::token_from(&headers).unwrap_or_default())
        .map(|(n, r)| Json(me_json(&n, r, s.auth.room())))
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "join required"))
}

async fn leave(State(s): State<Shared>, headers: HeaderMap) -> Response {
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
async fn health(State(s): State<Shared>) -> Response {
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

async fn health_options() -> Response {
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

async fn get_settings(State(s): State<Shared>) -> Json<Settings> {
    Json(s.settings().public())
}

/// Managers can read the shared model choices before unlocking the host's settings.
async fn team_models(State(s): State<Shared>) -> Json<Value> {
    let cfg = s.settings().public();
    let api_ready = cfg.engine != crate::settings::Engine::Off && cfg.api_key_set;
    let advice_ready = api_ready || cfg.engine == crate::settings::Engine::Codebuddy;
    Json(json!({
        "telegram_model": api_ready.then_some(cfg.fast_model),
        "recommendation_model": advice_ready.then_some(cfg.deep_model),
        "editable": s.auth.team_settings_editable(),
    }))
}

async fn post_settings(State(s): State<Shared>, Json(u): Json<SettingsUpdate>) -> ApiResult<Settings> {
    s.settings().update(u).map(Json).map_err(bad)
}

async fn test_settings(State(s): State<Shared>) -> Json<SettingsTest> {
    let cfg = s.settings().ai_config();
    Json(ai::test_connection(&s.http, &cfg).await)
}

async fn data_kept(State(s): State<Shared>) -> Json<DataKept> {
    Json(DataKept {
        stored: if s.recording() {
            vec![
                "SQLite on the demo host: scenario events, alerts, staff actions and passage/entrance checks",
                "Simulated zone counts every 5 simulation seconds; one numeric heat grid every 10",
            ]
        } else {
            vec!["Live scenario history in memory only"]
        },
        never_stored: vec![
            "Video or camera images",
            "Faces or any biometric data",
            "Names, phone numbers or payment data",
        ],
        retention: if s.recording() {
            vec![
                "Raw counts and grids expire after 30 days, checked on startup and sampling",
                "Incident history stays in the local database; the dashboard shows up to 500 recent events",
            ]
        } else {
            vec!["History ends when the server stops"]
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsStore;
    use crate::state::{AppState, Frame};
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    fn app() -> (Router, Shared) {
        let state = AppState::new(space::Space::demo_concourse(), SettingsStore::load(None, None));
        (router(state.clone(), None), state)
    }

    async fn call(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 24).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    fn post_json(uri: &str, body: Value) -> Request<Body> {
        Request::post(uri)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    #[tokio::test]
    async fn space_endpoint() {
        let (app, _) = app();
        let (st, v) = call(&app, Request::get("/api/space").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        assert!(v["width_m"].as_f64().unwrap() > 0.0);
        assert!(v["zones"].as_array().unwrap().len() >= 3);
    }

    #[tokio::test]
    async fn only_incident_writes_flush_pending_history() {
        struct TempDir(PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let tmp = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = TempDir(tmp.join(format!("flowline-route-scope-{}", getrandom::u64().unwrap())));
        std::fs::create_dir(&dir.0).unwrap();
        let path = dir.0.join("test.sqlite3");
        let archive = store::Archive::open(&path, true).await.unwrap();
        let observer = store::Archive::open(&path, true).await.unwrap();
        let state = AppState::configured(
            space::Space::demo_concourse(),
            SettingsStore::load(None, None),
            auth::Auth::open(),
            Some(archive),
            Vec::new(),
            None,
        );
        // No simulation loop: only a route's durability layer can flush this marker.
        state.lock().log("check", "scope probe".into());
        let app = router(state, None);
        for req in [
            Request::get("/api/scenario").body(Body::empty()).unwrap(),
            post_json("/api/settings", json!({})),
            post_json("/api/leave", json!({})),
        ] {
            let uri = req.uri().clone();
            assert_eq!(call(&app, req).await.0, StatusCode::OK);
            assert!(
                observer.history(10).await.unwrap().is_empty(),
                "{uri} flushed the archive"
            );
        }
        assert_eq!(
            call(&app, post_json("/api/scenario", json!({}))).await.0,
            StatusCode::OK
        );
        assert!(
            observer
                .history(10)
                .await
                .unwrap()
                .iter()
                .any(|e| e.text == "scope probe")
        );
    }

    #[tokio::test]
    async fn scenario_preset_and_merge() {
        let (app, state) = app();
        let (st, v) = call(&app, post_json("/api/scenario", json!({"preset": "spot"}))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["checkout_per_min"], 12.0);
        let (_, v) = call(&app, post_json("/api/scenario", json!({"link": "wifi", "speed": 5}))).await;
        assert_eq!(v["link"], "wifi");
        assert_eq!(v["checkout_per_min"], 12.0, "untouched fields persist");
        let (st, v) = call(&app, post_json("/api/scenario", json!({"preset": "nope"}))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(v["error"].is_string());
        assert!(!state.lock().history.is_empty(), "preset is logged");
    }

    #[tokio::test]
    async fn dispatch_ack_done_applies_the_action() {
        let (app, state) = app();
        let (st, t) = call(&app, post_json("/api/dispatch", json!({"action": "open_lane_2"}))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(t["status"], "sent");
        assert!(t.get("telegram").is_none());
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
    async fn automatic_telegram_alerts_follow_the_shared_floor_without_dispatch() {
        use crate::telegram::Telegram;
        use std::time::Duration;
        use tokio::time::timeout;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let endpoint = format!("{base}/sendMessage");
        let (sent, mut messages) = tokio::sync::mpsc::unbounded_channel();
        let release = std::sync::Arc::new(tokio::sync::Notify::new());
        let gate = release.clone();
        let mock = Router::new().route(
            "/sendMessage",
            post(move |Json(payload): Json<Value>| {
                let gate = gate.clone();
                let sent = sent.clone();
                async move {
                    assert_eq!(payload["chat_id"], -42);
                    let text = payload["text"].as_str().unwrap().to_owned();
                    let slow = text.contains("Could someone watch");
                    sent.send(text).unwrap();
                    if slow {
                        gate.notified().await;
                    }
                    Json(json!({"ok":true}))
                }
            }),
        );
        let mock = mock.route(
            "/v1/chat/completions",
            post(|Json(request): Json<Value>| async move {
                assert_eq!(request["model"], "staff-test-model");
                let facts: Value = serde_json::from_str(request["messages"][1]["content"].as_str().unwrap()).unwrap();
                let lead = match facts["event"].as_str().unwrap() {
                    "forecast" => "Could someone watch {area}?",
                    "check" => "Please check {area} in person.",
                    "clear" => "People can get through {area} again.",
                    // An unapproved intervention must fall back to the verified blockage notice.
                    _ => "Open another till at {area}.",
                };
                let message = json!({"message":format!("{lead}\n{{details}}")}).to_string();
                Json(json!({"choices":[{"message":{"content":message}}]}))
            }),
        );
        let mut team = SettingsStore::load(None, None);
        team.update(SettingsUpdate {
            base_url: Some(format!("{base}/v1")),
            api_key: Some("mock-key".into()),
            fast_model: Some("staff-test-model".into()),
            ..Default::default()
        })
        .unwrap();
        let bot = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        let state = AppState::configured(
            space::Space::demo_concourse(),
            team,
            auth::Auth::open(),
            None,
            vec![],
            Some(Telegram::new(endpoint, -42).unwrap()),
        );
        let app = router(state.clone(), None);
        let settings = json!({"preset":"spot","paused":true,"seed":42});
        assert_eq!(call(&app, post_json("/api/scenario", settings)).await.0, StatusCode::OK);
        {
            let mut floor = state.lock();
            floor.sim.heat_enabled = false;
            while !floor.sim.forecast().spill_in_s.is_some_and(|s| s > 0.0 && s < 180.0) {
                assert!(floor.sim.t() < 180.0);
                floor.advance(5);
            }
        }
        let run = tokio::spawn(crate::state::run_sim_loop(state.clone()));
        let limit = Duration::from_secs(5);
        // The bot receives the forecast without anyone connected to SSE.
        let first = timeout(limit, messages.recv()).await.unwrap().unwrap();
        assert!(first.starts_with("SCENARIO · Could someone watch the line at Checkout A?"));
        assert!(first.contains("could reach the walkway") && first.contains("Wording by staff-test-model"));
        let mut frames = state.tx.subscribe();
        let mut wait_for_frame = async |target: f64| {
            timeout(limit, async {
                loop {
                    let json = frames.recv().await.unwrap();
                    let f: Value = serde_json::from_str(&json).unwrap();
                    if f["t"].as_f64().unwrap() >= target - 0.001 {
                        break;
                    }
                }
            })
            .await
            .unwrap();
        };
        let blocked_at = {
            let mut floor = state.lock();
            while floor.sim.alert_level() < proto::AlertLevel::Alert {
                assert!(floor.sim.t() < 360.0);
                floor.advance(5);
            }
            floor.sim.t()
        };
        // The first bot API call is still in flight; the dashboard can already see the blockage.
        wait_for_frame(blocked_at).await;
        release.notify_one();
        let blocked = timeout(limit, messages.recv()).await.unwrap().unwrap();
        assert!(blocked.contains("The queue is blocking the walkway") && blocked.ends_with("Built-in wording"));
        assert!(!blocked.contains("Open another till"));
        assert_eq!(
            call(&app, post_json("/api/scenario", json!({"event":"camera_drop"})))
                .await
                .0,
            StatusCode::OK
        );
        state.lock().advance(170);
        let check = timeout(limit, messages.recv()).await.unwrap().unwrap();
        assert!(
            check.contains("Please check the affected areas in person") && check.contains("last update 17 seconds ago")
        );
        assert_eq!(
            call(&app, post_json("/api/scenario", json!({"preset":"respond"})))
                .await
                .0,
            StatusCode::OK
        );
        let clear_at = {
            let mut floor = state.lock();
            // Let the camera recover and both routes clear, then observe a continuous clear interval.
            floor.advance(4000);
            assert!(floor.sim.passage_grade().los < proto::Los::D && floor.sim.entrance_grade().los < proto::Los::D);
            floor.sim.t()
        };
        wait_for_frame(clear_at).await;
        for _ in 0..3 {
            let t = {
                let mut floor = state.lock();
                floor.advance(50);
                floor.sim.t()
            };
            wait_for_frame(t).await;
        }
        let cleared = timeout(limit, messages.recv()).await.unwrap().unwrap();
        assert!(
            cleared.contains("People can get through the walkway and entrance again.")
                && cleared.contains("walkway and entrance have both been clear")
        );
        assert!(messages.try_recv().is_err());
        assert!(state.lock().tasks.is_empty());
        run.abort();
        bot.abort();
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
    async fn telegram_dispatch_tracks_bot_confirmation_and_ack_done_are_silent() {
        use crate::telegram::Telegram;
        use tokio::time::{Duration, timeout};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let endpoint = format!("{base}/bot123:test/sendMessage");
        let (sent, mut messages) = tokio::sync::mpsc::unbounded_channel();
        let mock = Router::new().route(
            "/bot123:test/sendMessage",
            post(move |Json(payload): Json<Value>| {
                let sent = sent.clone();
                async move {
                    let first = payload["text"].as_str().unwrap().contains("Task #1 ");
                    sent.send(payload).unwrap();
                    Json(json!({ "ok": first }))
                }
            }),
        );
        let (calls, mut prompts) = tokio::sync::mpsc::unbounded_channel();
        let mock = mock.route(
            "/v1/chat/completions",
            post(move |headers: HeaderMap, Json(payload): Json<Value>| {
                let calls = calls.clone();
                async move {
                    let context: Value =
                        serde_json::from_str(payload["messages"][1]["content"].as_str().unwrap()).unwrap();
                    let current = if context["approved_action"] == "fold_line" {
                        "Evacuate the store"
                    } else {
                        "{waiting} shoppers are in line"
                    };
                    let content =
                        json!({"current":current,"outlook":"the line could reach {projected}","detail":"throughput"});
                    calls
                        .send((
                            headers[header::AUTHORIZATION].clone(),
                            payload["model"].clone(),
                            context,
                        ))
                        .unwrap();
                    Json(json!({"choices":[{"message":{"content":content.to_string()}}]}))
                }
            }),
        );
        let mock_server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        let mut settings = SettingsStore::load(None, None);
        settings
            .update(SettingsUpdate {
                base_url: Some(format!("{base}/v1")),
                api_key: Some("host-model-key".into()),
                ..Default::default()
            })
            .unwrap();
        let state = AppState::configured(
            space::Space::demo_concourse(),
            settings,
            auth::Auth::open(),
            None,
            Vec::new(),
            Some(Telegram::new(endpoint, -1234567890).unwrap()),
        );
        let app = router(state.clone(), None);
        for (id, expected) in [(1, "sent"), (2, "unconfirmed"), (3, "unconfirmed")] {
            if id == 2 {
                let mut floor = state.lock();
                floor.sim.trigger(ScenarioEvent::CameraDrop);
                floor.advance(170);
            }
            if id == 3 {
                state.lock().advance(300); // Camera has recovered.
            }
            let action = if id == 3 {
                WhatIfId::FoldLine
            } else {
                WhatIfId::OpenLane2
            };
            let body = json!({"action": action.id_str()});
            // Publish the latest observation as the shared sim loop would before a dispatch.
            state.lock().receive_frame(true, std::time::Instant::now());
            let (status, task) = call(&app, post_json("/api/dispatch", body)).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(task["telegram"], "pending");
            let payload = timeout(Duration::from_secs(3), messages.recv()).await.unwrap().unwrap();
            assert_eq!(payload["chat_id"], -1234567890_i64);
            let text = payload["text"].as_str().unwrap();
            assert!(text.contains("SCENARIO") && text.contains(action.task_title()));
            assert_eq!(text.contains("in 3 minutes"), id != 2);
            assert_eq!(text.contains("Last update was"), id == 2);
            assert_eq!(text.contains("shoppers are in line"), id == 1);
            assert_eq!(text.contains("Queue brief · hy4-flash"), id == 1);
            assert!(!text.contains("model-key"));
            assert_eq!(text.contains("Queue brief · built-in"), id != 1);
            assert!(!text.contains("Evacuate"));
            if id == 2 {
                assert!(prompts.try_recv().is_err(), "stale counts must bypass the model");
            } else {
                let (authorization, model, facts) = prompts.try_recv().unwrap();
                assert_eq!(model, "hy4-flash");
                assert_eq!(authorization, "Bearer host-model-key");
                assert_eq!(facts["approved_action"], action.id_str());
                assert_eq!(facts.as_object().unwrap().len(), 6);
                assert_eq!(facts["waiting"].as_u64(), Some(state.lock().sim.queue_len() as u64));
            }
            timeout(Duration::from_secs(3), async {
                loop {
                    let (_, tasks) = call(&app, Request::get("/api/tasks").body(Body::empty()).unwrap()).await;
                    let t = tasks.as_array().unwrap().last().unwrap();
                    if t["telegram"] == expected {
                        assert_eq!(t["status"], "sent");
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            for step in ["ack", "done"] {
                assert_eq!(
                    call(&app, post_json(&format!("/api/tasks/{id}/{step}"), json!({})))
                        .await
                        .0,
                    StatusCode::OK
                );
            }
        }
        assert!(messages.try_recv().is_err());
        mock_server.abort();
    }

    #[tokio::test]
    async fn whatif_uses_contract_ids() {
        let (app, _) = app();
        let (st, v) = call(&app, Request::get("/api/whatif").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let ids: Vec<&str> = v["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["do_nothing", "open_lane_2", "fold_line", "reroute"]);
    }

    #[tokio::test]
    async fn settings_never_return_the_key() {
        let (app, _) = app();
        let (_, v) = call(
            &app,
            post_json("/api/settings", json!({"api_key": "sk-supersecret-0123456789"})),
        )
        .await;
        assert_eq!(v["api_key_set"], true);
        assert!(!v.to_string().contains("supersecret"));
        let (_, v) = call(&app, Request::get("/api/settings").body(Body::empty()).unwrap()).await;
        assert_eq!(v["api_key_hint"], "sk-…6789");
        assert!(v.get("api_key").is_none());
    }

    #[tokio::test]
    async fn managers_share_the_host_model_and_old_private_overrides_are_rejected() {
        let (app, state) = room_app();
        let a = join_as(&app, "A", "manager").await;
        let b = join_as(&app, "B", "manager").await;
        let staff = join_as(&app, "C", "staff").await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let (tx, mut calls) = tokio::sync::mpsc::unbounded_channel();
        let upstream = Router::new().route("/v1/chat/completions", post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let tx = tx.clone();
            async move {
                tx.send((headers[header::AUTHORIZATION].clone(), body["model"].clone())).unwrap();
                Json(json!({"choices":[{"message":{"content":r#"{"move":"open_lane_2","reason":"A queue is forming"}"#}}]}))
            }
        }));
        let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
        state
            .settings()
            .update(SettingsUpdate {
                base_url: Some(base),
                api_key: Some("shared-test-key".into()),
                deep_model: Some("team-model".into()),
                ..Default::default()
            })
            .unwrap();
        for (session, body) in [(&a, None), (&b, Some(json!({"personal":null})))] {
            let (st, rec, _) = call_as(&app, "POST", "/api/recommend", Some(session), body, &[]).await;
            assert_eq!(st, StatusCode::OK);
            assert_eq!(rec["source"], "api");
            assert_eq!(rec["model"], "team-model");
            assert!(!rec.to_string().contains("shared-test-key"));
            let (auth, called_model) = calls.recv().await.unwrap();
            assert_eq!(auth, "Bearer shared-test-key");
            assert_eq!(called_model, "team-model");
        }
        assert_eq!(
            call_as(&app, "POST", "/api/settings", Some(&staff), Some(json!({})), &[])
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        for route in ["/api/recommend", "/api/dispatch"] {
            let old_body = json!({"action":"open_lane_2","personal":{"api_key":"old-tab-key"}});
            let (status, _, _) = call_as(&app, "POST", route, Some(&a), Some(old_body), &[]).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }
        assert!(state.lock().tasks.is_empty());
        assert!(calls.try_recv().is_err());
        server.abort();
    }

    // ---- rooms, roles, sessions ----

    fn room_app() -> (Router, Shared) {
        let auth = crate::auth::Auth::new(Some("4821".into()), Some("0000".into()));
        let state = AppState::with_auth(space::Space::demo_concourse(), SettingsStore::load(None, None), auth);
        (router(state.clone(), None), state)
    }

    /// (status, body, cookie) for a request, optionally with a session cookie and extra headers.
    async fn call_as(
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

    async fn join_as(app: &Router, name: &str, role: &str) -> String {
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
    async fn settings_need_the_admin_pin() {
        let (app, _) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let (st, _, _) = call_as(&app, "GET", "/api/settings", Some(&boss), None, &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/settings",
            Some(&boss),
            Some(json!({})),
            &[("x-admin-pin", "1111")],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/settings",
            Some(&boss),
            Some(json!({"provider":"gemini","api_key":"team-fixture-private-key"})),
            &[("x-admin-pin", "0000")],
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let teammate = join_as(&app, "Maya", "manager").await;
        let (st, summary, _) = call_as(&app, "GET", "/api/ai/team", Some(&teammate), None, &[]).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            summary,
            json!({"telegram_model":"gemini-4-hydrogen","recommendation_model":"gemini-4-hydrogen","editable":true})
        );

        // a room without FLOWLINE_ADMIN_PIN: read-only
        let auth = crate::auth::Auth::new(Some("4821".into()), None);
        let state = AppState::with_auth(space::Space::demo_concourse(), SettingsStore::load(None, None), auth);
        let app = router(state, None);
        let boss = join_as(&app, "Tuan", "manager").await;
        let (st, _, _) = call_as(&app, "GET", "/api/settings", Some(&boss), None, &[]).await;
        assert_eq!(st, StatusCode::OK);
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/settings",
            Some(&boss),
            Some(json!({})),
            &[("x-admin-pin", "0000")],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }

    fn plan_body() -> Value {
        json!({"from": "live", "situation": "as_now", "crowd_pct": 0, "lanes": 1, "minutes": 5, "recopy": false})
    }

    #[tokio::test]
    async fn manager_can_plan_and_snapshots_are_per_session() {
        let (app, state) = room_app();
        let a = join_as(&app, "Tuan", "manager").await;
        let b = join_as(&app, "Mei", "manager").await;
        let (st, ra, _) = call_as(&app, "POST", "/api/plan", Some(&a), Some(plan_body()), &[]).await;
        assert_eq!(st, StatusCode::OK, "{ra}");
        let a_at = ra["copied_at"].as_str().unwrap().to_string();
        state.lock().advance(600); // one minute of sim time
        let (st, rb, _) = call_as(&app, "POST", "/api/plan", Some(&b), Some(plan_body()), &[]).await;
        assert_eq!(st, StatusCode::OK, "{rb}");
        assert_ne!(rb["copied_at"].as_str().unwrap(), a_at, "B copied later than A");
        // A keeps its own frozen copy; a recopy takes a new one
        let (_, ra2, _) = call_as(&app, "POST", "/api/plan", Some(&a), Some(plan_body()), &[]).await;
        assert_eq!(ra2["copied_at"].as_str().unwrap(), a_at);
        let mut again = plan_body();
        again["recopy"] = json!(true);
        let (_, ra3, _) = call_as(&app, "POST", "/api/plan", Some(&a), Some(again), &[]).await;
        assert_ne!(ra3["copied_at"].as_str().unwrap(), a_at);
        assert_eq!(state.snapshot_count(), 2);
    }

    #[test]
    fn snapshots_are_capped_and_oldest_goes_first() {
        let state = AppState::new(space::Space::demo_concourse(), SettingsStore::load(None, None));
        for i in 0..(crate::state::MAX_SNAPSHOTS + 5) {
            state.snapshot_for(&format!("k{i}"), false);
        }
        assert_eq!(state.snapshot_count(), crate::state::MAX_SNAPSHOTS);
    }

    #[tokio::test]
    async fn recommend_is_rate_limited() {
        let (app, state) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        // the settings engine is off in tests, so the built-in fallback answers quickly
        state
            .settings()
            .update(crate::settings::SettingsUpdate {
                engine: Some(crate::settings::Engine::Off),
                ..Default::default()
            })
            .ok();
        let mut codes = Vec::new();
        for _ in 0..6 {
            codes.push(
                call_as(&app, "POST", "/api/recommend", Some(&boss), Some(json!({})), &[])
                    .await
                    .0,
            );
        }
        assert_eq!(codes[5], StatusCode::TOO_MANY_REQUESTS, "{codes:?}");
        assert_eq!(codes[0], StatusCode::OK, "{codes:?}");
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

    #[test]
    fn frame_has_every_contract_key() {
        let sim = sim::Sim::new(space::Space::demo_concourse(), Controls::default());
        let v = serde_json::to_value(Frame::from_sim(&sim, Vec::new())).unwrap();
        for k in [
            "t",
            "clock",
            "scenario",
            "paused",
            "speed",
            "people",
            "lanes_open",
            "barrier",
            "reroute",
            "records",
            "passage",
            "entrance",
            "alert",
            "forecast",
            "queue",
            "link",
            "trend",
            "heat",
            "tasks",
            "devices",
        ] {
            assert!(v.get(k).is_some(), "Frame is missing `{k}`");
        }
        for k in ["mode", "latency_ms", "frame_age_s", "dropped_pct"] {
            assert!(v["link"].get(k).is_some(), "link.{k}");
        }
        assert_eq!(v["scenario"], true);
        assert_eq!(v["barrier"], "straight");
    }
    // ---- sites ----

    #[tokio::test]
    async fn sites_list_and_a_switch_resets_the_floor() {
        let (app, state) = app();
        let (st, v) = call(&app, Request::get("/api/sites").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let ids: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["demo-concourse", "mall-supermarket"]);
        assert_eq!(v[0]["tills"], 2);
        assert_eq!(v[1]["tills"], 6);
        assert_eq!(v[1]["self_checkouts"], 4);
        assert_eq!(
            (v[0]["active"].clone(), v[1]["active"].clone()),
            (json!(true), json!(false))
        );
        assert!(v[1]["width_m"].as_f64().unwrap() > 30.0 && v[1]["depth_m"].as_f64().unwrap() > 30.0);

        // a task, a Simulate copy and some history exist before the switch
        let (_, t) = call(&app, post_json("/api/dispatch", json!({"action": "open_lane_2"}))).await;
        assert_eq!(t["status"], "sent");
        state.snapshot_for("local", false);
        state.lock().advance(100);
        assert_eq!(state.snapshot_count(), 1);

        let (st, v) = call(&app, post_json("/api/site", json!({"id": "mall-supermarket"}))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["id"].clone(), v["active"].clone()),
            (json!("mall-supermarket"), json!(true))
        );
        let (_, sp) = call(&app, Request::get("/api/space").body(Body::empty()).unwrap()).await;
        assert_eq!(sp["id"], "mall-supermarket");
        assert_eq!(sp["assumed_dimensions"], true);
        assert_eq!(sp["service_points"][0]["lanes"].as_array().unwrap().len(), 10);
        assert_eq!(sp["service_points"][0]["lanes"][9]["kind"], "self_checkout");
        let (_, tasks) = call(&app, Request::get("/api/tasks").body(Body::empty()).unwrap()).await;
        assert!(tasks.as_array().unwrap().is_empty(), "tasks cleared");
        assert_eq!(state.snapshot_count(), 0, "Simulate copies cleared");
        {
            let inner = state.lock();
            assert_eq!(inner.sim.t(), 0.0, "floor restarted");
            assert_eq!(inner.sim.lanes_open(), 3);
            assert!(inner.history.iter().all(|h| h.t == 0.0), "old history gone");
            let f = serde_json::to_value(inner.frame()).unwrap();
            assert_eq!(f["site_id"], "mall-supermarket");
            assert_eq!(f["lanes"].as_array().unwrap().len(), 10);
            assert_eq!(f["lanes_open"], 3);
        }
        // presets work on the new site and the controls carry the till count
        let (st, c) = call(&app, post_json("/api/scenario", json!({"preset": "spot"}))).await;
        assert_eq!((st, c["tills"].clone()), (StatusCode::OK, json!(3)));
        let (st, c) = call(&app, post_json("/api/scenario", json!({"tills": 5}))).await;
        assert_eq!(
            (st, c["tills"].clone(), c["lane2"].clone()),
            (StatusCode::OK, json!(5), json!(true))
        );
        let (st, _) = call(&app, post_json("/api/scenario", json!({"tills": 7}))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let (st, _) = call(&app, post_json("/api/site", json!({"id": "nowhere"}))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        // and back
        let (st, _) = call(&app, post_json("/api/site", json!({"id": "demo-concourse"}))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(state.space().id, "demo-concourse");
        let (st, _) = call(&app, post_json("/api/scenario", json!({"tills": 3}))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "the concourse has two tills");
    }

    #[tokio::test]
    async fn only_a_manager_can_switch_the_site() {
        let (app, state) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let aina = join_as(&app, "Aina", "staff").await;
        let body = Some(json!({"id": "mall-supermarket"}));
        let (st, _, _) = call_as(&app, "POST", "/api/site", None, body.clone(), &[]).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        let (st, _, _) = call_as(&app, "POST", "/api/site", Some(&aina), body.clone(), &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert_eq!(state.space().id, "demo-concourse");
        let (st, v, _) = call_as(&app, "GET", "/api/sites", Some(&aina), None, &[]).await;
        assert_eq!((st, v.as_array().map(Vec::len)), (StatusCode::OK, Some(2)));
        let (st, _, _) = call_as(&app, "POST", "/api/site", Some(&boss), body, &[]).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(state.space().id, "mall-supermarket");
        // the room and its sessions survive the switch
        let (st, v, _) = call_as(&app, "GET", "/api/me", Some(&aina), None, &[]).await;
        assert_eq!((st, v["role"].clone()), (StatusCode::OK, json!("staff")));
    }

    #[tokio::test]
    async fn plan_checks_the_till_count_against_the_site() {
        let (app, _) = app();
        let body = |lanes: u32| json!({"from": "fresh", "situation": "normal", "lanes": lanes, "minutes": 5});
        let (st, v) = call(&app, post_json("/api/plan", body(3))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["error"].as_str().unwrap().contains("between 1 and 2"));
        call(&app, post_json("/api/site", json!({"id": "mall-supermarket"}))).await;
        let (st, v) = call(&app, post_json("/api/plan", body(3))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert!(v["situation_label"].as_str().unwrap().contains("3 tills"), "{v}");
        let (st, _) = call(&app, post_json("/api/plan", body(7))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let (st, v) = call(&app, post_json("/api/dispatch", json!({"action": "single_line"}))).await;
        assert_eq!((st, v["action"].clone()), (StatusCode::OK, json!("single_line")));
    }
}
