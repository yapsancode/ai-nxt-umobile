//! Exercise the same HTTP contract as the dashboard across two real server processes.
use serde_json::{Value, json};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
async fn start(dir: &Path) -> (Server, String) {
    let bind = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = bind.local_addr().unwrap().port();
    drop(bind);
    let child = Command::new(env!("CARGO_BIN_EXE_cloud"))
        .env("PORT", port.to_string())
        .env("FLOWLINE_DATA_DIR", dir)
        .env("FLOWLINE_DB", dir.join("test.sqlite3"))
        .env("TOKENHUB_API_KEY", "offline-test-no-provider-calls")
        .env("TELEGRAM_BOT_TOKEN", "")
        .env("TELEGRAM_CHAT_ID", "")
        .env_remove("FLOWLINE_ROOM")
        .env_remove("FLOWLINE_PUBLIC")
        .env_remove("FLOWLINE_ADMIN_PIN")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let server = Server(child);
    let base = format!("http://127.0.0.1:{port}/api");
    for _ in 0..100 {
        if reqwest::get(format!("{base}/health"))
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            return (server, base);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("test server did not start");
}
async fn post(base: &str, path: &str, body: Value) -> Value {
    reqwest::Client::new()
        .post(format!("{base}/{path}"))
        .json(&body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}
async fn get(base: &str, path: &str) -> Value {
    reqwest::get(format!("{base}/{path}"))
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}
#[tokio::test]
async fn dashboard_history_survives_restart_without_replaying_staff_tasks() {
    let parent = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = Dir(parent.join(format!(
        "flowline-restart-{}-{}",
        std::process::id(),
        getrandom::u64().unwrap()
    )));
    std::fs::create_dir(&dir.0).unwrap();
    let (server, base) = start(&dir.0).await;
    let task = post(&base, "dispatch", json!({"action":"open_lane_2"})).await;
    let done = post(&base, &format!("tasks/{}/done", task["id"]), json!({})).await;
    assert_eq!(done["status"], "done");
    drop(server); // Kill immediately after the HTTP acknowledgement: no graceful flush to help the test.
    let (_server, base) = start(&dir.0).await;
    let history = get(&base, "history").await;
    let done: Vec<_> = history
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "done")
        .collect();
    assert_eq!(
        done.len(),
        1,
        "completed intervention must survive restart exactly once"
    );
    assert!(done[0]["text"].as_str().unwrap().contains("Open another till now"));
    assert_eq!(
        get(&base, "tasks").await,
        json!([]),
        "old tasks must not act on a fresh floor"
    );
}
