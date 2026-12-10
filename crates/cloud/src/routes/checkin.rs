//! Customer check-in (reachable without joining) and the supervisor's barrier.

use super::common::ApiResult;
use crate::auth::ApiErr as ApiError;
use crate::checkin::{Fail, Mode, Request as CheckinRequest, Stamp, clean_terms};
use crate::state::Shared;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::Duration;

/// The connecting address, when the server was started with connection info (absent in tests).
pub(super) struct Peer(Option<SocketAddr>);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Peer {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(parts: &mut axum::http::request::Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(Peer(parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0)))
    }
}

const MINUTE: Duration = Duration::from_secs(60);
const CHECKINS_PER_MIN: usize = 20;
const READS_PER_MIN: usize = 600;

/// Who is asking, for the rate limit: the address behind a tunnel or proxy when one is in front,
/// else the peer. Only used to slow one device down, never to identify anyone.
fn client_key(headers: &HeaderMap, peer: Peer) -> String {
    let h = |k: &str| {
        headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(',').next().unwrap_or("").trim().to_string())
            .filter(|v| !v.is_empty())
    };
    // A caller can write any header, so the forwarded address counts only when the request came
    // from this computer (the tunnel or a local proxy). Anyone else is keyed by their own address.
    let via_local_proxy = peer.0.is_none_or(|p| p.ip().is_loopback());
    let forwarded = if via_local_proxy {
        h("cf-connecting-ip")
            .or_else(|| h("x-forwarded-for"))
            .or_else(|| h("x-real-ip"))
    } else {
        None
    };
    let addr = forwarded
        .or_else(|| peer.0.map(|p| p.ip().to_string()))
        .unwrap_or_else(|| "local".into());
    format!("ip:{addr}")
}

fn read_ok(s: &Shared, headers: &HeaderMap, peer: Peer) -> Result<(), ApiError> {
    if s.auth
        .rate_ok(&client_key(headers, peer), "checkin_read", READS_PER_MIN, MINUTE)
    {
        Ok(())
    } else {
        Err(ApiError::busy())
    }
}

fn fail(f: Fail) -> ApiError {
    match f {
        Fail::Full => ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "The line is full right now, please try again in a few minutes",
        ),
        Fail::Unknown => ApiError::new(StatusCode::NOT_FOUND, "This ticket is no longer valid"),
        Fail::NotYourTurn => ApiError::new(StatusCode::CONFLICT, "It is not your turn yet"),
    }
}

pub(super) async fn info(State(s): State<Shared>, headers: HeaderMap, peer: Peer) -> ApiResult<Value> {
    read_ok(&s, &headers, peer)?;
    Ok(Json(s.checkin().info_json()))
}

fn ticket(s: &Shared, token: &str) -> ApiResult<Value> {
    s.checkin()
        .ticket_json(token)
        .map(Json)
        .ok_or_else(|| fail(Fail::Unknown))
}

pub(super) async fn post_checkin(
    State(s): State<Shared>,
    headers: HeaderMap,
    peer: Peer,
    body: Bytes,
) -> ApiResult<Value> {
    if !s
        .auth
        .rate_ok(&client_key(&headers, peer), "checkin", CHECKINS_PER_MIN, MINUTE)
    {
        return Err(ApiError::busy());
    }
    // lenient: an empty or odd body is a plain guest check-in
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let req = CheckinRequest {
        member_id: v
            .get("member_id")
            .and_then(Value::as_str)
            .filter(|m| m.len() <= 64)
            .map(str::to_string),
        join: match v.get("join") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => None,
            Some(j) => Some(j.get("name").and_then(Value::as_str).map(str::to_string)),
        },
        terms: v.get("terms").and_then(Value::as_str).and_then(clean_terms),
    };
    let token = s.with_checkin(|c| c.check_in(Stamp::now(), req)).map_err(fail)?;
    ticket(&s, &token)
}

