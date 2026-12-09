//! The WorkBuddy / CodeBuddy CLI card in Settings: is it installed, is it signed in, and a
//! button that opens the sign-in window on this computer. Nothing here runs automatically:
//! the sign-in probe is a real model call, so only `POST /check` runs it.

use super::common::*;
use crate::ai::cli::{self, Check, LoginError, SignedIn};
use crate::state::Shared;
use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use serde::Serialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;

#[derive(Serialize)]
pub(super) struct CliStatus {
    installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    signed_in: SignedIn,
    #[serde(skip_serializing_if = "Option::is_none")]
    how: Option<cli::How>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    /// When the sign-in probe last ran; `null` until someone pressed Check.
    checked_at: Option<String>,
}

fn status_of(version: Option<String>, saved_key: bool, cached: Option<Check>) -> CliStatus {
    let installed = version.is_some();
    let how = Some(if saved_key { cli::How::ApiKey } else { cli::How::Login });
    match cached {
        Some(c) if installed => CliStatus {
            installed,
            version,
            signed_in: c.signed_in,
            how: c.how.or(how),
            detail: c.detail,
            checked_at: Some(c.checked_at),
        },
        _ => CliStatus {
            installed,
            version,
            signed_in: SignedIn::Unknown,
            how: installed.then_some(how).flatten(),
            detail: Some(if installed {
                "Not checked yet. Press Check.".into()
            } else {
                "The WorkBuddy CLI is not installed: npm install -g @tencent-ai/codebuddy-code".into()
            }),
            checked_at: None,
        },
    }
}

async fn current(s: &Shared) -> CliStatus {
    let cfg = s.settings().ai_config();
    let version = cli::version(&cfg).await;
    let cached = s.cli_check.lock().unwrap_or_else(|e| e.into_inner()).clone();
    status_of(version, cfg.cli_api_key.is_some(), cached)
}

/// Installed and version (fast) plus the last check result. Never calls the model.
pub(super) async fn status(State(s): State<Shared>) -> Json<CliStatus> {
    Json(current(&s).await)
}

/// Clears `cli_checking` on every exit path, including a dropped (cancelled) request.
struct CheckingGuard(Shared);

impl Drop for CheckingGuard {
    fn drop(&mut self) {
        self.0.cli_checking.store(false, Ordering::SeqCst);
    }
}

/// Both CLI POSTs: refuse a request sent by a page on another site, and anything that is not JSON
/// (a cross-site form or `no-cors` fetch cannot send `application/json`).
fn post_gate(headers: &HeaderMap) -> Result<(), crate::auth::ApiErr> {
    if !crate::auth::origin_is_local(headers) {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "This request came from another web page and was refused.",
        ));
    }
    if !crate::auth::is_json(headers) {
        return Err(refuse(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Send the request as application/json.",
        ));
    }
    Ok(())
}

/// Run the tiny sign-in probe now (10 to 20 s) and remember the answer.
pub(super) async fn check(State(s): State<Shared>, headers: HeaderMap) -> ApiResult<CliStatus> {
    post_gate(&headers)?;
    if s.cli_checking.swap(true, Ordering::SeqCst) {
        return Err(refuse(
            StatusCode::CONFLICT,
            "A check is already running. Wait a moment.",
        ));
    }
    let _busy = CheckingGuard(s.clone());
    let cfg = s.settings().ai_config();
    let result = if cli::version(&cfg).await.is_some() {
        Some(cli::probe(&cfg, crate::auth::iso_now()).await)
    } else {
        None
    };
    if let Some(r) = result {
        *s.cli_check.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    }
    Ok(Json(current(&s).await))
}

const NOT_LOCAL: &str = "Sign in on the computer running Flowline, or paste a CodeBuddy API key";

/// The sign-in window opens at most this often, server-wide.
const LOGIN_GAP: std::time::Duration = std::time::Duration::from_secs(10);

