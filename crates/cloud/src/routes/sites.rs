//! Sites and floor plans: the site picker, the plan editor's check/save/delete and the site switch.

use super::common::*;
use crate::auth::ApiErr as ApiError;
use crate::state::Shared;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Value, json};

pub(super) async fn get_space(State(s): State<Shared>) -> Json<space::Space> {
    Json(s.space())
}

/// One built-in site as the site picker lists it.
#[derive(Serialize)]
pub(super) struct SiteInfo {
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

pub(super) fn site_info(sp: &space::Space, active: &str) -> SiteInfo {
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

pub(super) async fn get_sites(State(s): State<Shared>) -> Json<Vec<SiteInfo>> {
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
pub(super) async fn get_site_space(Path(id): Path<String>) -> ApiResult<space::Space> {
    space::Space::by_id(&id)
        .map(Json)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("There is no floor plan \"{id}\".")))
}

/// Read a floor plan from the request body with a plain message when it is not one.
pub(super) fn read_space(body: Value) -> Result<space::Space, ApiError> {
    serde_json::from_value(body).map_err(|e| bad(format!("That is not a floor plan Flowline can read ({e}).")))
}

/// Validate a floor plan without saving it.
pub(super) async fn check_space(Json(body): Json<Value>) -> ApiResult<space::SpaceCheck> {
    Ok(Json(sim::check_space(&read_space(body)?)))
}

/// Save a custom floor plan: a new `custom-<n>` id for an empty or built-in id, an update for a custom
/// id. 400 `{ error, check }` when the check fails.
pub(super) async fn save_space(State(s): State<Shared>, Json(body): Json<Value>) -> Result<Json<SiteInfo>, Response> {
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
    // the plan may have changed under the same id: its old evaluation and staffing plans are stale
    super::eval::forget(&s, &saved.id);
    super::staffing::forget(&saved.id);
    let active = s.space().id;
    if active == saved.id {
        super::eval::warm(&s);
    }
    Ok(Json(site_info(&saved, &active)))
}

/// Delete a custom floor plan (never the live one, never a built-in one).
pub(super) async fn delete_space(State(s): State<Shared>, Path(id): Path<String>) -> ApiResult<Value> {
    use crate::state::DeleteError;
    match s.delete_space(&id) {
        Ok(()) => {
            super::eval::forget(&s, &id);
            super::staffing::forget(&id);
            Ok(Json(json!({ "ok": true })))
        }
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
pub(super) struct SiteBody {
    id: String,
}

/// Manager only (staff are refused by the guard): reset the live floor to another site.
pub(super) async fn post_site(State(s): State<Shared>, Json(b): Json<SiteBody>) -> ApiResult<SiteInfo> {
    let sp = s.switch_site(b.id.trim()).map_err(bad)?;
    super::eval::warm(&s);
    Ok(Json(site_info(&sp, &sp.id)))
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    #[tokio::test]
    async fn space_endpoint() {
        let (app, _) = app();
        let (st, v) = call(&app, Request::get("/api/space").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        assert!(v["width_m"].as_f64().unwrap() > 0.0);
        assert!(v["zones"].as_array().unwrap().len() >= 3);
    }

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
        assert_eq!(ids, space::Space::SITE_IDS);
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
            (StatusCode::OK, Some(space::Space::SITE_IDS.len()))
        );
        let (st, _, _) = call_as(&app, "POST", "/api/site", Some(&boss), body, &[]).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(state.space().id, "mall-supermarket");
        // the room and its sessions survive the switch
        let (st, v, _) = call_as(&app, "GET", "/api/me", Some(&aina), None, &[]).await;
        assert_eq!((st, v["role"].clone()), (StatusCode::OK, json!("staff")));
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
