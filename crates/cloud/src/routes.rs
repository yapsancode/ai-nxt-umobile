//! REST + SSE routes: exactly the endpoints listed at the bottom of `web/src/api/types.ts`.

use crate::ai;
use crate::auth::{self, ApiErr as ApiError, Ctx, Role};
use crate::settings::{Settings, SettingsUpdate};
use crate::state::{Shared, TASK_ZONE, Task, TaskStatus};
use axum::Extension;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use proto::{WhatIf, WhatIfId};
use serde::Serialize;
use serde_json::{Value, json};
use sim::{Evaluation, HistoryEvent, Preset, ScenarioEvent};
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
    let api = Router::new()
        .route("/space", get(get_space))
        .route("/sites", get(get_sites))
        .route("/site", post(post_site))
        .route("/sites/{id}/space", get(get_site_space))
        .route("/spaces/check", post(check_space))
        .route("/spaces", post(save_space))
        .route("/spaces/{id}", delete(delete_space))
        .route("/stream", get(stream))
        .route("/scenario", get(get_scenario).post(post_scenario))
        .route("/whatif", get(get_whatif))
        .route("/recommend", post(recommend))
        .route("/dispatch", post(dispatch))
        .route("/tasks", get(get_tasks))
        .route("/tasks/{id}/ack", post(ack))
        .route("/tasks/{id}/done", post(done))
        .route("/tasks/{id}/decline", post(decline))
        .route("/history", get(get_history))
        .route("/evaluation", get(get_evaluation))
        .route("/settings", get(get_settings).post(post_settings))
        .route("/settings/test", post(test_settings))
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
    /// Made in the floor-plan editor (can be edited and deleted); built-in sites are templates.
    custom: bool,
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
        custom: !space::Space::is_builtin(&sp.id),
    }
}

async fn get_sites(State(s): State<Shared>) -> Json<Vec<SiteInfo>> {
    let active = s.space().id;
    // the built-in templates first, then the plans made in the editor
    Json(
        space::Space::SITE_IDS
            .iter()
            .map(|id| id.to_string())
            .chain(space::custom_ids())
            .filter_map(|id| space::Space::by_id(&id))
            .map(|sp| site_info(&sp, &active))
            .collect(),
    )
}

/// Any site's floor plan (to open it in the editor).
async fn get_site_space(Path(id): Path<String>) -> ApiResult<space::Space> {
    space::Space::by_id(&id)
        .map(Json)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("There is no floor plan \"{id}\".")))
}

/// Read a floor plan from the request body with a plain message when it is not one.
fn read_space(body: Value) -> Result<space::Space, ApiError> {
    serde_json::from_value(body).map_err(|e| bad(format!("That is not a floor plan Flowline can read ({e}).")))
}

/// Validate a floor plan without saving it.
async fn check_space(Json(body): Json<Value>) -> ApiResult<space::SpaceCheck> {
    Ok(Json(sim::check_space(&read_space(body)?)))
}

/// Save a custom floor plan: a new `custom-<n>` id for an empty or built-in id, an update for a custom
/// id. 400 `{ error, check }` when the check fails.
async fn save_space(State(s): State<Shared>, Json(body): Json<Value>) -> Result<Json<SiteInfo>, Response> {
    let mut sp = read_space(body).map_err(IntoResponse::into_response)?;
    let check = sim::check_space(&sp);
    if !check.ok {
        let msg = check
            .errors
            .first()
            .cloned()
            .unwrap_or_else(|| "This floor plan cannot be simulated yet.".into());
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": msg, "check": check }))).into_response());
    }
    if sp.name.trim().is_empty() {
        sp.name = "My floor plan".into();
    }
    let saved = s.save_space(sp).map_err(|e| internal(e).into_response())?;
    let active = s.space().id;
    Ok(Json(site_info(&saved, &active)))
}

