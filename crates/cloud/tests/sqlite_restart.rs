//! The same HTTP contract the dashboard uses, across real server processes: the event list is
//! restored after a restart, Reset starts a fresh timeline, and an explicit but unusable
//! FLOWLINE_DB stops the server with a message. Everything lives in a temp folder, never `data/`.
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

fn command(dir: &Path, db: &Path, port: u16) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_cloud"));
    c.env("PORT", port.to_string())
        .env("FLOWLINE_DB", db)
        .env("FLOWLINE_SPACES_DIR", dir.join("spaces"))
        .env("FLOWLINE_HISTORY_DIR", dir.join("history"))
        .env("TOKENHUB_API_KEY", "offline-test-no-provider-calls")
        .env("TELEGRAM_BOT_TOKEN", "")
        .env("TELEGRAM_CHAT_ID", "")
        .env_remove("FLOWLINE_ROOM")
        .env_remove("FLOWLINE_PUBLIC")
        .env_remove("FLOWLINE_ADMIN_PIN")
        .env_remove("FLOWLINE_SITE")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

fn free_port() -> u16 {
    let bind = TcpListener::bind("127.0.0.1:0").unwrap();
    bind.local_addr().unwrap().port()
}

async fn start(dir: &Path) -> (Server, String) {
    let port = free_port();
    let server = Server(command(dir, &dir.join("test.sqlite3"), port).spawn().unwrap());
    let base = format!("http://127.0.0.1:{port}/api");
    for _ in 0..200 {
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

/// Wait until the writer has committed at least `n` events (the dashboard never waits for this).
async fn wait_for_events(base: &str, n: u64) {
    for _ in 0..200 {
        if get(base, "archive").await["events"].as_u64().unwrap_or(0) >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the archive never reached {n} events");
}

fn texts(history: &Value) -> Vec<String> {
    history
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap().to_string())
        .collect()
}

fn temp_dir(name: &str) -> Dir {
    let parent = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = Dir(parent.join(format!(
        "flowline-{name}-{}-{}",
        std::process::id(),
        getrandom::u64().unwrap()
    )));
    std::fs::create_dir(&dir.0).unwrap();
    dir
}

#[tokio::test]
async fn dashboard_history_survives_restart_and_reset_starts_fresh() {
    let dir = temp_dir("restart");
    let (server, base) = start(&dir.0).await;
    let status = get(&base, "archive").await;
    assert_eq!(status["enabled"], true);
    assert_eq!(status["path"], "test.sqlite3");
    post(&base, "scenario", json!({"preset": "spot"})).await;
    let first = texts(&get(&base, "history").await);
    assert!(!first.is_empty());
    wait_for_events(&base, first.len() as u64).await;
    drop(server);

    let (server, base) = start(&dir.0).await;
    let restored = texts(&get(&base, "history").await);
    for line in &first {
        assert!(restored.contains(line), "restored list is missing: {line}");
    }
    assert_eq!(
        get(&base, "tasks").await,
        json!([]),
        "old tasks must not act on a fresh floor"
    );

    let n = get(&base, "archive").await["events"].as_u64().unwrap();
    post(&base, "scenario", json!({"reset": true})).await;
    wait_for_events(&base, n + 1).await;
    drop(server);

    let (_server, base) = start(&dir.0).await;
    let after_reset = texts(&get(&base, "history").await);
    assert!(
        !after_reset.iter().any(|t| t.contains("Spot a queue")),
        "a reset hides the earlier timeline after a restart: {after_reset:?}"
    );
}

#[tokio::test]
async fn an_explicit_but_unusable_database_stops_startup_with_a_message() {
    let dir = temp_dir("badpath");
    let blocker = dir.0.join("blocker");
    std::fs::write(&blocker, b"a file, not a folder").unwrap();
    let out = command(&dir.0, &blocker.join("x.sqlite3"), free_port())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("FLOWLINE_DB"), "{err}");
}