pub(super) async fn get_ticket(
    State(s): State<Shared>,
    Path(token): Path<String>,
    headers: HeaderMap,
    peer: Peer,
) -> ApiResult<Value> {
    read_ok(&s, &headers, peer)?;
    ticket(&s, &token)
}

pub(super) async fn enter(
    State(s): State<Shared>,
    Path(token): Path<String>,
    headers: HeaderMap,
    peer: Peer,
) -> ApiResult<Value> {
    read_ok(&s, &headers, peer)?;
    s.with_checkin(|c| c.enter(&token, Stamp::now())).map_err(fail)?;
    // one simulated customer joins the back of the line so the supervisor sees them arrive
    s.checkin_enter_floor();
    ticket(&s, &token)
}

pub(super) async fn leave(
    State(s): State<Shared>,
    Path(token): Path<String>,
    headers: HeaderMap,
    peer: Peer,
) -> ApiResult<Value> {
    read_ok(&s, &headers, peer)?;
    s.with_checkin(|c| c.leave(&token, Stamp::now())).map_err(fail)?;
    ticket(&s, &token)
}

pub(super) async fn forget(
    State(s): State<Shared>,
    Path(member_id): Path<String>,
    headers: HeaderMap,
    peer: Peer,
) -> ApiResult<Value> {
    read_ok(&s, &headers, peer)?;
    s.with_checkin(|c| c.forget(&member_id));
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn scan(State(s): State<Shared>, headers: HeaderMap, peer: Peer) -> ApiResult<Value> {
    read_ok(&s, &headers, peer)?;
    s.with_checkin(|c| c.scan());
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub(super) struct Days {
    days: Option<usize>,
}

pub(super) async fn insights(State(s): State<Shared>, Query(q): Query<Days>) -> ApiResult<Value> {
    let days = q.days.unwrap_or(14);
    if !(1..=30).contains(&days) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "days must be between 1 and 30"));
    }
    Ok(Json(s.checkin().insights_json(days)))
}

pub(super) async fn get_barrier(State(s): State<Shared>) -> Json<Value> {
    Json(s.checkin().supervisor_json(Stamp::now()))
}

#[derive(Deserialize)]
pub(super) struct SetBarrier {
    mode: String,
}

pub(super) async fn post_barrier(State(s): State<Shared>, Json(b): Json<SetBarrier>) -> ApiResult<Value> {
    let mode = Mode::parse(&b.mode)
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "mode must be one of: off, auto, open, closed"))?;
    s.with_checkin(|c| c.set_mode(mode));
    // apply to the floor now and read the numbers for the history line
    s.checkin_refresh();
    let hold = s.checkin().view.hold_at;
    let text = match mode {
        Mode::Off => "Barrier switched off: the line is open to everyone".to_string(),
        Mode::Auto => format!("Barrier set to automatic: holds the line at about {hold} people"),
        Mode::Open => "Barrier set to open: nobody is held back, check-ins are still called in turn".to_string(),
        Mode::Closed => "Barrier set to closed: nobody is let into the line".to_string(),
    };
    s.lock().log("barrier", text);
    Ok(Json(s.checkin().supervisor_json(Stamp::now())))
}

#[derive(Deserialize)]
pub(super) struct Limit {
    limit: Option<usize>,
}

