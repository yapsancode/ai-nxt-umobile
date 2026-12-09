//! REST + SSE routes: exactly the endpoints listed at the bottom of `web/src/api/types.ts`.
//! One module per area; this file only assembles the router.

mod ask;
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

use crate::auth::{self, ApiErr as ApiError};
use crate::state::Shared;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use std::path::PathBuf;
use tower_http::services::{ServeDir, ServeFile};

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
        .route("/plan", post(plan::post_plan))
        .route("/health", get(team::health).options(team::health_options))
        .route("/join", post(team::join))
        .route("/me", get(team::me))
        .route("/leave", post(team::leave))
        .fallback(|| async { ApiError(StatusCode::NOT_FOUND, "unknown endpoint".into()) })
        // Added last so it wraps every route above (join/me/leave/health are let through inside).
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth::guard));
    let app = Router::new().nest("/api", api).with_state(state);
    match dist {
        // SPA: unknown paths serve index.html so client-side routes survive a refresh.
        Some(d) => app.fallback_service(ServeDir::new(&d).fallback(ServeFile::new(d.join("index.html")))),
        None => app.route(
            "/",
            get(|| async { "Flowline API is running. Start the dashboard with: cd web && npm run dev" }),
        ),
    }
}