/// Open a visible terminal on the server computer running the interactive CLI. Admin only (the
/// router's guard) and only from this computer: the window opens on the machine running Flowline,
/// so a remote visitor must never be able to pop one up there.
pub(super) async fn login(State(s): State<Shared>, req: axum::extract::Request) -> ApiResult<Value> {
    post_gate(req.headers())?;
    // `ConnectInfo` is only present when the server was started with connect info (main.rs).
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
    if !crate::auth::from_this_computer(peer, req.headers()) {
        return Err(refuse(StatusCode::FORBIDDEN, NOT_LOCAL));
    }
    if !s.auth.rate_ok("server", "cli-login", 1, LOGIN_GAP) {
        return Err(refuse(
            StatusCode::TOO_MANY_REQUESTS,
            "A sign-in window was just opened. Wait 10 seconds before trying again.",
        ));
    }
    let launch = *s.cli_login_launcher.lock().unwrap_or_else(|e| e.into_inner());
    match launch() {
        Ok(()) => Ok(Json(
            json!({ "ok": true, "message": "A sign-in window opened on this computer." }),
        )),
        Err(LoginError::Manual(cmd)) => Err(refuse(
            StatusCode::CONFLICT,
            &format!(
                "No terminal window could be opened here. Open a terminal on the computer running Flowline, type `{cmd}`, then type /login."
            ),
        )),
        Err(LoginError::Failed(e)) => Err(internal(e)),
    }
}