pub(super) async fn records(State(s): State<Shared>, Query(q): Query<Limit>) -> ApiResult<Value> {
    let limit = q.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "limit must be between 1 and 200",
        ));
    }
    let mut v = s.checkin().records_json(limit);
    if let Some(n) = s.checkin_db_total().await {
        v["totals"]["checkins"] = json!(n);
    }
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use crate::archive::Location;

    async fn get(app: &Router, uri: &str) -> (StatusCode, Value) {
        call(app, Request::get(uri).body(Body::empty()).unwrap()).await
    }

    async fn post(app: &Router, uri: &str, body: Value) -> (StatusCode, Value) {
        call(app, post_json(uri, body)).await
    }

    fn temp_db(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("flowline-checkin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("c.sqlite3")
    }

    async fn with_db(path: &std::path::Path) -> (Router, Shared) {
        let state = AppState::new(space::Space::demo_concourse(), SettingsStore::load(None, None));
        let (db, restored) = crate::archive::open(Location::Explicit(path.to_path_buf()), true, 500)
            .await
            .unwrap()
            .unwrap();
        state.set_archive(db, restored);
        state.checkin_attach().await;
        (super::super::router(state.clone(), None), state)
    }

    #[tokio::test]
    async fn the_customer_flow_works_in_memory_with_the_database_off() {
        let (app, _s) = app();
        let (st, info) = get(&app, "/api/checkin/info").await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(info["simulated"], true);
        assert_eq!(info["barrier"]["mode"], "off");
        let (st, t) = post(&app, "/api/checkin", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{t}");
        assert_eq!(t["status"], "called", "barrier off: called at once");
        assert_eq!(t["token"].as_str().unwrap().len(), 32);
        let tok = t["token"].as_str().unwrap();
        let (_, again) = get(&app, &format!("/api/checkin/{tok}")).await;
        assert_eq!(again["number"], t["number"]);
        let (st, left) = post(&app, &format!("/api/checkin/{tok}/leave"), json!({})).await;
        assert_eq!((st, left["status"].clone()), (StatusCode::OK, json!("left")));
        let (st, e) = get(&app, "/api/checkin/ffffffffffffffffffffffffffffffff").await;
        assert_eq!(
            (st, e["error"].clone()),
            (StatusCode::NOT_FOUND, json!("This ticket is no longer valid"))
        );
        let (_, b) = get(&app, "/api/barrier").await;
        assert_eq!(b["stored"], "memory");
        assert_eq!(b["checkin_path"], "/#/checkin");
        assert_eq!(b["today"]["checkins"], 1);
    }

    #[tokio::test]
    async fn entering_adds_exactly_one_person_to_the_live_line_and_only_when_called() {
        let (app, state) = app();
        post(&app, "/api/barrier", json!({"mode": "closed"})).await;
        let (_, t) = post(&app, "/api/checkin", json!({})).await;
        assert_eq!(t["status"], "waiting");
        let tok = t["token"].as_str().unwrap().to_string();
        let (st, e) = post(&app, &format!("/api/checkin/{tok}/enter"), json!({})).await;
        assert_eq!(
            (st, e["error"].clone()),
            (StatusCode::CONFLICT, json!("It is not your turn yet"))
        );
        assert_eq!(state.lock().sim.queue_len(), 0);
        post(&app, "/api/barrier", json!({"mode": "open"})).await;
        state.checkin_tick_at(crate::checkin::Stamp::now());
        let before = state.lock().sim.queue_len();
        let (st, e) = post(&app, &format!("/api/checkin/{tok}/enter"), json!({})).await;
        assert_eq!((st, e["status"].clone()), (StatusCode::OK, json!("entered")));
        assert_eq!(state.lock().sim.queue_len(), before + 1);
        let (_, b) = get(&app, "/api/barrier").await;
        assert!(b["pulse_until"].is_string());
        assert_eq!(b["today"]["entered"], 1);
    }

    #[tokio::test]
    async fn setting_the_barrier_logs_plain_words_and_rejects_a_bad_mode() {
        let (app, _s) = app();
        let (st, b) = post(&app, "/api/barrier", json!({"mode": "auto"})).await;
        assert_eq!((st, b["mode"].clone()), (StatusCode::OK, json!("auto")));
        assert!(b["hold_at"].as_u64().unwrap() >= 1);
        assert!(b["pos"].is_array());
        let (_, h) = get(&app, "/api/history").await;
        let text = h.to_string();
        assert!(
            text.contains("Barrier set to automatic: holds the line at about"),
            "{text}"
        );
        assert_eq!(
            post(&app, "/api/barrier", json!({"mode": "banana"})).await.0,
            StatusCode::BAD_REQUEST
        );
        let (_, off) = post(&app, "/api/barrier", json!({"mode": "off"})).await;
        assert_eq!(off["mode"], "off");
    }

    #[tokio::test]
    async fn the_barrier_off_leaves_the_floor_alone() {
        let (_app, state) = app();
        state.checkin_refresh();
        assert_eq!(state.lock().sim.gate_hold(), None);
    }

    #[tokio::test]
    async fn the_customer_endpoints_need_no_session_in_room_mode_but_the_supervisor_ones_do() {
        let (app, _s) = room_app();
        let (st, t) = post(&app, "/api/checkin", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{t}");
        let tok = t["token"].as_str().unwrap();
        assert_eq!(get(&app, "/api/checkin/info").await.0, StatusCode::OK);
        assert_eq!(get(&app, &format!("/api/checkin/{tok}")).await.0, StatusCode::OK);
        assert_eq!(get(&app, "/api/barrier").await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(
            post(&app, "/api/barrier", json!({"mode": "auto"})).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(get(&app, "/api/checkin/records").await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn staff_cannot_set_the_barrier_or_read_the_records_but_the_manager_can() {
        let (app, _s) = room_app();
        let staff = join_as(&app, "Sam", "staff").await;
        let boss = join_as(&app, "Boss", "manager").await;
        let body = Some(json!({"mode": "auto"}));
        assert_eq!(
            call_as(&app, "POST", "/api/barrier", Some(&staff), body.clone(), &[])
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call_as(&app, "GET", "/api/barrier", Some(&staff), None, &[]).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call_as(&app, "GET", "/api/checkin/records", Some(&staff), None, &[])
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call_as(&app, "POST", "/api/barrier", Some(&boss), body, &[]).await.0,
            StatusCode::OK
        );
        assert_eq!(
            call_as(&app, "GET", "/api/checkin/records", Some(&boss), None, &[])
                .await
                .0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn members_are_counted_returned_and_forgotten_over_http() {
        let (app, _s) = app();
        let (_, t) = post(&app, "/api/checkin", json!({"join": {"name": "  Aina\u{7} "}})).await;
        assert_eq!(
            (t["member"]["name"].clone(), t["member"]["visits"].clone()),
            (json!("Aina"), json!(1))
        );
        let id = t["member"]["id"].as_str().unwrap().to_string();
        let (_, t2) = post(&app, "/api/checkin", json!({"member_id": id})).await;
        assert_eq!(t2["member"]["visits"], 2);
        let (_, b) = get(&app, "/api/barrier").await;
        assert_eq!(
            (b["today"]["members"].clone(), b["today"]["returning"].clone()),
            (json!(1), json!(1))
        );
        let (st, f) = post(&app, &format!("/api/checkin/member/{id}/forget"), json!({})).await;
        assert_eq!((st, f), (StatusCode::OK, json!({"ok": true})));
        let (_, t3) = post(&app, "/api/checkin", json!({"member_id": id})).await;
        assert!(t3.get("member").is_none(), "a forgotten id is a guest");
    }

    #[tokio::test]
    async fn the_terms_version_is_stored_and_counted_and_a_bad_value_is_dropped() {
        let (app, _s) = app();
        assert_eq!(
            post(&app, "/api/checkin", json!({"terms": "v1"})).await.0,
            StatusCode::OK
        );
        let (st, _) = post(&app, "/api/checkin", json!({"terms": "<script>alert(1)</script>"})).await;
        assert_eq!(st, StatusCode::OK, "a bad terms value is dropped, not an error");
        assert_eq!(post(&app, "/api/checkin", json!({"terms": 7})).await.0, StatusCode::OK);
        assert_eq!(post(&app, "/api/checkin", json!({})).await.0, StatusCode::OK);
        let (_, b) = get(&app, "/api/barrier").await;
        assert_eq!(
            (b["today"]["checkins"].clone(), b["today"]["terms_accepted"].clone()),
            (json!(4), json!(1))
        );
        let (_, r) = get(&app, "/api/checkin/records").await;
        let with_terms: Vec<&Value> = r["checkins"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c.get("terms").is_some())
            .collect();
        assert_eq!(with_terms.len(), 1);
        assert_eq!(with_terms[0]["terms"], "v1");
    }

    #[tokio::test]
    async fn the_records_view_has_rows_and_totals_and_never_a_token_or_a_full_member_id() {
        let (app, _s) = app();
        let (_, a) = post(&app, "/api/checkin", json!({"join": {"name": "Aina"}, "terms": "v1"})).await;
        let (_, b) = post(&app, "/api/checkin", json!({})).await;
        let (st, r) = get(&app, "/api/checkin/records?limit=50").await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(r["totals"], json!({"members": 1, "checkins": 2}));
        assert_eq!(r["members"].as_array().unwrap().len(), 1);
        assert_eq!(r["checkins"].as_array().unwrap().len(), 2);
        assert_eq!(r["checkins"][0]["number"], b["number"], "newest first");
        assert_eq!(r["checkins"][1]["member"], true);
        assert_eq!(r["members"][0]["name"], "Aina");
        let text = r.to_string();
        let id = a["member"]["id"].as_str().unwrap();
        for secret in [a["token"].as_str().unwrap(), b["token"].as_str().unwrap(), id] {
            assert!(!text.contains(secret), "leaked {secret}");
        }
        assert!(r["members"][0]["id_short"].as_str().unwrap().ends_with('\u{2026}'));
        assert_eq!(
            get(&app, "/api/checkin/records?limit=1").await.1["checkins"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            get(&app, "/api/checkin/records?limit=0").await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            get(&app, "/api/checkin/records?limit=201").await.0,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn check_ins_are_limited_to_twenty_a_minute_per_address() {
        let (app, _s) = app();
        for _ in 0..20 {
            assert_eq!(post(&app, "/api/checkin", json!({})).await.0, StatusCode::OK);
        }
        assert_eq!(
            post(&app, "/api/checkin", json!({})).await.0,
            StatusCode::TOO_MANY_REQUESTS
        );
        // another address has its own budget
        let req = Request::post("/api/checkin")
            .header("x-forwarded-for", "203.0.113.9")
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&app, req).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn at_most_500_active_tickets_then_a_plain_message() {
        let (app, state) = app();
        post(&app, "/api/barrier", json!({"mode": "closed"})).await;
        for _ in 0..crate::checkin::MAX_ACTIVE {
            state.auth.clear_limits();
            assert_eq!(post(&app, "/api/checkin", json!({})).await.0, StatusCode::OK);
        }
        state.auth.clear_limits();
        let (st, e) = post(&app, "/api/checkin", json!({})).await;
        assert_eq!(st, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            e["error"],
            "The line is full right now, please try again in a few minutes"
        );
    }

    #[tokio::test]
    async fn the_simulated_line_is_held_at_the_limit_under_auto_and_held_sim_grows() {
        let (app, state) = app();
        let (_, b) = post(&app, "/api/barrier", json!({"mode": "auto"})).await;
        let hold = b["hold_at"].as_u64().unwrap() as usize;
        {
            let mut i = state.lock();
            let mut c = i.sim.controls().clone();
            c.checkout_per_min = 40.0;
            i.sim.set_controls(c);
        }
        let mut peak = 0;
        for _ in 0..150 {
            state.lock().advance(50);
            state.checkin_refresh();
            peak = peak.max(state.lock().sim.queue_len());
        }
        let (_, b) = get(&app, "/api/barrier").await;
        assert!(b["held_sim"].as_u64().unwrap() > 0, "{b}");
        assert!(peak <= hold, "line peaked at {peak}, barrier holds at {hold}");
        assert_eq!(b["state"], "closed");
    }

    #[tokio::test]
    async fn scans_are_counted_and_insights_are_manager_only_and_work_in_memory() {
        let (app, _s) = app();
        assert_eq!(
            post(&app, "/api/checkin/scan", json!({})).await,
            (StatusCode::OK, json!({"ok": true}))
        );
        post(&app, "/api/checkin/scan", json!({})).await;
        post(&app, "/api/checkin", json!({"join": {}})).await;
        let (st, v) = get(&app, "/api/checkin/insights?days=7").await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["stored"], "memory");
        assert_eq!(v["days"].as_array().unwrap().len(), 7);
        assert_eq!(v["totals"]["scans"], 2);
        assert_eq!(v["totals"]["new_members"], 1);
        assert_eq!(
            get(&app, "/api/checkin/insights?days=0").await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            get(&app, "/api/checkin/insights?days=31").await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            get(&app, "/api/checkin/insights").await.1["days"]
                .as_array()
                .unwrap()
                .len(),
            14
        );

        let (room, _s) = room_app();
        let staff = join_as(&room, "Sam", "staff").await;
        let boss = join_as(&room, "Boss", "manager").await;
        assert_eq!(
            post(&room, "/api/checkin/scan", json!({})).await.0,
            StatusCode::OK,
            "no login for the page"
        );
        assert_eq!(get(&room, "/api/checkin/insights").await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(
            call_as(&room, "GET", "/api/checkin/insights", Some(&staff), None, &[])
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call_as(&room, "GET", "/api/checkin/insights", Some(&boss), None, &[])
                .await
                .0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn the_data_kept_page_says_what_check_ins_store() {
        let (app, _s) = app();
        let (_, v) = get(&app, "/api/data-kept").await;
        let text = v.to_string();
        assert!(text.contains("Customer check-ins: ticket times and the terms version agreed to"));
        assert!(text.contains("Members can be forgotten."));
    }

    #[tokio::test]
    async fn members_and_todays_counts_survive_a_restart_on_the_same_database() {
        let path = temp_db("restart");
        let (app, state) = with_db(&path).await;
        let (_, t) = post(&app, "/api/checkin", json!({"join": {"name": "Aina"}, "terms": "v1"})).await;
        let id = t["member"]["id"].as_str().unwrap().to_string();
        post(&app, "/api/checkin", json!({})).await;
        post(&app, "/api/checkin/scan", json!({})).await;
        state.checkin_tick_at(crate::checkin::Stamp::now());
        state.checkin_flush().await;
        assert_eq!(state.checkin_write_errors(), 0);
        let (_, b) = get(&app, "/api/barrier").await;
        assert_eq!(b["stored"], "sqlite");
        state.archive_db().unwrap().close().await;
        // a new process: the same file
        let (app2, state2) = with_db(&path).await;
        let (_, b2) = get(&app2, "/api/barrier").await;
        assert_eq!(b2["today"]["checkins"], 2);
        assert_eq!(b2["today"]["members"], 1);
        assert_eq!(b2["today"]["terms_accepted"], 1);
        assert_eq!(get(&app2, "/api/checkin/insights").await.1["totals"]["scans"], 1);
        // tickets that were open cannot be reached again, so they are no longer waiting
        assert_eq!(b2["waiting"], 0);
        // the member is still known: a returning visit counts
        let (_, t2) = post(&app2, "/api/checkin", json!({"member_id": id})).await;
        assert_eq!(t2["member"]["visits"], 2);
        assert_eq!(t2["number"], "A-003");
        // forgetting removes the row for good
        post(&app2, &format!("/api/checkin/member/{id}/forget"), json!({})).await;
        state2.checkin_flush().await;
        state2.archive_db().unwrap().close().await;
        let (app3, _s3) = with_db(&path).await;
        let (_, r) = get(&app3, "/api/checkin/records").await;
        assert_eq!(r["totals"]["members"], 0);
        assert_eq!(r["totals"]["checkins"], 3);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
