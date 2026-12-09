//! Flowline API server. `cargo run -p cloud` → http://localhost:8080 (PORT overrides).
//! Runs the simulated floor live, streams frames over SSE and serves the REST API in
//! `web/src/api/types.ts`. If `web/dist` exists it is served at `/`.

mod ai;
mod auth;
mod floor_alerts;
mod ids;
mod link;
mod routes;
mod settings;
mod staff_brief;
mod state;
mod telegram;

use settings::{SettingsStore, read_dotenv};
use std::path::{Path, PathBuf};

/// The repo root: two levels above this crate, falling back to the current directory.
fn workspace_root() -> PathBuf {
    let from_manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if from_manifest.join("Cargo.toml").exists() {
        return from_manifest.canonicalize().unwrap_or(from_manifest);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let root = workspace_root();
    // Key sources, in order: saved settings file, TOKENHUB_API_KEY env var, `.env` in the repo root.
    let env_key = std::env::var("TOKENHUB_API_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| read_dotenv(&root.join(".env"), "TOKENHUB_API_KEY"));
    let data = std::env::var_os("FLOWLINE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("data"));
    let store = SettingsStore::load(Some(data.join("settings.json")), env_key);
    tracing::info!("AI key available: {}", store.public().api_key_set);

    let auth = auth::Auth::from_env();
    match auth.room() {
        // The code is meant to be read off the host's screen; the PIN is never printed.
        Some(code) => tracing::info!("room code: {code} (visitors must join; settings need FLOWLINE_ADMIN_PIN)"),
        None => tracing::info!("no room code: the server is open (local use)"),
    }
    let path = std::env::var_os("FLOWLINE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| data.join("flowline.sqlite3"));
    let (archive, history) = if path == Path::new("off") {
        (None, Vec::new())
    } else {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let db = store::Archive::open(&path, !auth.room_required()).await?;
        let history = db.history(500).await?;
        tracing::info!("SQLite archive ready: {}", path.display());
        (Some(db), history)
    };
    // FLOWLINE_SITE picks the starting site (demo-concourse, mall-supermarket); managers can switch later
    let site = std::env::var("FLOWLINE_SITE").ok().filter(|s| !s.trim().is_empty());
    let space = match site.as_deref().map(|id| (id, space::Space::by_id(id.trim()))) {
        Some((_, Some(sp))) => sp,
        Some((id, None)) => {
            tracing::warn!("unknown FLOWLINE_SITE {id}: using demo-concourse");
            space::Space::demo_concourse()
        }
        None => space::Space::demo_concourse(),
    };
    tracing::info!("site: {}", space.name);
    let telegram = telegram::Telegram::load(&root.join(".env"));
    let state = state::AppState::configured(space, store, auth, archive, history, telegram);
    tokio::spawn(state::run_sim_loop(state.clone()));

    let dist = root.join("web").join("dist");
    let dist = dist.join("index.html").exists().then_some(dist);
    match &dist {
        Some(d) => tracing::info!("serving dashboard from {}", d.display()),
        None => tracing::info!("web/dist not found: run `cd web && npm run dev` for the dashboard"),
    }

    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8080);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .unwrap_or_else(|e| panic!("cannot listen on port {port}: {e}"));
    tracing::info!("Flowline API on http://localhost:{port} (simulated scenario)");
    axum::serve(listener, routes::router(state, dist))
        .await
        .expect("server error");
    Ok(())
}
