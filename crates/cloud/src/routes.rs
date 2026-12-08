//! REST + SSE routes: exactly the endpoints listed at the bottom of `web/src/api/types.ts`.

use crate::ai;
use crate::settings::{Settings, SettingsUpdate};
use crate::state::{Shared, TASK_ZONE, Task, TaskStatus};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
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
use tower_http::cors::CorsLayer;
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

/// JSON error `{ "error": "..." }` with a status code.
pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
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
        .fallback(|| async { ApiError(StatusCode::NOT_FOUND, "unknown endpoint".into()) });
    let app = Router::new().nest("/api", api).with_state(state);
    let app = match dist {
        // SPA: unknown paths serve index.html so client-side routes survive a refresh.
        Some(d) => app.fallback_service(ServeDir::new(&d).fallback(ServeFile::new(d.join("index.html")))),
        None => app.route(
            "/",
            get(|| async { "Flowline API is running. Start the dashboard with: cd web && npm run dev" }),
        ),
    };
    app.layer(CorsLayer::permissive())
}

async fn get_space(State(s): State<Shared>) -> Json<space::Space> {
    Json(s.space.clone())
}

async fn stream(State(s): State<Shared>) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let frames = BroadcastStream::new(s.tx.subscribe()).filter_map(|r| {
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
async fn post_plan(State(s): State<Shared>, Json(body): Json<Value>) -> ApiResult<Value> {
    let recopy = body.get("recopy").and_then(Value::as_bool).unwrap_or(false);
    let req: sim::plan::PlanRequest =
        serde_json::from_value(body).map_err(|e| bad(format!("bad plan request: {e}")))?;
    if !(5.0..=30.0).contains(&req.minutes) {
        return Err(bad("minutes must be between 5 and 30"));
    }
    let live = {
        let mut inner = s.lock();
        if recopy || inner.snapshot.is_none() {
            inner.snapshot = Some(inner.sim.clone());
        }
        inner.snapshot.clone().expect("snapshot just set")
    };
    let copied_at = live.clock();
    let space = s.space.clone();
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

async fn recommend(State(s): State<Shared>) -> ApiResult<ai::Recommendation> {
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

async fn dispatch(State(s): State<Shared>, Json(b): Json<DispatchBody>) -> ApiResult<Task> {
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
fn transition(s: &Shared, id: u32, next: TaskStatus) -> ApiResult<Task> {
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
    match next {
        Acknowledged => task.ack = Some(clock),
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

async fn ack(State(s): State<Shared>, Path(id): Path<u32>) -> ApiResult<Task> {
    transition(&s, id, TaskStatus::Acknowledged)
}
async fn done(State(s): State<Shared>, Path(id): Path<u32>) -> ApiResult<Task> {
    transition(&s, id, TaskStatus::Done)
}
async fn decline(State(s): State<Shared>, Path(id): Path<u32>) -> ApiResult<Task> {
    transition(&s, id, TaskStatus::Declined)
}

async fn get_history(State(s): State<Shared>) -> Json<Vec<HistoryEvent>> {
    let mut inner = s.lock();
    inner.drain();
    Json(inner.history.clone())
}

async fn get_evaluation(State(s): State<Shared>) -> ApiResult<Evaluation> {
    let cached = s.lock().eval.clone();
    let mut ev = match cached {
        Some(e) => e,
        None => {
            // ~2 s of CPU; computed once, then cached.
            let space = s.space.clone();
            let e = tokio::task::spawn_blocking(move || sim::evaluate(&space, &[1, 2, 3]))
                .await
                .map_err(|e| internal(format!("evaluation failed: {e}")))?;
            s.lock().eval = Some(e.clone());
            e
        }
    };
    // The one number that is not simulated: measured from live use.
    ev.operator_decision_s = s.lock().operator_decision_s();
    Ok(Json(ev))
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
        ] {
            assert!(v.get(k).is_some(), "Frame is missing `{k}`");
        }
        for k in ["mode", "latency_ms", "frame_age_s", "dropped_pct"] {
            assert!(v["link"].get(k).is_some(), "link.{k}");
        }
        assert_eq!(v["scenario"], true);
        assert_eq!(v["barrier"], "straight");
    }
}
