//! Settings (AI engine and key) and the data-kept statement.

use super::common::*;
use crate::ai;
use crate::settings::{Settings, SettingsUpdate};
use crate::state::Shared;
use axum::Json;
use axum::extract::State;
use serde::Serialize;

#[derive(Serialize)]
pub struct SettingsTest {
    pub ok: bool,
    pub latency_ms: u64,
    pub model: String,
    pub message: String,
}

#[derive(Serialize)]
pub struct TelegramTest {
    pub ok: bool,
    pub message: String,
}

#[derive(Serialize)]
pub(super) struct DataKept {
    stored: Vec<&'static str>,
    never_stored: Vec<&'static str>,
    retention: Vec<&'static str>,
}

pub(super) async fn get_settings(State(s): State<Shared>) -> Json<Settings> {
    Json(s.settings().public())
}

pub(super) async fn post_settings(State(s): State<Shared>, Json(u): Json<SettingsUpdate>) -> ApiResult<Settings> {
    // A new or removed CodeBuddy key makes the last sign-in check stale.
    let key_changed = u.clear_cli_key == Some(true) || u.cli_api_key.as_deref().is_some_and(|k| !k.trim().is_empty());
    let saved = s.settings().update(u).map(Json).map_err(bad)?;
    if key_changed {
        *s.cli_check.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    Ok(saved)
}

pub(super) async fn test_settings(State(s): State<Shared>) -> Json<SettingsTest> {
    let cfg = s.settings().ai_config();
    Json(ai::test_connection(&s.http, &cfg).await)
}

/// Sends one short message so the host can see Telegram working. Needs the saved connection.
pub(super) async fn test_telegram(State(s): State<Shared>) -> Json<TelegramTest> {
    let result = crate::telegram::send_test(&s).await;
    Json(TelegramTest {
        ok: result.is_ok(),
        message: match result {
            Ok(()) => "Test message sent. Check the Telegram chat.".into(),
            Err(e) => format!("Not sent: {e}"),
        },
    })
}

pub(super) async fn data_kept() -> Json<DataKept> {
    Json(DataKept {
        stored: vec![
            "Counts per zone every 5 s (arrivals, waiting, passing)",
            "Heat grid values (0.5 m cells, every 10 s)",
            "Anonymous positions (x, y in metres) and track ids",
            "Alerts, dispatches and checks with timestamps",
        ],
        never_stored: vec![
            "Video or camera images",
            "Faces or any biometric data",
            "Names, phone numbers or payment data",
        ],
        retention: vec![
            "Raw counts and grids: 30 days",
            "Minute and hour summaries: kept for reports",
            "Snap & suggest photos: face-blurred on the device, sent once to HY4, discarded after the answer",
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use crate::routes::router;

    #[tokio::test]
    async fn settings_never_return_the_key() {
        let (app, _) = app();
        let (_, v) = call(
            &app,
            post_json("/api/settings", json!({"api_key": "sk-supersecret-0123456789"})),
        )
        .await;
        assert_eq!(v["api_key_set"], true);
        assert!(!v.to_string().contains("supersecret"));
        let (_, v) = call(&app, Request::get("/api/settings").body(Body::empty()).unwrap()).await;
        assert_eq!(v["api_key_hint"], "sk-…6789");
        assert!(v.get("api_key").is_none());
    }

    #[tokio::test]
    async fn providers_are_listed_and_a_provider_change_applies_its_preset() {
        let (app, _) = app();
        let (st, v) = call(&app, get("/api/ai/providers")).await;
        assert_eq!(st, StatusCode::OK);
        let names: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "Gemini 4 Hydrogen",
                "Tencent HY4 Flash",
                "OpenRouter",
                "DeepSeek V4.1 Flash",
                "OpenAI"
            ]
        );
        let (_, s) = call(&app, post_json("/api/settings", json!({"provider": "deepseek"}))).await;
        assert_eq!(
            (s["base_url"].clone(), s["fast_model"].clone()),
            (json!("https://api.deepseek.com"), json!("deepseek-flash"))
        );
        assert!(s.get("codebuddy_cmd").is_none());
        assert_eq!(s["engine"], "off", "no key anywhere: the AI starts off");
    }

    #[tokio::test]
    async fn settings_need_the_admin_pin() {
        let (app, _) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        let (st, _, _) = call_as(&app, "GET", "/api/settings", Some(&boss), None, &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/settings",
            Some(&boss),
            Some(json!({})),
            &[("x-admin-pin", "1111")],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/settings",
            Some(&boss),
            Some(json!({})),
            &[("x-admin-pin", "0000")],
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // a room without FLOWLINE_ADMIN_PIN: read-only
        let auth = crate::auth::Auth::new(Some("4821".into()), None);
        let state = AppState::with_auth(space::Space::demo_concourse(), SettingsStore::load(None, None), auth);
        let app = router(state, None);
        let boss = join_as(&app, "Tuan", "manager").await;
        let (st, _, _) = call_as(&app, "GET", "/api/settings", Some(&boss), None, &[]).await;
        assert_eq!(st, StatusCode::OK);
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/settings",
            Some(&boss),
            Some(json!({})),
            &[("x-admin-pin", "0000")],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }
}
