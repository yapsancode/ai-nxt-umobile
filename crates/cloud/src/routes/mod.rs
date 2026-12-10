//! REST + SSE routes: exactly the endpoints listed at the bottom of `web/src/api/types.ts`.
//! One module per area; this file only assembles the router.

#[cfg(test)]
mod archive_tests;
mod ask;
mod checkin;
mod cli;
mod common;
mod eval;
mod history;
mod live;
mod plan;
mod roster;
mod settings;
mod sites;
mod staffing;
mod team;
#[cfg(test)]
mod telegram_tests;
#[cfg(test)]
mod testkit;
mod video;

pub use settings::SettingsTest;

/// Turn on the background cache warm-up and start it for the active site (called once at startup).
pub fn start_warmup(state: &Shared) {
    state.warm_caches.store(true, std::sync::atomic::Ordering::Relaxed);
    eval::warm(state);
}

use crate::auth::{self, ApiErr as ApiError};
use crate::state::Shared;
use axum::extract::DefaultBodyLimit;
use axum::http::{StatusCode, header};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use std::path::PathBuf;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};

/// The dashboard files, gzip-compressed. Vite's hashed `/assets/*` never change under the same
/// name, so browsers keep them for a year; everything else (index.html) is revalidated each time.
fn static_files(dist: PathBuf) -> Router {
    async fn cache_headers(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
        let hashed = req.uri().path().starts_with("/assets/");
        let mut res = next.run(req).await;
        let is_html = res
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/html"));
        let value = if hashed && res.status().is_success() && !is_html {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        res.headers_mut()
            .insert(header::CACHE_CONTROL, header::HeaderValue::from_static(value));
        res
    }
    let files = ServeDir::new(&dist).fallback(ServeFile::new(dist.join("index.html")));
    Router::new()
        .fallback_service(files)
        .layer(axum::middleware::from_fn(cache_headers))
        .layer(CompressionLayer::new())
}

pub fn router(state: Shared, dist: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/space", get(sites::get_space))
        .route("/sites", get(sites::get_sites))
        .route("/site", post(sites::post_site))
        .route("/sites/{id}/space", get(sites::get_site_space))
        .route("/spaces/check", post(sites::check_space))
        .route("/spaces", post(sites::save_space))
        .route("/spaces/{id}", delete(sites::delete_space))
        .route("/stream", get(live::stream))
        .route("/scenario", get(live::get_scenario).post(live::post_scenario))
        .route("/line-preview", get(live::line_preview))
        .route("/whatif", get(plan::get_whatif))
        .route("/recommend", post(plan::recommend))
        .route("/dispatch", post(team::dispatch))
        .route("/tasks", get(team::get_tasks).post(team::dispatch))
        .route("/tasks/{id}/on_way", post(team::on_way))
        .route("/team", get(roster::get_team))
        .route("/team/places", get(roster::get_places))
        .route("/team/location", post(roster::post_location))
        .route("/team/suggest", get(roster::suggest))
        .route("/team/roster", post(roster::set_roster))
        .route("/team/remove", post(roster::remove))
        .route("/checkin/info", get(checkin::info))
        .route("/checkin/records", get(checkin::records))
        .route("/checkin/insights", get(checkin::insights))
        .route("/checkin/scan", post(checkin::scan))
        .route("/checkin", post(checkin::post_checkin))
        .route("/checkin/{token}", get(checkin::get_ticket))
        .route("/checkin/{token}/enter", post(checkin::enter))
        .route("/checkin/{token}/leave", post(checkin::leave))
        .route("/checkin/member/{member_id}/forget", post(checkin::forget))
        .route("/barrier", get(checkin::get_barrier).post(checkin::post_barrier))
        .route("/join-qr", get(roster::join_qr))
        .route("/ask", post(ask::post_ask))
        .route("/history/profile", get(history::get_profile))
        .route("/staffing", get(staffing::get_staffing))
        .route(
            "/video",
            post(video::upload).layer(DefaultBodyLimit::max(
                crate::video::MAX_UPLOAD_BYTES as usize + 1024 * 1024,
            )),
        )
        .route("/video/site/{site}", get(video::for_site))
        .route("/video/{job}", get(video::get_job))
        .route("/video/{job}/attach", post(video::attach))
        .route("/tasks/{id}/ack", post(team::ack))
        .route("/tasks/{id}/done", post(team::done))
        .route("/tasks/{id}/decline", post(team::decline))
        .route("/history", get(history::get_history))
        .route("/evaluation", get(eval::get_evaluation))
        .route("/settings", get(settings::get_settings).post(settings::post_settings))
        .route("/ai/providers", get(async || Json(crate::settings::PRESETS)))
        .route("/ai/cli/status", get(cli::status))
        .route("/ai/cli/check", post(cli::check))
        .route("/ai/cli/login", post(cli::login))
        .route("/settings/test", post(settings::test_settings))
        .route("/settings/telegram-test", post(settings::test_telegram))
        .route("/data-kept", get(settings::data_kept))
        .route("/archive", get(settings::get_archive))
        .route("/plan", post(plan::post_plan))
        .route("/health", get(team::health).options(team::health_options))
        .route("/join", post(team::join))
        .route("/me", get(team::me))
        .route("/leave", post(team::leave))
        .fallback(|| async { ApiError(StatusCode::NOT_FOUND, "unknown endpoint".into()) })
        // Added last so it wraps every route above (join/me/leave/health are let through inside).
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth::guard))
        // gzip for JSON; the default predicate leaves text/event-stream (the SSE stream) alone.
        .layer(CompressionLayer::new());
    let app = Router::new().nest("/api", api).with_state(state);
    match dist {
        // SPA: unknown paths serve index.html so client-side routes survive a refresh.
        Some(d) => app.fallback_service(static_files(d)),
        None => app.route(
            "/",
            get(|| async { "Flowline API is running. Start the dashboard with: cd web && npm run dev" }),
        ),
    }
}

