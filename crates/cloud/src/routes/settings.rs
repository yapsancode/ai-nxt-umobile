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

const CHECKIN_KEPT: &str = "Customer check-ins: ticket times and the terms version agreed to; for members who choose to join, a random id, an optional first name and visit times. No phone number, no photo, no face recognition. Members can be forgotten.";

pub(super) async fn data_kept(State(s): State<Shared>) -> Json<DataKept> {
    let archived = s.archive_status().await.enabled;
    Json(DataKept {
        stored: if archived {
            vec![
                "Counts per zone every 5 simulated seconds (arrivals, waiting, passing), in the SQLite database on this server",
                "Heat grid values (0.5 m cells) every 10 simulated seconds, same database",
                "Alerts, dispatches and checks with timestamps (the event list, restored after a restart)",
                "Daily summaries per site, as files, for the staffing plan",
                CHECKIN_KEPT,
            ]
        } else {
            vec![
                "Database off: this session is kept in memory only",
                "Daily summaries per site, as files, for the staffing plan",
                CHECKIN_KEPT,
            ]
        },
        never_stored: vec![
            "Video or camera images",
            "Faces or any biometric data",
            "Individual people's positions or tracks",
            "Names, phone numbers or payment data",
        ],
        retention: vec![
            "Zone counts and heat grids in the database: 30 days, then deleted",
            "Customer check-ins in the database: 30 days, then deleted; members are kept until they are forgotten",
            "Events in the database: kept until the file is deleted; Reset starts a fresh list but does not delete them",
            "Daily summaries: kept for reports",
            "Snap & suggest photos: face-blurred on the device, sent once to the AI set in Settings, discarded after the answer",
        ],
    })
}

/// Is the session archive on, and what does it hold? File name only, never the full path.
pub(super) async fn get_archive(State(s): State<Shared>) -> Json<crate::archive::Status> {
    Json(s.archive_status().await)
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

    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;

    /// A request as the real server sees it: with the peer address and a Host header.
    fn from_peer(mut r: Request<Body>, peer: &str, host: &str) -> Request<Body> {
        r.headers_mut().insert("host", host.parse().unwrap());
        r.extensions_mut()
            .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
        r
    }

    #[tokio::test]
    async fn in_open_mode_only_the_server_computer_may_change_settings() {
        let (app, _) = app();
        let msg = "Change settings on the computer running Flowline, or set a room code and admin PIN.";
        let writes = [
            ("/api/settings", json!({"base_url": "https://evil.example/v1"})),
            ("/api/settings", json!({"telegram_chat_id": "1"})),
            ("/api/settings/test", json!({})),
            ("/api/settings/telegram-test", json!({})),
            ("/api/ai/cli/check", json!({})),
            ("/api/ai/cli/login", json!({})),
        ];
        for (uri, body) in &writes {
            // a phone on the same Wi-Fi
            let (st, v) = call(
                &app,
                from_peer(post_json(uri, body.clone()), "192.168.1.20:41000", "192.168.1.5:8080"),
            )
            .await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{uri} from the LAN");
            assert_eq!(v["error"], msg, "{uri}");
            // behind a tunnel: loopback peer, but proxy headers
            for h in ["x-forwarded-for", "cf-connecting-ip", "forwarded"] {
                let mut r = from_peer(post_json(uri, body.clone()), "127.0.0.1:41000", "localhost:8080");
                r.headers_mut().insert(h, "203.0.113.7".parse().unwrap());
                assert_eq!(call(&app, r).await.0, StatusCode::FORBIDDEN, "{uri} via {h}");
            }
            // a page on another site, in the browser on this computer
            let mut r = from_peer(post_json(uri, body.clone()), "127.0.0.1:41000", "localhost:8080");
            r.headers_mut()
                .insert("origin", "https://evil.example".parse().unwrap());
            assert_eq!(call(&app, r).await.0, StatusCode::FORBIDDEN, "{uri} cross-site");
        }
        // the server computer itself still works
        let ok = from_peer(
            post_json("/api/settings", json!({"provider": "deepseek"})),
            "127.0.0.1:41000",
            "localhost:8080",
        );
        assert_eq!(call(&app, ok).await.0, StatusCode::OK);
        // nothing was repointed by the refused requests
        let (_, s) = call(&app, get("/api/settings")).await;
        assert_eq!(s["base_url"], "https://api.deepseek.com");
        // reads stay open for phones (the key is masked) and so does everything else
        let read = from_peer(
            Request::get("/api/settings").body(Body::empty()).unwrap(),
            "192.168.1.20:41000",
            "192.168.1.5:8080",
        );
        assert_eq!(call(&app, read).await.0, StatusCode::OK);
        let status = from_peer(
            Request::get("/api/ai/cli/status").body(Body::empty()).unwrap(),
            "192.168.1.20:41000",
            "192.168.1.5:8080",
        );
        assert_eq!(call(&app, status).await.0, StatusCode::OK);
        let other = from_peer(
            Request::get("/api/space").body(Body::empty()).unwrap(),
            "192.168.1.20:41000",
            "192.168.1.5:8080",
        );
        assert_eq!(call(&app, other).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn the_admin_pin_locks_after_ten_wrong_guesses() {
        let (app, _) = room_app();
        let boss = join_as(&app, "Tuan", "manager").await;
        for _ in 0..10 {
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
        }
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/settings",
            Some(&boss),
            Some(json!({})),
            &[("x-admin-pin", "0000")],
        )
        .await;
        assert_eq!(st, StatusCode::TOO_MANY_REQUESTS);
    }
}
