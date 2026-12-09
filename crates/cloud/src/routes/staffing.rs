//! `GET /api/staffing?weekday=sat&target_wait_s=60`: a staffing plan for a typical day of the
//! active floor plan, in 15-minute blocks, from its stored history, checked by simulating the day
//! with the plan and with peak staffing all day (same seeded customers).

use super::common::*;
use crate::history::{DayFilter, profile_of};
use crate::state::Shared;
use axum::Json;
use axum::extract::{Query, State};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(serde::Deserialize)]
pub(super) struct StaffingQuery {
    weekday: Option<String>,
    target_wait_s: Option<f64>,
}

/// Seed of the check runs: fixed, so the same history gives the same numbers.
const SEED: u64 = 42;

/// One cell per (site, weekday, target, days used): the first caller computes, concurrent callers
/// for the same key wait for that run.
type Cache = Mutex<HashMap<String, Arc<tokio::sync::OnceCell<Value>>>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Drop every cached staffing plan of a site (its floor plan changed or was deleted).
pub(crate) fn forget(site_id: &str) {
    let prefix = format!("{site_id}|");
    cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|k, _| !k.starts_with(&prefix));
}

/// Compute today's weekday plan for the active site in the background job, only if history exists.
pub(crate) async fn warm_today(s: &Shared) {
    let Some(day) = crate::history::weekday_of(&crate::history::today()).and_then(DayFilter::parse) else {
        return;
    };
    let _ = plan_for(s, &day, 60.0).await;
}

fn clock_min(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
}

pub(super) async fn get_staffing(State(s): State<Shared>, Query(q): Query<StaffingQuery>) -> ApiResult<Value> {
    let filter = match q.weekday.as_deref().filter(|w| !w.is_empty()) {
        None => DayFilter::Any,
        Some(w) => DayFilter::parse(w).ok_or_else(|| bad("weekday must be mon..sun, weekday or weekend"))?,
    };
    let target = q.target_wait_s.unwrap_or(60.0);
    if !(10.0..=600.0).contains(&target) {
        return Err(bad("target_wait_s must be between 10 and 600 seconds"));
    }
    plan_for(&s, &filter, target).await.map(Json)
}

async fn plan_for(s: &Shared, filter: &DayFilter, target: f64) -> Result<Value, crate::auth::ApiErr> {
    let space = s.space();
    let days = s
        .history_store()
        .map(|st| st.days(&space.id, None, None, filter))
        .unwrap_or_default();
    if days.is_empty() {
        return Err(bad(format!(
            "No stored history for {} yet. Run `cloud gen-history --site {} --days 28` or let the live floor record a day.",
            space.name, space.id
        )));
    }
    let profile = profile_of(&space.id, filter, &days);
    let key = format!("{}|{}|{target}|{}", space.id, profile.weekday, profile.dates.join(","));
    let cell = Arc::clone(
        cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(key)
            .or_default(),
    );
    cell.get_or_try_init(|| async move {
        let start = clock_min(&profile.start).unwrap_or(9 * 60);
        let arrivals = profile.mean_arrivals_per_15.clone();
        let sp = space.clone();
        let day =
            tokio::task::spawn_blocking(move || sim::staffing_day::staffing_day(&sp, start, &arrivals, target, SEED))
                .await
                .map_err(|e| crate::auth::ApiErr(axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        Ok(json!({
            "site": space.id,
            "site_name": space.name,
            "weekday": profile.weekday,
            "days_used": profile.days_used,
            "synthetic": profile.synthetic,
            "plan": day,
        }))
    })
    .await
    .cloned()
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use crate::history::{HistoryStore, synth};

    fn get(uri: &str) -> Request<Body> {
        Request::get(uri).body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn staffing_plan_comes_from_history_and_saves_cashier_time() {
        let (app, s) = app();
        let (st, _) = call(&app, get("/api/staffing?weekday=sat")).await;
        assert_eq!(st, 400, "no history yet: a plain error, not a made-up plan");
        let dir = std::env::temp_dir().join(format!("flowline-staffing-{}-{}", std::process::id(), line!()));
        let store = HistoryStore::new(&dir);
        let space = s.space();
        // two short generated Saturdays (12 windows each, 09:00-12:00)
        for d in ["2026-11-28", "2026-12-05"] {
            let day = synth::generate_day(&space, d, 1, 0, 12).expect("day");
            store.write(&day).expect("write");
        }
        s.set_history_dir(dir.clone());
        let (st, v) = call(&app, get("/api/staffing?weekday=sat")).await;
        assert_eq!(st, 200, "{v}");
        let plan = &v["plan"];
        assert_eq!(v["days_used"], 2);
        assert_eq!(v["synthetic"], true);
        assert_eq!(plan["blocks"].as_array().unwrap().len(), 12);
        let fixed = plan["fixed"]["staff_min"].as_f64().unwrap();
        let adaptive = plan["adaptive"]["staff_min"].as_f64().unwrap();
        assert!(adaptive <= fixed, "{plan}");
        // cached: same answer again
        let (_, again) = call(&app, get("/api/staffing?weekday=sat")).await;
        assert_eq!(v, again);
        super::forget(&space.id);
        assert!(
            super::cache()
                .lock()
                .unwrap()
                .keys()
                .all(|k| !k.starts_with(&format!("{}|", space.id)))
        );
        let (st, _) = call(&app, get("/api/staffing?weekday=sat&target_wait_s=5")).await;
        assert_eq!(st, 400);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn closing_the_only_open_checkout_is_refused() {
        let (app, _) = app();
        let (st, v) = call(&app, post_json("/api/dispatch", json!({"action": "close_checkout"}))).await;
        assert_eq!(st, 409, "{v}");
        assert!(v["error"].as_str().unwrap_or("").contains("none to close"), "{v}");
    }
}
