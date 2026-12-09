//! The live floor: the SSE frame stream, scenario controls, presets and events, and the history.

use super::common::*;
use crate::auth::Ctx;
use crate::state::Shared;
use axum::Extension;
use axum::Json;
use axum::extract::{Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use serde_json::Value;
use sim::{Preset, ScenarioEvent};
use std::convert::Infallible;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

/// Counts this stream as a connected device until it is dropped.
pub(super) struct StreamGuard {
    state: Shared,
    key: String,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.state.auth.stream_closed(&self.key);
    }
}

/// Query of `GET /api/stream`. Both parameters are optional and additive: with neither, the
/// payload is byte-for-byte the full frame.
#[derive(serde::Deserialize, Default)]
pub(super) struct StreamQuery {
    lite: Option<String>,
    heat: Option<String>,
}

fn is_on(v: &Option<String>) -> bool {
    matches!(v.as_deref(), Some("1" | "true" | "yes" | "on"))
}
fn is_off(v: &Option<String>) -> bool {
    matches!(v.as_deref(), Some("0" | "false" | "no" | "off"))
}

/// `GET /api/stream`: SSE, one `frame` event every 250 ms.
///
/// - (default): the full frame.
/// - `?heat=0`: everything except the heat grid (`heat.values` is `[]`; `cell_m`, `cols`, `rows` stay).
/// - `?lite=1`: for staff phones: no `people`, no `heat.values`, no `trend` (all empty lists, same
///   field names). `lite=1` wins over `heat`.
///
/// Each variant is serialised once per tick and only while someone is subscribed to it.
pub(super) async fn stream(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
    Query(q): Query<StreamQuery>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    s.auth.stream_opened(&ctx.key);
    let guard = StreamGuard {
        state: s.clone(),
        key: ctx.key,
    };
    let rx = if is_on(&q.lite) {
        s.tx_lite.subscribe()
    } else if is_off(&q.heat) {
        s.tx_no_heat.subscribe()
    } else {
        s.tx.subscribe()
    };
    let frames = BroadcastStream::new(rx).filter_map(move |r| {
        let _held = &guard;
        // A lagging client just skips frames.
        r.ok()
            .map(|json| Ok(Event::default().event("frame").data(json.as_str())))
    });
    Sse::new(frames).keep_alive(KeepAlive::default())
}

pub(super) async fn get_scenario(State(s): State<Shared>) -> Json<Value> {
    Json(sim::api::scenario_json(&s.lock().sim))
}

/// Where the first checkout's line would stand under each line option (first 24 places, metres),
/// so Simulate can draw the path on the floor before the owner picks one.
pub(super) async fn line_preview(State(s): State<Shared>) -> Json<Value> {
    use sim::Barrier;
    let inner = s.lock();
    let l = &inner.sim.layout;
    let take = |v: Vec<proto::Pt>| v.into_iter().take(24).collect::<Vec<_>>();
    Json(serde_json::json!({
        "normal": take(l.slots(0, Barrier::Straight, false)),
        "folded": take(l.slots(0, Barrier::Folded, false)),
        "into_aisle": take(l.slots(0, Barrier::Straight, true)),
    }))
}

pub(super) async fn post_scenario(State(s): State<Shared>, Json(body): Json<Value>) -> ApiResult<Value> {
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

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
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
}