/// Delete a custom floor plan (never the live one, never a built-in one).
async fn delete_space(State(s): State<Shared>, Path(id): Path<String>) -> ApiResult<Value> {
    use crate::state::DeleteError;
    match s.delete_space(&id) {
        Ok(()) => Ok(Json(json!({ "ok": true }))),
        Err(DeleteError::Unknown) => Err(ApiError(
            StatusCode::NOT_FOUND,
            format!("There is no floor plan \"{id}\"."),
        )),
        Err(DeleteError::BuiltIn) => Err(bad("The built-in floor plans are templates and cannot be deleted.")),
        Err(DeleteError::Active) => Err(bad(
            "This floor plan is on the live floor. Switch to another floor plan first, then delete it.",
        )),
    }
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

async fn get_scenario(State(s): State<Shared>) -> Json<Value> {
    Json(sim::api::scenario_json(&s.lock().sim))
}

async fn post_scenario(State(s): State<Shared>, Json(body): Json<Value>) -> ApiResult<Value> {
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
    // plain control fields merge onto the current ones; `checkouts` and `line` change the floor by id
    let merged = sim::api::merged_controls(&inner.sim, obj).map_err(bad)?;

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
    Ok(Json(sim::api::scenario_json(&inner.sim)))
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
    if !req.is_panel() && (req.lanes < 1 || req.lanes > max_tills) {
        return Err(bad(format!("lanes must be between 1 and {max_tills} for this site")));
    }
    let live = s.snapshot_for(&ctx.key, recopy);
    let copied_at = live.clock();
    let r = tokio::task::spawn_blocking(move || sim::plan::try_plan(&space, Some(&live), &req))
        .await
        .map_err(|e| internal(format!("plan failed: {e}")))?
        .map_err(bad)?;
    // action ids on the wire use the contract spelling
    let mut v = sim::api::plan_json(&r).map_err(internal)?;
    v["copied_at"] = Value::from(copied_at);
    Ok(Json(v))
}

async fn get_whatif(State(s): State<Shared>) -> ApiResult<Value> {
    Ok(Json(crate::ids::whatif_json(&compute_whatif(&s).await?.1)))
}

async fn recommend(State(s): State<Shared>, Extension(ctx): Extension<Ctx>) -> ApiResult<ai::Recommendation> {
    if !s
        .auth
        .rate_ok(&ctx.key, "recommend", 5, std::time::Duration::from_secs(60))
    {
        return Err(ApiError::busy());
    }
    let (snap, w) = compute_whatif(&s).await?;
    let cfg = s.settings().ai_config();
    let rec = ai::recommend(&s.http, &cfg, &snap, &w).await;
    let source = match rec.source {
        ai::Source::Hy4 => "hy4",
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
}

async fn dispatch(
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
        inner.sim.apply_action(task.action);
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

async fn post_settings(State(s): State<Shared>, Json(u): Json<SettingsUpdate>) -> ApiResult<Settings> {
    s.settings().update(u).map(Json).map_err(bad)
}

async fn test_settings(State(s): State<Shared>) -> Json<SettingsTest> {
    let cfg = s.settings().ai_config();
    Json(ai::test_connection(&s.http, &cfg).await)
}

async fn data_kept() -> Json<DataKept> {
    Json(DataKept {
        stored: vec![
            "Counts per zone every 5 s (arrivals, waiting, passing)",
            "Heat grid values (0.5 m cells, every 10 s)",
            "Anonymous positions (x, y in metres) and track ids",
            "Alerts, dispatches and checks with timestamps",
        ],
        never_stored: vec![
            "Video or camera images",
            "Faces or any biometric data",
            "Names, phone numbers or payment data",
        ],
        retention: vec![
            "Raw counts and grids: 30 days",
            "Minute and hour summaries: kept for reports",
            "Snap & suggest photos: face-blurred on the device, sent once to HY4, discarded after the answer",
        ],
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
            Some(json!({})),
            &[("x-admin-pin", "0000")],
        )
        .await;
        assert_eq!(st, StatusCode::OK);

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
        let sim = sim::Sim::new(space::Space::demo_concourse(), sim::Controls::default());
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
        // (other tests may have saved custom floor plans: they come after the built-in ones)
        let ids: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["custom"] == false)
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
        assert_eq!(
            (
                st,
                v.as_array().map(|a| a.iter().filter(|s| s["custom"] == false).count())
            ),
            (StatusCode::OK, Some(2))
        );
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
        assert!(v["situation_label"].as_str().unwrap().contains("3 checkouts"), "{v}");
        let (st, _) = call(&app, post_json("/api/plan", body(7))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let (st, v) = call(&app, post_json("/api/dispatch", json!({"action": "single_line"}))).await;
        assert_eq!((st, v["action"].clone()), (StatusCode::OK, json!("single_line")));
    }

    fn get(uri: &str) -> Request<Body> {
        Request::get(uri).body(Body::empty()).unwrap()
    }

    fn delete(uri: String) -> Request<Body> {
        Request::delete(uri).body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn scenario_lists_checkouts_and_changes_them_by_id() {
        let (app, state) = app();
        let (_, v) = call(&app, get("/api/scenario")).await;
        let list = v["checkouts"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(
            (list[1]["id"].clone(), list[1]["label"].clone(), list[1]["open"].clone()),
            (json!("A2"), json!("Checkout 2"), json!(false))
        );
        assert!(v.get("staffed_open").is_none());
        let (st, v) = call(
            &app,
            post_json(
                "/api/scenario",
                json!({"checkouts": [{"id": "A2", "open": true, "service_s": 14}], "line": "folded"}),
            ),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["tills"].clone(), v["lane2"].clone(), v["barrier"].clone()),
            (json!(2), json!(true), json!("folded"))
        );
        assert_eq!(
            (
                v["checkouts"][1]["open"].clone(),
                v["checkouts"][1]["service_s"].clone()
            ),
            (json!(true), json!(14.0))
        );
        assert_eq!(v["checkouts"][0]["service_s"], 10.0);
        assert_eq!(state.lock().sim.controls().tills, 2);
        // a frame names every checkout
        let f = serde_json::to_value(crate::state::Frame::from_sim(&state.lock().sim, vec![])).unwrap();
        assert_eq!(f["lanes"][1]["label"], "Checkout 2");
        assert_eq!(f["lanes"][1]["service_s"], 14.0);
        assert_eq!(f["lanes"][1]["id"], "A2");
        // plain 400s
        for bad_body in [
            json!({"line": "shared"}),
            json!({"checkouts": [{"id": "Z", "open": true}]}),
            json!({"checkouts": [{"id": "A1", "open": false}, {"id": "A2", "open": false}]}),
            json!({"line": "sideways"}),
        ] {
            let (st, v) = call(&app, post_json("/api/scenario", bad_body.clone())).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "{bad_body}");
            assert!(v["error"].as_str().unwrap().len() > 10);
        }
        let (_, v) = call(&app, post_json("/api/scenario", json!({"tills": 1}))).await;
        assert_eq!(v["checkouts"][1]["open"], false, "the old count control still works");
    }

    #[tokio::test]
    async fn plan_panel_mode_returns_start_and_your_change() {
        let (app, _) = app();
        let body = json!({
            "from": "fresh", "minutes": 5, "customers_per_min": 9,
            "checkouts": [{"id": "A2", "open": true, "at_s": 0}]
        });
        let (st, v) = call(&app, post_json("/api/plan", body)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["start"]["checkouts"].as_array().unwrap().len(), 2);
        assert_eq!(v["start"]["line"], "normal");
        assert_eq!(v["suggested"]["action"], "open_lane_2");
        assert_eq!(v["baseline"]["action"], "do_nothing");
        assert_eq!(v["suggested"]["label"], "Open Checkout 2 at 12:00");
        assert!(v["verdict"].as_str().unwrap().contains("Checkout 2"), "{v}");
        let bad = json!({"from": "fresh", "minutes": 5, "checkouts": [{"id": "Q", "open": true}]});
        let (st, v) = call(&app, post_json("/api/plan", bad)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(v["error"].as_str().unwrap().contains("no checkout with id"));
        // stock requests carry the start as well
        let stock = json!({"from": "fresh", "situation": "normal", "lanes": 1, "minutes": 5});
        let (_, v) = call(&app, post_json("/api/plan", stock)).await;
        assert!(v["start"]["clock"].is_string());
    }

    #[tokio::test]
    async fn custom_floor_plans_are_checked_saved_switched_to_and_deleted() {
        let dir = std::env::temp_dir().join(format!("flowline-spaces-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (app, state) = app();
        state.set_spaces_dir(dir.clone());
        // any site's plan can be opened in the editor
        let (st, plan) = call(&app, get("/api/sites/mall-supermarket/space")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(plan["service_points"][0]["lanes"][0]["label"], "Checkout 1");
        let (st, _) = call(&app, get("/api/sites/nope/space")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        // a good plan passes the check; a plan with no walkway says what to add
        let (st, c) = call(&app, post_json("/api/spaces/check", plan.clone())).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            (
                c["ok"].clone(),
                c["checkouts"].clone(),
                c["self_checkouts"].clone(),
                c["lines"].clone()
            ),
            (json!(true), json!(6), json!(4), json!(7))
        );
        let mut bad = plan.clone();
        bad["zones"].as_array_mut().unwrap().retain(|z| z["kind"] != "passage");
        let (_, c) = call(&app, post_json("/api/spaces/check", bad.clone())).await;
        assert_eq!(c["ok"], false);
        assert!(c["errors"][0].as_str().unwrap().starts_with("Add a walkway"), "{c}");
        let (st, v) = call(&app, post_json("/api/spaces", bad)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(
            v["error"].as_str().unwrap().starts_with("Add a walkway") && v["check"]["ok"] == false,
            "{v}"
        );
        let (st, _) = call(&app, post_json("/api/spaces/check", json!({"id": 5}))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        // save: a built-in id gets a new custom id and a file
        let mut mine = plan.clone();
        mine["name"] = json!("My market");
        let (st, info) = call(&app, post_json("/api/spaces", mine.clone())).await;
        assert_eq!(st, StatusCode::OK, "{info}");
        let id = info["id"].as_str().unwrap().to_string();
        assert!(id.starts_with("custom-"), "{id}");
        assert_eq!(
            (info["custom"].clone(), info["name"].clone(), info["tills"].clone()),
            (json!(true), json!("My market"), json!(6))
        );
        assert!(dir.join(format!("{id}.json")).exists());
        // listed after the built-ins, and flagged custom
        let (_, sites) = call(&app, get("/api/sites")).await;
        let sites = sites.as_array().unwrap();
        assert_eq!(sites[0]["custom"], false);
        let mine_row = sites.iter().find(|s| s["id"] == id.as_str()).expect("listed");
        assert_eq!(mine_row["custom"], true);
        // update in place
        mine["id"] = json!(id);
        mine["name"] = json!("My market v2");
        let (_, again) = call(&app, post_json("/api/spaces", mine)).await;
        assert_eq!(
            (again["id"].clone(), again["name"].clone()),
            (json!(id), json!("My market v2"))
        );
        // switch the live floor to it: checkouts, frames and the stream work on the custom plan
        let (st, _) = call(&app, post_json("/api/site", json!({"id": id}))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(state.space().id, id);
        state.lock().advance(50);
        let (_, v) = call(&app, get("/api/scenario")).await;
        assert_eq!(v["checkouts"].as_array().unwrap().len(), 10);
        // never delete the live plan or a built-in one
        let (st, v) = call(&app, delete(format!("/api/spaces/{id}"))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(v["error"].as_str().unwrap().contains("live floor"));
        let (st, _) = call(&app, delete("/api/spaces/demo-concourse".into())).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        // editing the live custom plan restarts the floor on the new version
        let mut edited = plan.clone();
        edited["id"] = json!(id);
        edited["name"] = json!("Smaller");
        edited["service_points"][0]["lanes"].as_array_mut().unwrap().truncate(8);
        let (st, _) = call(&app, post_json("/api/spaces", edited)).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(state.space().name, "Smaller");
        assert_eq!(state.space().service_points[0].lanes.len(), 8);
        // files are read again at start; unreadable ones are skipped
        std::fs::write(dir.join("custom-999.json"), "not json").unwrap();
        std::fs::write(dir.join("custom-998.json"), serde_json::to_string(&plan).unwrap()).unwrap();
        assert_eq!(
            crate::state::load_spaces(&dir),
            1,
            "only the plan whose file name matches its id is loaded"
        );
        // switch away, then delete
        call(&app, post_json("/api/site", json!({"id": "demo-concourse"}))).await;
        let (st, v) = call(&app, delete(format!("/api/spaces/{id}"))).await;
        assert_eq!((st, v["ok"].clone()), (StatusCode::OK, json!(true)));
        assert!(!dir.join(format!("{id}.json")).exists());
        let (st, _) = call(&app, delete(format!("/api/spaces/{id}"))).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
