//! Planning and advice: the live what-if, owner planning runs and the AI recommendation.

use super::common::*;
use crate::ai;
use crate::auth::{self, ApiErr as ApiError, Ctx};
use crate::state::Shared;
use axum::Extension;
use axum::Json;
use axum::extract::State;
use proto::WhatIf;
use serde_json::Value;

/// Horizon and seeds for the live what-if (10 min ahead, two seeded forks per option).
const HORIZON_S: f64 = 600.0;
const SEEDS: [u64; 2] = [1, 2];

/// Run the what-if on a clone so the live floor is untouched and the lock is released.
pub(super) async fn compute_whatif(s: &Shared) -> Result<(sim::Snapshot, WhatIf), ApiError> {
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
pub(super) async fn post_plan(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
    Json(body): Json<Value>,
) -> ApiResult<Value> {
    // one plan at a time per visitor, 20 a minute; released when this handler returns
    let _slot = auth::plan_slot(&s, &ctx.key)?;
    let recopy = body.get("recopy").and_then(Value::as_bool).unwrap_or(false);
    let peeked = body.get("peek").and_then(Value::as_bool).unwrap_or(false);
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
    // `peek`: a one-off look at the live floor (the Live graph's forecast). It must not replace this
    // person's frozen copy, or an Ask answer and the Simulate run that follows it would disagree.

    let live = if peeked {
        s.live_copy()
    } else {
        s.snapshot_for(&ctx.key, recopy)
    };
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

pub(super) async fn get_whatif(State(s): State<Shared>) -> ApiResult<Value> {
    Ok(Json(crate::ids::whatif_json(&compute_whatif(&s).await?.1)))
}

pub(super) async fn recommend(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
) -> ApiResult<ai::Recommendation> {
    if !s
        .auth
        .rate_ok(&ctx.key, "recommend", 5, std::time::Duration::from_secs(60))
    {
        return Err(ApiError::busy());
    }
    let (snap, w) = compute_whatif(&s).await?;
    let cfg = s.settings().ai_config();
    let mut rec = ai::recommend(&s.http, &cfg, &snap, &w).await;
    // the built-in card quotes the stock task title; say it in this venue's word
    rec.title = s.lock().sim.layout.reword(&rec.title);
    let source = match rec.source {
        ai::Source::Hy4 => "hy4",
        ai::Source::Cli => "cli",
        ai::Source::Fallback => "fallback",
    };
    s.lock()
        .log("check", format!("Recommendation ({source}): {}", rec.title));
    Ok(Json(rec))
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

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

    // "Two situations" on Simulate: one panel request per side, the first takes the frozen copy of
    // the live floor and the second reuses it, so both sides start from the identical moment.
    fn side_body(customers: u32, recopy: bool) -> Value {
        json!({"from": "live", "minutes": 5, "customers_per_min": customers, "seed": 42, "checkouts": [], "line": "normal", "recopy": recopy})
    }

    #[tokio::test]
    async fn two_situations_same_settings_give_identical_summaries() {
        let (app, _) = app();
        let (st, a) = call(&app, post_json("/api/plan", side_body(9, true))).await;
        assert_eq!(st, StatusCode::OK, "{a}");
        let (_, b) = call(&app, post_json("/api/plan", side_body(9, false))).await;
        assert_eq!(a["suggested"]["summary"], b["suggested"]["summary"]);
        assert_eq!(a["copied_at"], b["copied_at"]);
    }

    #[tokio::test]
    async fn two_situations_different_customers_give_different_summaries() {
        let (app, _) = app();
        let (_, a) = call(&app, post_json("/api/plan", side_body(6, true))).await;
        let (_, b) = call(&app, post_json("/api/plan", side_body(24, false))).await;
        assert_ne!(a["suggested"]["summary"], b["suggested"]["summary"]);
        assert_eq!(a["copied_at"], b["copied_at"]);
    }

    #[tokio::test]
    async fn two_situations_do_not_retake_the_copy_between_the_two_runs() {
        let (app, state) = app();
        let (_, a) = call(&app, post_json("/api/plan", side_body(6, true))).await;
        state.lock().advance(600); // the live floor moves on between side A and side B
        let (_, b) = call(&app, post_json("/api/plan", side_body(14, false))).await;
        assert_eq!(a["copied_at"], b["copied_at"], "B must start from A's moment");
        let (_, c) = call(&app, post_json("/api/plan", side_body(14, true))).await;
        assert_ne!(
            a["copied_at"], c["copied_at"],
            "only an explicit recopy takes a new one"
        );
    }
}