fn refuse(code: StatusCode, msg: &str) -> crate::auth::ApiErr {
    crate::auth::ApiErr(code, msg.into())
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicUsize;

    static LAUNCHES: AtomicUsize = AtomicUsize::new(0);
    fn fake_launcher() -> Result<(), LoginError> {
        LAUNCHES.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn no_terminal() -> Result<(), LoginError> {
        Err(LoginError::Manual("codebuddy".into()))
    }

    fn local(mut r: Request<Body>) -> Request<Body> {
        r.headers_mut().insert("host", "localhost:8080".parse().unwrap());
        r.extensions_mut()
            .insert(ConnectInfo("127.0.0.1:50000".parse::<SocketAddr>().unwrap()));
        r
    }

    fn fake_cli(tag: &str, body: &str, code: i32) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("flowline-routecli-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(windows)]
        let (path, text) = (
            dir.join("fake.cmd"),
            format!("@echo off\r\nif \"%1\"==\"--version\" (echo 2.190.0& exit /b 0)\r\n{body}\r\nexit /b {code}\r\n"),
        );
        #[cfg(not(windows))]
        let (path, text) = (
            dir.join("fake.sh"),
            format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 2.190.0; exit 0; fi\n{body}\nexit {code}\n"),
        );
        std::fs::write(&path, text).unwrap();
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        (dir, path)
    }

    fn app_with_cli(cmd: &str) -> (Router, Shared) {
        let state = AppState::new(
            space::Space::demo_concourse(),
            SettingsStore::load(None, None).with_cli_cmd(cmd),
        );
        (super::super::router(state.clone(), None), state)
    }

    #[tokio::test]
    async fn status_reports_not_installed_without_calling_the_model() {
        let (app, _) = app_with_cli("definitely-not-installed-cli");
        let (st, v) = call(&app, get("/api/ai/cli/status")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            (v["installed"].clone(), v["signed_in"].clone()),
            (json!(false), json!("unknown"))
        );
        assert!(v.get("version").is_none() && v["checked_at"].is_null());
        assert!(
            v["detail"]
                .as_str()
                .unwrap()
                .contains("npm install -g @tencent-ai/codebuddy-code")
        );
        // checking something that is not installed stores nothing
        let (st, v) = call(&app, local(post_json("/api/ai/cli/check", json!({})))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["installed"], false);
        assert!(v["checked_at"].is_null());
    }

    #[cfg(windows)]
    const OK_BODY: &str = r#"echo {"type":"result","result":"OK","is_error":false}"#;
    #[cfg(not(windows))]
    const OK_BODY: &str = r#"echo '{"type":"result","result":"OK","is_error":false}'"#;
    #[cfg(windows)]
    const AUTH_BODY: &str = r#"echo {"type":"result","result":"Please login first","is_error":true}"#;
    #[cfg(not(windows))]
    const AUTH_BODY: &str = r#"echo '{"type":"result","result":"Please login first","is_error":true}'"#;

    #[tokio::test]
    async fn check_is_the_only_thing_that_probes_and_status_returns_the_cached_answer() {
        let (dir, cmd) = fake_cli("ok", OK_BODY, 0);
        let (app, state) = app_with_cli(&cmd.to_string_lossy());
        let (_, v) = call(&app, get("/api/ai/cli/status")).await;
        assert_eq!(
            (v["installed"].clone(), v["version"].clone(), v["signed_in"].clone()),
            (json!(true), json!("2.190.0"), json!("unknown"))
        );
        assert!(v["checked_at"].is_null(), "status never probes");
        let (st, v) = call(&app, post_json("/api/ai/cli/check", json!({}))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            (v["signed_in"].clone(), v["how"].clone()),
            (json!("yes"), json!("login"))
        );
        assert!(v["checked_at"].as_str().unwrap().ends_with('Z'));
        let (_, v2) = call(&app, get("/api/ai/cli/status")).await;
        assert_eq!(v2["signed_in"], "yes");
        assert_eq!(v2["checked_at"], v["checked_at"]);
        // saving a CodeBuddy key makes the cached answer stale
        let (_, s) = call(
            &app,
            post_json("/api/settings", json!({"cli_api_key": "cb-secret-key-9876543210"})),
        )
        .await;
        assert_eq!(
            (s["cli_key_set"].clone(), s["cli_key_hint"].clone()),
            (json!(true), json!("cb-…3210"))
        );
        assert!(!s.to_string().contains("secret-key"));
        assert!(state.cli_check.lock().unwrap().is_none());
        let (_, v) = call(&app, get("/api/ai/cli/status")).await;
        assert_eq!(
            (v["signed_in"].clone(), v["how"].clone()),
            (json!("unknown"), json!("api_key"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_login_message_from_the_cli_means_not_signed_in() {
        let (dir, cmd) = fake_cli("auth", AUTH_BODY, 1);
        let (app, _) = app_with_cli(&cmd.to_string_lossy());
        let (_, v) = call(&app, post_json("/api/ai/cli/check", json!({}))).await;
        assert_eq!(v["signed_in"], "no");
        assert!(v["detail"].as_str().unwrap().contains("Sign in on this computer"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_sign_in_window_opens_only_for_this_computer() {
        let (app, state) = app();
        *state.cli_login_launcher.lock().unwrap() = fake_launcher;
        let before = LAUNCHES.load(Ordering::SeqCst);
        let path = "/api/ai/cli/login";
        // no peer address (a test client), a remote peer, a public Host and a proxied request: all refused
        let (st, v) = call(&app, post_json(path, json!({}))).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert!(
            v.to_string()
                .contains("Sign in on the computer running Flowline, or paste a CodeBuddy API key")
        );
        let mut remote = local(post_json(path, json!({})));
        remote
            .extensions_mut()
            .insert(ConnectInfo("192.168.1.9:50000".parse::<SocketAddr>().unwrap()));
        assert_eq!(call(&app, remote).await.0, StatusCode::FORBIDDEN);
        let mut public = local(post_json(path, json!({})));
        public
            .headers_mut()
            .insert("host", "flowline.example.org".parse().unwrap());
        assert_eq!(call(&app, public).await.0, StatusCode::FORBIDDEN);
        let mut proxied = local(post_json(path, json!({})));
        proxied
            .headers_mut()
            .insert("x-forwarded-for", "203.0.113.5".parse().unwrap());
        let mut cf = local(post_json(path, json!({})));
        cf.headers_mut()
            .insert("cf-connecting-ip", "203.0.113.5".parse().unwrap());
        assert_eq!(call(&app, cf).await.0, StatusCode::FORBIDDEN);
        assert_eq!(call(&app, proxied).await.0, StatusCode::FORBIDDEN);
        assert_eq!(LAUNCHES.load(Ordering::SeqCst), before, "nothing was launched");
        // from localhost: opens
        let (st, v) = call(&app, local(post_json(path, json!({})))).await;
        assert_eq!((st, v["ok"].clone()), (StatusCode::OK, json!(true)));
        assert_eq!(LAUNCHES.load(Ordering::SeqCst), before + 1);
        // a second launch inside 10 s is refused (see the rate-limit test); reset to go on
        state.auth.clear_limits();
        // IPv6 loopback with a bracketed Host
        let mut v6 = local(post_json(path, json!({})));
        v6.headers_mut().insert("host", "[::1]:8080".parse().unwrap());
        v6.extensions_mut()
            .insert(ConnectInfo("[::1]:50000".parse::<SocketAddr>().unwrap()));
        assert_eq!(call(&app, v6).await.0, StatusCode::OK);
        // no terminal program: 409 with the manual steps
        state.auth.clear_limits();
        *state.cli_login_launcher.lock().unwrap() = no_terminal;
        let (st, v) = call(&app, local(post_json(path, json!({})))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert!(v.to_string().contains("type `codebuddy`"), "{v}");
    }

    static LAUNCHES_B: AtomicUsize = AtomicUsize::new(0);
    fn counting_launcher() -> Result<(), LoginError> {
        LAUNCHES_B.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    #[tokio::test]
    async fn login_and_check_refuse_other_sites_and_non_json_and_login_is_rate_limited() {
        let (app, state) = app();
        *state.cli_login_launcher.lock().unwrap() = counting_launcher;
        let path = "/api/ai/cli/login";
        // a page on another site: Origin is not loopback
        for origin in ["https://evil.example", "null", "http://localhost.evil.example"] {
            for uri in [path, "/api/ai/cli/check"] {
                let mut r = local(post_json(uri, json!({})));
                r.headers_mut().insert("origin", origin.parse().unwrap());
                assert_eq!(call(&app, r).await.0, StatusCode::FORBIDDEN, "{uri} from {origin}");
            }
        }
        // a form post (not JSON)
        for uri in [path, "/api/ai/cli/check"] {
            let form = Request::post(uri)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                call(&app, local(form)).await.0,
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "{uri}"
            );
        }
        assert_eq!(LAUNCHES_B.load(Ordering::SeqCst), 0);
        // our own page on localhost (the Vite dev server) is fine; only one launch per 10 s
        let mut ok = local(post_json(path, json!({})));
        ok.headers_mut()
            .insert("origin", "http://localhost:5173".parse().unwrap());
        assert_eq!(call(&app, ok).await.0, StatusCode::OK);
        let (st, v) = call(&app, local(post_json(path, json!({})))).await;
        assert_eq!(st, StatusCode::TOO_MANY_REQUESTS);
        assert!(v["error"].as_str().unwrap().contains("Wait"));
        assert_eq!(LAUNCHES_B.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_checking_flag_is_released_when_the_guard_drops() {
        let (_, state) = app();
        state.cli_checking.store(true, Ordering::SeqCst);
        drop(CheckingGuard(state.clone()));
        assert!(!state.cli_checking.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_cancelled_check_does_not_leave_the_flag_set() {
        // a CLI that takes a long time; the request future is dropped half way
        #[cfg(windows)]
        let body = "ping -n 6 127.0.0.1 >nul";
        #[cfg(not(windows))]
        let body = "sleep 5";
        let (dir, cmd) = fake_cli("slow", body, 0);
        let (_, state) = app_with_cli(&cmd.to_string_lossy());
        let mut h = HeaderMap::new();
        h.insert("content-type", "application/json".parse().unwrap());
        let fut = check(State(state.clone()), h);
        let _ = tokio::time::timeout(std::time::Duration::from_millis(1500), fut).await;
        assert!(
            !state.cli_checking.load(Ordering::SeqCst),
            "released after the future was dropped"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_cli_endpoints_need_the_admin_pin() {
        let (app, state) = room_app();
        *state.cli_login_launcher.lock().unwrap() = fake_launcher;
        let boss = join_as(&app, "Tuan", "manager").await;
        for (method, uri) in [
            ("GET", "/api/ai/cli/status"),
            ("POST", "/api/ai/cli/login"),
            ("POST", "/api/ai/cli/check"),
        ] {
            let (st, _, _) = call_as(
                &app,
                method,
                uri,
                Some(&boss),
                (method == "POST").then_some(json!({})),
                &[],
            )
            .await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{uri} without the PIN");
        }
        let (st, _, _) = call_as(
            &app,
            "GET",
            "/api/ai/cli/status",
            Some(&boss),
            None,
            &[("x-admin-pin", "0000")],
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }
}
