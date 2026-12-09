//! The session archive through the real routes: restart, reset, rooms and the status route.
//! Every test uses its own temp file; nothing here touches `data/`.

use super::testkit::*;
use crate::archive::Location;
use crate::routes::router;
use std::path::PathBuf;

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("flowline-archive-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn db(&self) -> PathBuf {
        self.0.join("session.sqlite3")
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A server state whose archive is `path`, as `main` sets it up (`local`: an open local host).
async fn boot(path: &std::path::Path, local: bool) -> (Router, Shared) {
    let auth = if local {
        crate::auth::Auth::open()
    } else {
        crate::auth::Auth::new(Some("4821".into()), Some("0000".into()))
    };
    let state = AppState::with_auth(space::Space::demo_concourse(), SettingsStore::load(None, None), auth);
    let (db, restored) = crate::archive::open(Location::Explicit(path.to_path_buf()), local, 500)
        .await
        .unwrap()
        .unwrap();
    state.set_archive(db, restored);
    (router(state.clone(), None), state)
}

async fn flush(state: &Shared) {
    state.archive_handle().unwrap().flush().await;
}

async fn history(app: &Router) -> Vec<Value> {
    let (st, v) = call(app, Request::get("/api/history").body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::OK);
    v.as_array().unwrap().clone()
}

fn kinds(h: &[Value], kind: &str) -> usize {
    h.iter().filter(|e| e["kind"] == kind).count()
}

#[tokio::test]
async fn events_survive_a_restart_without_replaying_tasks() {
    let dir = TempDir::new("restart");
    let (app, state) = boot(&dir.db(), true).await;
    let (st, task) = call(&app, post_json("/api/dispatch", json!({"action": "open_lane_2"}))).await;
    assert_eq!(st, StatusCode::OK, "{task}");
    let (st, done) = call(&app, post_json(&format!("/api/tasks/{}/done", task["id"]), json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{done}");
    assert_eq!(done["status"], "done");
    let before = history(&app).await;
    assert_eq!(kinds(&before, "done"), 1);
    flush(&state).await;
    drop((app, state));

    let (app, _state) = boot(&dir.db(), true).await;
    let after = history(&app).await;
    assert_eq!(
        kinds(&after, "done"),
        1,
        "the completed intervention comes back exactly once"
    );
    // the list as it was, then this run's own start-up note
    assert_eq!(after[..before.len()], before[..]);
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    let (_, tasks) = call(&app, Request::get("/api/tasks").body(Body::empty()).unwrap()).await;
    assert_eq!(tasks, json!([]), "old tasks must not act on a fresh floor");
}

#[tokio::test]
async fn reset_starts_a_fresh_timeline_but_keeps_the_archive() {
    let dir = TempDir::new("reset");
    let (app, state) = boot(&dir.db(), true).await;
    state.lock().log("check", "before the reset".into());
    let (st, _) = call(&app, post_json("/api/scenario", json!({"reset": true}))).await;
    assert_eq!(st, StatusCode::OK);
    state.lock().log("check", "after the reset".into());
    flush(&state).await;
    let texts = |h: &[Value]| {
        h.iter()
            .map(|e| e["text"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert!(!texts(&history(&app).await).iter().any(|t| t == "before the reset"));
    drop((app, state));

    let (app, state) = boot(&dir.db(), true).await;
    let restored = texts(&history(&app).await);
    assert!(restored.iter().any(|t| t == "after the reset"), "{restored:?}");
    assert!(!restored.iter().any(|t| t == "before the reset"), "{restored:?}");
    // The old event is still in the file; Reset only hides it.
    flush(&state).await;
    let (_, status) = call(&app, Request::get("/api/archive").body(Body::empty()).unwrap()).await;
    assert!(status["events"].as_u64().unwrap() >= 3, "{status}");
}

#[tokio::test]
async fn each_room_starts_its_own_timeline() {
    let dir = TempDir::new("rooms");
    // an open local host writes first
    let (_app, state) = boot(&dir.db(), true).await;
    state.lock().log("check", "local host".into());
    flush(&state).await;
    drop((_app, state));
    // room A: sees nothing of the local run, writes its own
    let (_app, room_a) = boot(&dir.db(), false).await;
    assert!(room_a.lock().history.is_empty(), "a room never reads local history");
    room_a.lock().log("check", "room A".into());
    flush(&room_a).await;
    drop((_app, room_a));
    // room B (a later room on the same file): sees neither
    let (_app, room_b) = boot(&dir.db(), false).await;
    assert!(room_b.lock().history.is_empty(), "no other room's history");
    drop((_app, room_b));
    // the local host again: its own run only, never a room's
    let (_app, local) = boot(&dir.db(), true).await;
    let texts: Vec<String> = local.lock().history.iter().map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t == "local host"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "room A"), "{texts:?}");
}

#[tokio::test]
async fn status_reports_counts_file_name_and_retention_window() {
    let dir = TempDir::new("status");
    let (app, state) = boot(&dir.db(), true).await;
    {
        // 25 simulated seconds: samples at 0, 5, 10, 15, 20 s; grids at 0, 10, 20 s.
        // the sim loop advances a few steps per tick; the archive samples at the end of each
        for _ in 0..25 {
            state.lock().advance(10);
        }
    }
    flush(&state).await;
    let (st, v) = call(&app, Request::get("/api/archive").body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["enabled"], true);
    assert_eq!(v["path"], "session.sqlite3", "file name only");
    assert!(v["events"].as_u64().unwrap() >= 1, "{v}");
    let zones = v["zone_counts"].as_u64().unwrap();
    assert!(zones >= 15, "five or six samples of three zones: {v}");
    let grids = v["grid_frames"].as_u64().unwrap();
    assert!(
        (2..=4).contains(&grids),
        "about every second sample carries a grid: {v}"
    );
    assert!(v["size_bytes"].as_u64().unwrap() > 0);
    assert!(v["oldest"].as_str().unwrap().ends_with('Z'));
    assert_eq!(state.archive_handle().unwrap().dropped(), 0);
}

#[tokio::test]
async fn status_is_off_without_an_archive_and_follows_the_room_rules() {
    let (app, _) = app();
    let (st, v) = call(&app, Request::get("/api/archive").body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        v,
        json!({"enabled": false, "events": 0, "zone_counts": 0, "grid_frames": 0})
    );
    let (st, v) = call(&app, Request::get("/api/data-kept").body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::OK);
    assert!(v["stored"][0].as_str().unwrap().contains("memory only"));

    let dir = TempDir::new("rules");
    let (app, _state) = boot(&dir.db(), false).await;
    let (st, _, _) = call_as(&app, "GET", "/api/archive", None, None, &[]).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "no session, no status");
    let staff = join_as(&app, "Sam", "staff").await;
    let (st, _, _) = call_as(&app, "GET", "/api/archive", Some(&staff), None, &[]).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "managers only, like the other status routes");
    let boss = join_as(&app, "Tuan", "manager").await;
    let (st, v, _) = call_as(&app, "GET", "/api/archive", Some(&boss), None, &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["enabled"], true);
}
