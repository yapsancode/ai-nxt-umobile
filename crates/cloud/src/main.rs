//! Flowline API server. `cargo run -p cloud` → http://localhost:8080 (PORT overrides).
//! Runs the simulated floor live, streams frames over SSE and serves the REST API in
//! `web/src/api/types.ts`. If `web/dist` exists it is served at `/`.

mod ai;
mod archive;
mod ask;
mod auth;
mod checkin;
mod floor_alerts;
mod history;
mod ids;
mod link;
mod routes;
mod settings;
mod staff_brief;
mod state;
mod team;
mod telegram;
mod video;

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

/// `FLOWLINE_HISTORY_DIR` moves the history folder (a test server must not write into `data/history`).
fn history_dir(root: &Path) -> PathBuf {
    std::env::var("FLOWLINE_HISTORY_DIR")
        .ok()
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("data").join("history"))
}

#[tokio::main]
async fn main() {
    // `cloud gen-history ...` writes synthetic history days and exits; it never starts the server
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("gen-history") {
        std::process::exit(history::run_cli(&args[1..], history_dir(&workspace_root())));
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let root = workspace_root();
    // Key sources, in order: saved settings file, TOKENHUB_API_KEY env var, `.env` in the repo root.
    let env_key = std::env::var("TOKENHUB_API_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| read_dotenv(&root.join(".env"), "TOKENHUB_API_KEY"));
    // Telegram is optional: off unless a token and chat id come from here or from Settings.
    let env_setting = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| read_dotenv(&root.join(".env"), name))
    };
    let store = SettingsStore::load(Some(root.join("data").join("settings.json")), env_key)
        .with_telegram_env(env_setting("TELEGRAM_BOT_TOKEN"), env_setting("TELEGRAM_CHAT_ID"));
    tracing::info!("AI key available: {}", store.public().api_key_set);
    tracing::info!(
        "Telegram floor alerts: {}",
        if store.public().telegram_on { "on" } else { "off" }
    );

    let auth = auth::Auth::from_env();
    match auth.room() {
        // The code is meant to be read off the host's screen; the PIN is never printed.
        Some(code) => tracing::info!("room code: {code} (visitors must join; settings need FLOWLINE_ADMIN_PIN)"),
        None => tracing::info!("no room code: the server is open (local use)"),
    }
    // custom floor plans saved from the editor load first, so FLOWLINE_SITE can name one
    // FLOWLINE_SPACES_DIR moves them (a test server must not write into the owner's data/spaces)
    let spaces_dir = std::env::var("FLOWLINE_SPACES_DIR")
        .ok()
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("data").join("spaces"));
    let n_custom = state::load_spaces(&spaces_dir);
    tracing::info!("custom floor plans loaded: {n_custom}");
    // FLOWLINE_SITE picks the starting site (demo-concourse, mall-supermarket or custom-<n>); managers can switch later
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
    let state = state::AppState::with_auth(space, store, auth);
    // Session archive (SQLite). FLOWLINE_DB=<file> must work or startup fails; with nothing set the
    // default file is tried and, if unusable, the server runs without it (the demo may be unattended).
    let location = archive::Location::from_env(
        std::env::var("FLOWLINE_DB").ok().as_deref(),
        root.join("data").join("flowline.sqlite3"),
    );
    match archive::open(location, !state.auth.room_required(), 500).await {
        Ok(Some((db, restored))) => state.set_archive(db, restored),
        Ok(None) => {}
        Err(message) => {
            eprintln!("error: {message}");
            std::process::exit(1);
        }
    }
    state.set_checkin_offset(store::local_offset_s().await);
    state.checkin_attach().await;
    tokio::spawn(checkin::run_checkin_loop(state.clone()));
    state.set_spaces_dir(spaces_dir);
    state.set_history_dir(history_dir(&root));
    tokio::spawn(state::run_sim_loop(state.clone()));
    routes::start_warmup(&state);
    // uploaded clips -> draft floor plans: jobs under data/video-jobs, analysis in scripts/vision
    video::init(root.join("data"), root.join("scripts").join("vision"));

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
    // The peer address lets the sign-in window endpoint insist on a request from this computer.
    axum::serve(
        listener,
        routes::router(state, dist).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    .expect("server error");
}
