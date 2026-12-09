//! History: the live event log, and (read-only) the stored day summaries and their weekday profile.
//!
//! `GET /api/history` with no query returns the live event log (an array), as it always did. With
//! `site`, `from`, `to` or `weekday` it returns day summaries instead (an object).

use super::common::*;
use crate::history::{DayFilter, parse_date, profile_of, site_ok};
use crate::state::Shared;
use axum::Json;
use axum::extract::{Query, State};
use serde_json::{Value, json};

#[derive(serde::Deserialize)]
pub(super) struct HistoryQuery {
    site: Option<String>,
    from: Option<String>,
    to: Option<String>,
    weekday: Option<String>,
}

struct Parsed {
    site: String,
    from: Option<String>,
    to: Option<String>,
    filter: DayFilter,
}

fn parse(s: &Shared, q: HistoryQuery) -> Result<Parsed, crate::auth::ApiErr> {
    let site = q.site.filter(|v| !v.is_empty()).unwrap_or_else(|| s.space().id);
    if !site_ok(&site) {
        return Err(bad("site must be letters, digits, - or _"));
    }
    let date = |name: &str, v: Option<String>| match v.filter(|d| !d.is_empty()) {
        Some(d) if parse_date(&d).is_some() => Ok(Some(d)),
        Some(_) => Err(bad(format!("{name} must be a date like 2026-12-09"))),
        None => Ok(None),
    };
    let filter = match q.weekday.as_deref() {
        None => DayFilter::Any,
        Some(w) => DayFilter::parse(w).ok_or_else(|| bad("weekday must be mon..sun, weekday or weekend"))?,
    };
    Ok(Parsed {
        site,
        from: date("from", q.from)?,
        to: date("to", q.to)?,
        filter,
    })
}

pub(super) async fn get_history(State(s): State<Shared>, Query(q): Query<HistoryQuery>) -> ApiResult<Value> {
    if q.site.is_none() && q.from.is_none() && q.to.is_none() && q.weekday.is_none() {
        let mut inner = s.lock();
        inner.drain();
        return Ok(Json(json!(inner.history)));
    }
    let p = parse(&s, q)?;
    let days = s
        .history_store()
        .map(|st| st.days(&p.site, p.from.as_deref(), p.to.as_deref(), &p.filter))
        .unwrap_or_default();
    Ok(Json(json!({
        "site": p.site,
        "count": days.len(),
        "synthetic": days.iter().any(|d| d.synthetic),
        "days": days,
    })))
}

/// Mean arrivals per 15 minutes over the days that match.
pub(super) async fn get_profile(State(s): State<Shared>, Query(q): Query<HistoryQuery>) -> ApiResult<Value> {
    let p = parse(&s, q)?;
    let days = s
        .history_store()
        .map(|st| st.days(&p.site, p.from.as_deref(), p.to.as_deref(), &p.filter))
        .unwrap_or_default();
    Ok(Json(json!(profile_of(&p.site, &p.filter, &days))))
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use crate::history::{DaySummary, HistoryStore, weekday_of};

    fn seeded(app_state: &Shared, name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("flowline-routes-hist-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        app_state.set_history_dir(dir.clone());
        let store = HistoryStore::new(&dir);
        for (date, a) in [
            ("2026-12-02", [10u32, 20]),
            ("2026-12-09", [30, 40]),
            ("2026-12-05", [1, 1]),
        ] {
            store
                .write(&DaySummary {
                    site: "demo-concourse".into(),
                    date: date.into(),
                    weekday: weekday_of(date).unwrap().into(),
                    synthetic: true,
                    source: "generated".into(),
                    seed: Some(1),
                    start: "09:00".into(),
                    window_min: 15,
                    arrivals_per_15: a.to_vec(),
                    arrivals: a.iter().sum(),
                    served: a.iter().sum(),
                    wait_mean_s: 10.0,
                    wait_p90_s: 20.0,
                    peak_queue: 2,
                    peak_at: "09:15".into(),
                    walkway_blocked_min: 0.0,
                    service_mean_s: 10.0,
                    staffing_per_15: vec![1, 1],
                })
                .unwrap();
        }
        dir
    }

    #[tokio::test]
    async fn event_log_stays_an_array_and_queries_return_days() {
        let (app, state) = app();
        let dir = seeded(&state, "api");
        let (st, v) = call(&app, get("/api/history")).await;
        assert!(st.is_success() && v.is_array(), "no query = the event log");
        let (st, v) = call(&app, get("/api/history?site=demo-concourse&weekday=wed")).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!((v["count"].as_u64(), v["synthetic"].as_bool()), (Some(2), Some(true)));
        assert_eq!(v["days"][0]["date"], "2026-12-02");
        assert_eq!(v["days"][0]["synthetic"], true);
        let (_, v) = call(&app, get("/api/history?from=2026-12-04&to=2026-12-09")).await;
        assert_eq!(v["site"], "demo-concourse", "defaults to the live site");
        assert_eq!(v["count"], 2);
        let (_, v) = call(&app, get("/api/history?site=mall-supermarket")).await;
        assert_eq!(v["count"], 0);
        for bad in ["site=../x", "from=yesterday", "weekday=funday", "site=a%2Fb"] {
            let (st, _) = call(&app, get(&format!("/api/history?{bad}"))).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "{bad}");
        }
        let (st, v) = call(&app, get("/api/history/profile?site=demo-concourse&weekday=wed")).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["days_used"], 2);
        assert_eq!(v["arrivals_15min"], serde_json::json!([20.0, 30.0]));
        assert_eq!(
            (v["start"].as_str(), v["synthetic"].as_bool()),
            (Some("09:00"), Some(true))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn history_is_read_only_and_open_to_staff_as_before() {
        let (app, state) = room_app();
        let dir = seeded(&state, "ro");
        let aina = join_as(&app, "Aina", "staff").await;
        let (st, _, _) = call_as(&app, "GET", "/api/history", Some(&aina), None, &[]).await;
        assert_eq!(st, StatusCode::OK);
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/history",
            Some(&aina),
            Some(serde_json::json!({})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let boss = join_as(&app, "Tuan", "manager").await;
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/history",
            Some(&boss),
            Some(serde_json::json!({})),
            &[],
        )
        .await;
        assert!(
            st == StatusCode::METHOD_NOT_ALLOWED || st == StatusCode::NOT_FOUND,
            "{st}"
        );
        let (st, _, _) = call_as(&app, "GET", "/api/history/profile?weekday=wed", Some(&aina), None, &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "profile is for managers");
        let _ = std::fs::remove_dir_all(dir);
    }
}
