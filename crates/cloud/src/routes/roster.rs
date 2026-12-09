//! The team roster: who is on shift, where they are, who is nearest, and the join link.

use super::common::*;
use crate::auth::{ApiErr as ApiError, Ctx, Role};
use crate::state::Shared;
use crate::team::{self, Place, TeamMember};
use axum::Extension;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use serde_json::{Value, json};

/// The roster, everyone on shift with their status and where they are (manager).
pub(super) async fn get_team(State(s): State<Shared>) -> Json<Vec<TeamMember>> {
    s.sweep_team();
    Json(s.lock().roster.members().to_vec())
}

/// Named spots on the floor for the "I'm at ..." picker.
pub(super) async fn get_places(State(s): State<Shared>) -> Json<Vec<Place>> {
    Json(team::places(&s.space()))
}

#[derive(serde::Deserialize)]
pub(super) struct LocationBody {
    label: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    /// A manager may set someone else's spot.
    member: Option<String>,
}

/// "I'm at ...": by place name, or by x and y in metres.
pub(super) async fn post_location(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
    Json(b): Json<LocationBody>,
) -> ApiResult<TeamMember> {
    let xy = match (b.x, b.y) {
        (Some(x), Some(y)) => Some((x, y)),
        (None, None) => None,
        _ => return Err(bad("give both x and y, in metres")),
    };
    let place = team::place_at(&s.space(), b.label.as_deref(), xy).map_err(bad)?;
    let manager = s.auth.whoami(&ctx.key).map(|(_, r)| r == Role::Manager).unwrap_or(true);
    let mut inner = s.lock();
    let id = match b.member {
        Some(id) if manager => id,
        Some(_) => return Err(ApiError(StatusCode::FORBIDDEN, "Manager only".into())),
        None => inner
            .roster
            .by_token(&ctx.key)
            .map(|m| m.id.clone())
            .ok_or_else(|| bad("join the room as staff to share where you are"))?,
    };
    let m = inner
        .roster
        .get_mut(&id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no team member {id}")))?;
    m.location = Some(place);
    Ok(Json(m.clone()))
}

#[derive(serde::Deserialize)]
pub(super) struct SuggestQuery {
    x: Option<f64>,
    y: Option<f64>,
}

/// The nearest free member to a spot, and everyone free ranked by distance.
pub(super) async fn suggest(State(s): State<Shared>, Query(q): Query<SuggestQuery>) -> ApiResult<Value> {
    let (Some(x), Some(y)) = (q.x, q.y) else {
        return Err(bad("give x and y in metres"));
    };
    if !x.is_finite() || !y.is_finite() {
        return Err(bad("x and y must be numbers"));
    }
    s.sweep_team();
    let inner = s.lock();
    let ranked = inner.roster.ranked(x, y);
    let r1 = |d: f64| (d * 10.0).round() / 10.0;
    let Some((m, d)) = ranked.first() else {
        return Ok(Json(Value::Null));
    };
    // the nearest free member, flat (id, name, distance_m, location) and whole (member); then everyone free
    Ok(Json(json!({
        "id": m.id, "name": m.name, "distance_m": d.map(r1), "location": m.location, "member": m,
        "ranked": ranked.iter().map(|(m, d)| json!({
            "id": m.id, "name": m.name, "distance_m": d.map(r1),
        })).collect::<Vec<_>>(),
    })))
}

#[derive(serde::Deserialize)]
pub(super) struct RosterBody {
    names: Vec<String>,
}

/// Set the shift: add the names that are missing, drop typed names nobody has signed in as.
pub(super) async fn set_roster(State(s): State<Shared>, Json(b): Json<RosterBody>) -> ApiResult<Vec<TeamMember>> {
    if b.names.len() > team::MAX_MEMBERS {
        return Err(bad(format!("at most {} people on a shift", team::MAX_MEMBERS)));
    }
    s.sweep_team();
    let open_mode = !s.auth.room_required();
    let mut inner = s.lock();
    if !inner.roster.set_names(&b.names, open_mode) {
        return Err(bad("the roster is full"));
    }
    Ok(Json(inner.roster.members().to_vec()))
}

#[derive(serde::Deserialize)]
pub(super) struct RemoveBody {
    id: String,
}

/// Take someone off the shift: their open task goes back to everyone and their device signs out.
pub(super) async fn remove(State(s): State<Shared>, Json(b): Json<RemoveBody>) -> ApiResult<Vec<TeamMember>> {
    let (list, token) = {
        let mut inner = s.lock();
        let m = inner
            .roster
            .remove(&b.id)
            .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no team member {}", b.id)))?;
        let back = team::release_tasks(&mut inner, &m.id);
        inner.log(
            "team",
            if back {
                format!("{} left the shift; task back to unassigned", m.name)
            } else {
                format!("{} left the shift", m.name)
            },
        );
        (inner.roster.members().to_vec(), m.token)
    };
    if let Some(t) = token {
        s.auth.leave(&t);
    }
    Ok(Json(list))
}

/// The link a phone opens to join this shift (the web turns it into a QR code).
pub(super) async fn join_qr(State(s): State<Shared>, headers: HeaderMap) -> ApiResult<Value> {
    let Some(code) = s.auth.room() else {
        return Err(ApiError(StatusCode::NOT_FOUND, "this server has no room code".into()));
    };
    let header = |k: &str| {
        headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(',').next().unwrap_or("").trim().to_string())
    };
    let host = header("x-forwarded-host")
        .or_else(|| header("host"))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "localhost:8080".into());
    let scheme = header("x-forwarded-proto")
        .filter(|p| p == "https" || p == "http")
        .unwrap_or_else(|| "http".into());
    Ok(Json(json!({
        "code": code,
        "room": code,
        "url": format!("{scheme}://{host}/?room={code}"),
    })))
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    async fn staff(app: &Router, name: &str) -> (String, String) {
        let tok = join_as(app, name, "staff").await;
        let (_, me, _) = call_as(app, "GET", "/api/me", Some(&tok), None, &[]).await;
        (tok, me["member"].as_str().expect("staff have a member id").to_string())
    }

    async fn send(app: &Router, boss: &str, assignee: Option<&str>) -> (StatusCode, Value) {
        let mut body = json!({"action": "open_lane_2"});
        if let Some(a) = assignee {
            body["assignee"] = json!(a);
        }
        let (st, v, _) = call_as(app, "POST", "/api/dispatch", Some(boss), Some(body), &[]).await;
        (st, v)
    }

    #[tokio::test]
    async fn staff_joining_appear_in_the_roster_and_assign_works() {
        let (app, state) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let (aina, aina_id) = staff(&app, "Aina").await;
        let (_, bo_id) = staff(&app, "Bo").await;
        let (st, team, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        assert_eq!(st, StatusCode::OK);
        let names: Vec<&str> = team
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Aina", "Bo"], "managers are not on the roster");
        assert_eq!(team[0]["status"], "free");

        // assign to Aina: the task carries her id and pin, she is on_task
        let (st, t) = send(&app, &boss, Some(&aina_id)).await;
        assert_eq!(st, StatusCode::OK, "{t}");
        assert_eq!(
            (t["assignee"].as_str(), t["assignee_name"].as_str()),
            (Some(aina_id.as_str()), Some("Aina"))
        );
        assert_eq!(
            (t["state"].as_str(), t["status"].as_str()),
            (Some("sent"), Some("sent"))
        );
        assert_eq!(t["pin"]["label"], "Checkout 2");
        assert!(t["pin"]["x"].is_number() && t["pin"]["y"].is_number());
        let (_, team, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        assert_eq!(team[0]["status"], "on_task");
        assert_eq!(team[0]["task_id"], t["id"]);
        assert!(team[0]["task_since"].is_string());
        // a busy or unknown member cannot be assigned
        let (st, _) = send(&app, &boss, Some(&aina_id)).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let (st, _) = send(&app, &boss, Some("m99")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        // Bo may not take Aina's task; Aina walks it through accept, on the way, done
        let id = t["id"].as_u64().unwrap();
        let (bo_tok, _) = staff(&app, "Cy").await;
        let (st, v, _) = call_as(
            &app,
            "POST",
            &format!("/api/tasks/{id}/ack"),
            Some(&bo_tok),
            Some(json!({})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
        assert!(v["error"].as_str().unwrap().contains("Aina"));
        let step = |what: &'static str| {
            let app = app.clone();
            let tok = aina.clone();
            async move {
                call_as(
                    &app,
                    "POST",
                    &format!("/api/tasks/{id}/{what}"),
                    Some(&tok),
                    Some(json!({})),
                    &[],
                )
                .await
            }
        };
        let (_, v, _) = step("ack").await;
        assert_eq!(
            (v["state"].as_str(), v["status"].as_str()),
            (Some("accepted"), Some("acknowledged"))
        );
        let (_, v, _) = step("on_way").await;
        assert_eq!(
            (v["state"].as_str(), v["status"].as_str()),
            (Some("on_way"), Some("acknowledged"))
        );
        assert!(!state.lock().sim.controls().lane2);
        let (_, v, _) = step("done").await;
        assert_eq!(v["state"], "done");
        assert!(state.lock().sim.controls().lane2, "done applies the action");
        let (_, team, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        assert_eq!(team[0]["status"], "free", "done frees the person");
        assert!(team[0]["task_id"].is_null());
        assert_ne!(aina_id, bo_id);
    }

    #[tokio::test]
    async fn first_to_accept_an_everyone_task_wins() {
        let (app, _) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let (aina, aina_id) = staff(&app, "Aina").await;
        let (bo, _) = staff(&app, "Bo").await;
        let (st, t) = send(&app, &boss, None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(t["assignee"].is_null());
        let id = t["id"].as_u64().unwrap();
        let ack = |tok: &str| {
            let (app, tok) = (app.clone(), tok.to_string());
            async move {
                call_as(
                    &app,
                    "POST",
                    &format!("/api/tasks/{id}/ack"),
                    Some(&tok),
                    Some(json!({})),
                    &[],
                )
                .await
            }
        };
        let (st, v, _) = ack(&aina).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["assignee"], aina_id.as_str());
        assert_eq!(v["assignee_name"], "Aina");
        let (st, v, _) = ack(&bo).await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");
        let (_, team, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        let status: Vec<&str> = team
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["status"].as_str().unwrap())
            .collect();
        assert_eq!(status, ["on_task", "free"]);
        // she cannot accept a second everyone-task while on the first
        let (_, t2) = send(&app, &boss, None).await;
        let id2 = t2["id"].as_u64().unwrap();
        let (st, v, _) = call_as(
            &app,
            "POST",
            &format!("/api/tasks/{id2}/ack"),
            Some(&aina),
            Some(json!({})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");
        // "can't" with a reason frees her and records why
        let (st, v, _) = call_as(
            &app,
            "POST",
            &format!("/api/tasks/{id}/decline"),
            Some(&aina),
            Some(json!({"reason": "  helping at the door "})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["state"].as_str(), v["cant_reason"].as_str()),
            (Some("cant"), Some("helping at the door"))
        );
        assert_eq!(v["status"], "declined");
    }

    #[tokio::test]
    async fn a_device_that_goes_quiet_for_30_s_is_offline_and_its_task_returns() {
        let (app, state) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let (aisha, aisha_id) = staff(&app, "Aisha").await;
        let (_, t) = send(&app, &boss, Some(&aisha_id)).await;
        let id = t["id"].as_u64().unwrap();
        let (_, v, _) = call_as(
            &app,
            "POST",
            &format!("/api/tasks/{id}/ack"),
            Some(&aisha),
            Some(json!({})),
            &[],
        )
        .await;
        assert_eq!(v["state"], "accepted");
        // 29 s quiet: still here; 31 s: offline
        state.auth.backdate(&aisha, 29);
        let (_, team, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        assert_eq!(team[0]["status"], "on_task");
        state.auth.backdate(&aisha, 31);
        let (_, team, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        assert_eq!(team[0]["status"], "offline");
        assert!(team[0]["task_id"].is_null());
        let (_, tasks, _) = call_as(&app, "GET", "/api/tasks", Some(&boss), None, &[]).await;
        let t = &tasks[0];
        assert_eq!(
            (t["state"].as_str(), t["status"].as_str()),
            (Some("sent"), Some("sent"))
        );
        assert!(t["assignee"].is_null() && t["ack"].is_null() && t["ack_by"].is_null());
        let (_, hist, _) = call_as(&app, "GET", "/api/history", Some(&boss), None, &[]).await;
        assert!(
            hist.as_array()
                .unwrap()
                .iter()
                .any(|e| e["text"] == "Aisha went offline; task back to unassigned"),
            "{hist}"
        );
        // an offline person cannot be assigned
        let (st, v) = send(&app, &boss, Some(&aisha_id)).await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");
        // an open stream keeps a quiet device online
        let (_, bo_id) = staff(&app, "Bo").await;
        let bo_tok = state.lock().roster.get(&bo_id).unwrap().token.clone().unwrap();
        state.auth.stream_opened(&bo_tok);
        state.auth.backdate(&bo_tok, 120);
        let (_, team, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        assert_eq!(team[1]["status"], "free");
        // when the person is heard from again they are free
        let (st, _, _) = call_as(&app, "GET", "/api/tasks", Some(&aisha), None, &[]).await;
        assert_eq!(st, StatusCode::OK);
        let (_, team, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        assert_eq!(team[0]["status"], "free");
    }

    #[tokio::test]
    async fn suggest_picks_the_nearest_free_member_and_location_sets_it() {
        let (app, _) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let (aina, aina_id) = staff(&app, "Aina").await;
        let (bo, bo_id) = staff(&app, "Bo").await;
        let (_, places, _) = call_as(&app, "GET", "/api/team/places", Some(&aina), None, &[]).await;
        assert!(places.as_array().unwrap().iter().any(|p| p["label"] == "Checkout 1"));
        // Aina by place name, Bo by coordinates
        let (st, v, _) = call_as(
            &app,
            "POST",
            "/api/team/location",
            Some(&aina),
            Some(json!({"label": "Checkout 1"})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["location"]["label"], "Checkout 1");
        let (ax, ay) = (
            v["location"]["x"].as_f64().unwrap(),
            v["location"]["y"].as_f64().unwrap(),
        );
        let (st, v, _) = call_as(
            &app,
            "POST",
            "/api/team/location",
            Some(&bo),
            Some(json!({"x": 1.0, "y": 13.0})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert!(v["location"]["label"].is_string());
        // bad input
        for body in [
            json!({"x": 1.0}),
            json!({"label": "the moon"}),
            json!({"x": -4.0, "y": 1.0}),
            json!({}),
        ] {
            let (st, _, _) = call_as(&app, "POST", "/api/team/location", Some(&aina), Some(body.clone()), &[]).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "{body}");
        }
        // staff cannot move someone else
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/team/location",
            Some(&aina),
            Some(json!({"label": "Checkout 1", "member": bo_id})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let url = format!("/api/team/suggest?x={}&y={}", ax + 0.5, ay);
        let (st, v, _) = call_as(&app, "GET", &url, Some(&boss), None, &[]).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["member"]["id"], aina_id.as_str());
        assert!((v["distance_m"].as_f64().unwrap() - 0.5).abs() < 0.11, "{v}");
        assert_eq!(v["ranked"].as_array().unwrap().len(), 2);
        let (_, v, _) = call_as(&app, "GET", "/api/team/suggest?x=1&y=13", Some(&boss), None, &[]).await;
        assert_eq!(v["member"]["id"], bo_id.as_str());
        // once Bo is busy he is not suggested
        let (_, t) = send(&app, &boss, Some(&bo_id)).await;
        assert_eq!(t["assignee"], bo_id.as_str());
        let (_, v, _) = call_as(&app, "GET", "/api/team/suggest?x=1&y=13", Some(&boss), None, &[]).await;
        assert_eq!(v["member"]["id"], aina_id.as_str());
        let (st, _, _) = call_as(&app, "GET", "/api/team/suggest?x=1", Some(&boss), None, &[]).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        // staff may not read the roster or ask for suggestions
        let (st, _, _) = call_as(&app, "GET", "/api/team", Some(&aina), None, &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn shift_roster_remove_and_join_url() {
        let (app, _) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let (st, v, _) = call_as(
            &app,
            "POST",
            "/api/team/roster",
            Some(&boss),
            Some(json!({"names": ["Aisha", " Bo ", "aisha"]})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let names: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Aisha", "Bo"]);
        assert!(
            v.as_array().unwrap().iter().all(|m| m["status"] == "offline"),
            "not signed in yet"
        );
        // Aisha joins with the code and claims the typed name
        let (tok, id) = staff(&app, "aisha").await;
        let (_, v, _) = call_as(&app, "GET", "/api/team", Some(&boss), None, &[]).await;
        assert_eq!(v.as_array().unwrap().len(), 2);
        assert_eq!(
            (v[0]["id"].as_str(), v[0]["status"].as_str()),
            (Some(id.as_str()), Some("free"))
        );
        // remove her: her session ends
        let (st, v, _) = call_as(
            &app,
            "POST",
            "/api/team/remove",
            Some(&boss),
            Some(json!({"id": id})),
            &[],
        )
        .await;
        assert_eq!((st, v.as_array().unwrap().len()), (StatusCode::OK, 1));
        let (st, _, _) = call_as(&app, "GET", "/api/tasks", Some(&tok), None, &[]).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/team/remove",
            Some(&boss),
            Some(json!({"id": "m77"})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        // the join link carries the room code and follows the host and scheme
        let (_, v, _) = call_as(
            &app,
            "GET",
            "/api/join-qr",
            Some(&boss),
            None,
            &[("host", "192.168.0.7:8080")],
        )
        .await;
        assert_eq!(v["url"], "http://192.168.0.7:8080/?room=4821");
        let (_, v, _) = call_as(
            &app,
            "GET",
            "/api/join-qr",
            Some(&boss),
            None,
            &[("host", "flow.example"), ("x-forwarded-proto", "https")],
        )
        .await;
        assert_eq!(
            (v["url"].as_str(), v["room"].as_str()),
            (Some("https://flow.example/?room=4821"), Some("4821"))
        );
        // staff cannot read it
        let aina = join_as(&app, "Aina", "staff").await;
        let (st, _, _) = call_as(&app, "GET", "/api/join-qr", Some(&aina), None, &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn open_mode_keeps_working_with_one_local_manager() {
        let (app, _) = app();
        // no roster needed: an everyone-task is accepted and finished by the local manager
        let (_, t) = call(&app, post_json("/api/dispatch", json!({"action": "open_lane_2"}))).await;
        let id = t["id"].as_u64().unwrap();
        assert!(t["assignee"].is_null() && t["pin"]["label"] == "Checkout 2");
        let (st, v) = call(&app, post_json(&format!("/api/tasks/{id}/ack"), json!({}))).await;
        assert_eq!((st, v["state"].as_str()), (StatusCode::OK, Some("accepted")));
        let (_, v) = call(&app, post_json(&format!("/api/tasks/{id}/done"), json!({}))).await;
        assert_eq!(v["state"], "done");
        // typed names are free (there are no devices) and can be assigned; the manager acts for them
        let (_, v) = call(&app, post_json("/api/team/roster", json!({"names": ["Aisha"]}))).await;
        assert_eq!(v[0]["status"], "free");
        let mid = v[0]["id"].as_str().unwrap().to_string();
        let (_, v) = call(
            &app,
            post_json("/api/team/location", json!({"member": mid, "label": "Checkout 1"})),
        )
        .await;
        assert_eq!(v["location"]["label"], "Checkout 1");
        let (st, t) = call(
            &app,
            post_json("/api/tasks", json!({"action": "fold_line", "assignee": mid})),
        )
        .await;
        assert_eq!((st, t["assignee_name"].as_str()), (StatusCode::OK, Some("Aisha")));
        let id = t["id"].as_u64().unwrap();
        let (st, _) = call(&app, post_json(&format!("/api/tasks/{id}/ack"), json!({}))).await;
        assert_eq!(st, StatusCode::OK);
        let (_, v) = call(&app, get("/api/team")).await;
        assert_eq!(
            v[0]["status"], "on_task",
            "no device means no offline sweep in open mode"
        );
        let (st, _) = call(&app, get("/api/join-qr")).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "no room code, no QR");
        // self location needs a device
        let (st, _) = call(&app, post_json("/api/team/location", json!({"label": "Checkout 1"}))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }
}