#[cfg(test)]
mod static_tests {
    use super::testkit::*;
    use axum::http::header;

    fn dist() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("flowline-dist-{}", std::process::id()));
        std::fs::create_dir_all(d.join("assets")).unwrap();
        std::fs::write(d.join("index.html"), "<!doctype html><title>Flowline</title>").unwrap();
        std::fs::write(
            d.join("assets").join("index-abc123.js"),
            "console.log('flowline');".repeat(200),
        )
        .unwrap();
        d
    }

    async fn fetch(app: &Router, uri: &str, gzip: bool) -> axum::response::Response {
        let mut b = Request::get(uri);
        if gzip {
            b = b.header(header::ACCEPT_ENCODING, "gzip");
        }
        app.clone().oneshot(b.body(Body::empty()).unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn static_files_are_gzipped_and_cached_but_the_stream_is_not() {
        let d = dist();
        let state = AppState::new(space::Space::demo_concourse(), SettingsStore::load(None, None));
        let app = super::router(state, Some(d.clone()));
        let h = |r: &axum::response::Response, k: header::HeaderName| {
            r.headers().get(k).and_then(|v| v.to_str().ok()).map(str::to_string)
        };
        let js = fetch(&app, "/assets/index-abc123.js", true).await;
        assert_eq!(js.status(), StatusCode::OK);
        assert_eq!(h(&js, header::CONTENT_ENCODING).as_deref(), Some("gzip"));
        assert_eq!(
            h(&js, header::CACHE_CONTROL).as_deref(),
            Some("public, max-age=31536000, immutable")
        );
        let plain = fetch(&app, "/assets/index-abc123.js", false).await;
        assert_eq!(h(&plain, header::CONTENT_ENCODING), None, "no gzip unless asked");
        let html = fetch(&app, "/", true).await;
        assert_eq!(h(&html, header::CACHE_CONTROL).as_deref(), Some("no-cache"));
        let spa = fetch(&app, "/some/client/route", true).await;
        assert_eq!(h(&spa, header::CACHE_CONTROL).as_deref(), Some("no-cache"));
        let missing = fetch(&app, "/assets/missing.js", true).await;
        assert_eq!(h(&missing, header::CACHE_CONTROL).as_deref(), Some("no-cache"));
        let sse = fetch(&app, "/api/stream", true).await;
        assert_eq!(sse.status(), StatusCode::OK);
        assert_eq!(h(&sse, header::CONTENT_ENCODING), None, "SSE must not be compressed");
        let api = fetch(&app, "/api/sites", true).await;
        assert_eq!(h(&api, header::CONTENT_ENCODING).as_deref(), Some("gzip"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
