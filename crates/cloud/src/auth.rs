//! Room code, sessions, roles, presence and rate limits for the shared demo.
//!
//! With no room configured the server is OPEN (local dev): every request acts as one local
//! manager. With a room (`FLOWLINE_ROOM`, or a random code when `FLOWLINE_PUBLIC=1`) every
//! `/api` call except health/join/me/leave needs a session cookie from `POST /api/join`.
//! Sessions live in memory only and die with the server.

use crate::state::Shared;
use axum::Json;
use axum::extract::{OriginalUri, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const COOKIE: &str = "flowline_session";
/// Session lifetime in the browser (the server forgets everything on restart anyway).
const COOKIE_MAX_AGE_S: u64 = 12 * 3600;
const MAX_SESSIONS: usize = 200;
/// Failed joins allowed per minute, server-wide: a 4-digit code must not be guessable.
const JOIN_FAILS_PER_MIN: usize = 10;
/// A device with no open stream and no request for this long counts as offline.
pub const OFFLINE_AFTER: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Manager,
    Staff,
}

/// Who is calling; inserted into request extensions by [`guard`].
#[derive(Clone, Debug)]
pub struct Ctx {
    /// Key of this caller's private state (Simulate snapshot, rate limits): the token, or `local`.
    pub key: String,
    /// `None` in open mode.
    pub name: Option<String>,
}

struct Session {
    name: String,
    role: Role,
    since: String,
    last_seen: Instant,
    streams: usize,
}

/// A device with an open live stream (contract `Device`).
#[derive(Clone, Debug, Serialize)]
pub struct Device {
    pub name: String,
    pub role: Role,
    pub since: String,
}

pub struct Auth {
    room: Option<String>,
    admin_pin: Option<String>,
    pub started_at: String,
    sessions: Mutex<HashMap<String, Session>>,
    limits: Mutex<HashMap<(String, &'static str), VecDeque<Instant>>>,
    plans_running: Mutex<HashSet<String>>,
    join_fails: Mutex<VecDeque<Instant>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Seconds since the epoch as an ISO-8601 UTC string (no extra dependency).
pub fn iso_now() -> String {
    iso_ago(0)
}

/// The time `ago_s` seconds before now, as an ISO-8601 UTC string.
pub fn iso_ago(ago_s: u64) -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64
        - ago_s as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("operating system random source");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn random_code() -> String {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).expect("operating system random source");
    format!("{:04}", u32::from_le_bytes(b) % 10_000)
}

impl Auth {
    pub fn new(room: Option<String>, admin_pin: Option<String>) -> Auth {
        Auth {
            room: room.filter(|r| !r.is_empty()),
            admin_pin: admin_pin.filter(|p| !p.is_empty()),
            started_at: iso_now(),
            sessions: Mutex::new(HashMap::new()),
            limits: Mutex::new(HashMap::new()),
            plans_running: Mutex::new(HashSet::new()),
            join_fails: Mutex::new(VecDeque::new()),
        }
    }

    /// Open mode: no join needed.
    #[cfg(test)]
    pub fn open() -> Auth {
        Auth::new(None, None)
    }

    /// `FLOWLINE_ROOM`, else a random 4-digit code when `FLOWLINE_PUBLIC=1`, else open.
    pub fn from_env() -> Auth {
        let env = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let public = env("FLOWLINE_PUBLIC").is_some_and(|v| v == "1");
        let room = env("FLOWLINE_ROOM").or_else(|| public.then(random_code));
        Auth::new(room, env("FLOWLINE_ADMIN_PIN"))
    }

    pub fn room(&self) -> Option<&str> {
        self.room.as_deref()
    }

    pub fn room_required(&self) -> bool {
        self.room.is_some()
    }

    fn pin_ok(&self, header_pin: Option<&str>) -> bool {
        matches!((&self.admin_pin, header_pin), (Some(p), Some(h)) if p == h)
    }

    /// Check the code and open a session; returns the token.
    pub fn join(&self, code: &str, name: &str, role: Role) -> Result<(String, String), ApiErr> {
        let Some(room) = &self.room else {
            return Err(ApiErr::new(StatusCode::BAD_REQUEST, "this server has no room code"));
        };
        let now = Instant::now();
        {
            let mut f = lock(&self.join_fails);
            f.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            if f.len() >= JOIN_FAILS_PER_MIN {
                return Err(ApiErr::busy());
            }
            if code.trim() != room {
                f.push_back(now);
                return Err(ApiErr::new(StatusCode::FORBIDDEN, "wrong room code"));
            }
        }
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .chars()
            .take(24)
            .collect();
        if name.is_empty() {
            return Err(ApiErr::new(StatusCode::BAD_REQUEST, "enter your name"));
        }
        let token = random_hex(16);
        let mut sessions = lock(&self.sessions);
        if sessions.len() >= MAX_SESSIONS {
            // drop the longest-idle session that has no open stream
            if let Some(old) = sessions
                .iter()
                .filter(|(_, s)| s.streams == 0)
                .min_by_key(|(_, s)| s.last_seen)
                .map(|(k, _)| k.clone())
            {
                sessions.remove(&old);
            }
        }
        sessions.insert(
            token.clone(),
            Session {
                name: name.clone(),
                role,
                since: iso_now(),
                last_seen: now,
                streams: 0,
            },
        );
        Ok((token, name))
    }

    pub fn leave(&self, token: &str) {
        lock(&self.sessions).remove(token);
    }

    /// Look the token up and refresh its idle clock.
    fn touch(&self, token: &str) -> Option<(String, Role)> {
        let mut s = lock(&self.sessions);
        let sess = s.get_mut(token)?;
        sess.last_seen = Instant::now();
        Some((sess.name.clone(), sess.role))
    }

    /// Name and role for a token (does not refresh the idle clock).
    pub fn whoami(&self, token: &str) -> Option<(String, Role)> {
        lock(&self.sessions).get(token).map(|s| (s.name.clone(), s.role))
    }

    pub fn stream_opened(&self, token: &str) {
        if let Some(s) = lock(&self.sessions).get_mut(token) {
            s.streams += 1;
        }
    }

    pub fn stream_closed(&self, token: &str) {
        if let Some(s) = lock(&self.sessions).get_mut(token) {
            s.streams = s.streams.saturating_sub(1);
        }
    }

    /// Is this session present: an open stream, or a request within [`OFFLINE_AFTER`]? A token the
    /// server no longer knows (left, or evicted) is not.
    pub fn is_online(&self, token: &str) -> bool {
        lock(&self.sessions)
            .get(token)
            .is_some_and(|s| s.streams > 0 || s.last_seen.elapsed() < OFFLINE_AFTER)
    }

    /// Seconds since this session was last heard from (an open stream counts as now).
    pub fn idle_s(&self, token: &str) -> Option<u64> {
        lock(&self.sessions).get(token).map(|s| {
            if s.streams > 0 {
                0
            } else {
                s.last_seen.elapsed().as_secs()
            }
        })
    }

    /// Test hook: pretend the session was last heard from `secs` ago.
    #[cfg(test)]
    pub fn backdate(&self, token: &str, secs: u64) {
        if let Some(s) = lock(&self.sessions).get_mut(token) {
            s.last_seen = Instant::now()
                .checked_sub(Duration::from_secs(secs))
                .expect("monotonic clock has run long enough");
        }
    }

    /// Sessions with at least one open stream, oldest first.
    pub fn devices(&self) -> Vec<Device> {
        let mut v: Vec<Device> = lock(&self.sessions)
            .values()
            .filter(|s| s.streams > 0)
            .map(|s| Device {
                name: s.name.clone(),
                role: s.role,
                since: s.since.clone(),
            })
            .collect();
        v.sort_by(|a, b| a.since.cmp(&b.since).then(a.name.cmp(&b.name)));
        v
    }

    /// Sliding-window limit: true if this call is allowed (and counted).
    pub fn rate_ok(&self, key: &str, what: &'static str, max: usize, window: Duration) -> bool {
        let now = Instant::now();
        let mut l = lock(&self.limits);
        let q = l.entry((key.to_string(), what)).or_default();
        while q.front().is_some_and(|t| now.duration_since(*t) >= window) {
            q.pop_front();
        }
        if q.len() >= max {
            return false;
        }
        q.push_back(now);
        true
    }

    /// One plan in flight per caller.
    fn plan_try_begin(&self, key: &str) -> bool {
        lock(&self.plans_running).insert(key.to_string())
    }
    fn plan_end(&self, key: &str) {
        lock(&self.plans_running).remove(key);
    }
}

/// Holds the "one plan at a time" slot until dropped.
pub struct PlanSlot {
    state: Shared,
    key: String,
}

impl Drop for PlanSlot {
    fn drop(&mut self) {
        self.state.auth.plan_end(&self.key);
    }
}

/// Reserve this caller's plan slot and rate budget (20/min), or say it is busy.
pub fn plan_slot(state: &Shared, key: &str) -> Result<PlanSlot, ApiErr> {
    if !state.auth.plan_try_begin(key) {
        return Err(ApiErr::busy());
    }
    let slot = PlanSlot {
        state: state.clone(),
        key: key.to_string(),
    };
    if !state.auth.rate_ok(key, "plan", 20, Duration::from_secs(60)) {
        return Err(ApiErr::busy());
    }
    Ok(slot)
}

/// JSON error `{ "error": "..." }` with a status code.
#[derive(Debug)]
pub struct ApiErr(pub StatusCode, pub String);

impl ApiErr {
    pub fn new(code: StatusCode, msg: impl Into<String>) -> ApiErr {
        ApiErr(code, msg.into())
    }
    pub fn busy() -> ApiErr {
        ApiErr(StatusCode::TOO_MANY_REQUESTS, "Busy, try again in a moment".into())
    }
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

pub fn token_from(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    raw.split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_string())
        .filter(|v| !v.is_empty())
}

fn is_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .next()
                .is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
        })
}

pub fn set_cookie(token: &str, headers: &HeaderMap) -> String {
    let secure = if is_https(headers) { "; Secure" } else { "" };
    format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={COOKIE_MAX_AGE_S}{secure}")
}

pub fn clear_cookie(headers: &HeaderMap) -> String {
    let secure = if is_https(headers) { "; Secure" } else { "" };
    format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}")
}

/// What a staff member may call (path is relative to `/api`).
fn staff_allowed(method: &Method, path: &str) -> bool {
    if method == Method::GET {
        return matches!(
            path,
            "/space" | "/sites" | "/stream" | "/tasks" | "/history" | "/team/places"
        );
    }
    if method == Method::POST {
        let p: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if p == ["team", "location"] {
            return true;
        }
        return p.len() == 3
            && p[0] == "tasks"
            && p[1].parse::<u32>().is_ok()
            && matches!(p[2], "ack" | "on_way" | "done" | "decline");
    }
    false
}

/// Axum middleware for the `/api` router.
pub async fn guard(State(s): State<Shared>, mut req: Request, next: Next) -> Response {
    let full = req
        .extensions()
        .get::<OriginalUri>()
        .map(|u| u.0.path().to_string())
        .unwrap_or_else(|| req.uri().path().to_string());
    let path = full.strip_prefix("/api").unwrap_or(&full).to_string();
    if matches!(path.as_str(), "/health" | "/join" | "/me" | "/leave") {
        return next.run(req).await;
    }
    if s.auth.room.is_none() {
        req.extensions_mut().insert(Ctx {
            key: "local".into(),
            name: None,
        });
        return next.run(req).await;
    }
    let Some(token) = token_from(req.headers()) else {
        return ApiErr::new(StatusCode::UNAUTHORIZED, "join required").into_response();
    };
    let Some((name, role)) = s.auth.touch(&token) else {
        return ApiErr::new(StatusCode::UNAUTHORIZED, "join required").into_response();
    };
    if role == Role::Staff && !staff_allowed(req.method(), &path) {
        return ApiErr::new(StatusCode::FORBIDDEN, "Manager only").into_response();
    }
    if path.starts_with("/settings") || path.starts_with("/ai/cli") {
        let pin = req.headers().get("x-admin-pin").and_then(|v| v.to_str().ok());
        let write = req.method() != Method::GET;
        if s.auth.admin_pin.is_none() {
            if write {
                return ApiErr::new(StatusCode::FORBIDDEN, "Settings are read-only on this server").into_response();
            }
        } else if !s.auth.pin_ok(pin) {
            return ApiErr::new(StatusCode::FORBIDDEN, "Admin PIN required").into_response();
        }
    }
    req.extensions_mut().insert(Ctx {
        key: token,
        name: Some(name),
    });
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_has_the_right_shape() {
        let s = iso_now();
        assert_eq!(s.len(), 20);
        assert!(s.starts_with("20") && s.ends_with('Z'));
    }

    #[test]
    fn staff_may_only_do_the_listed_calls() {
        assert!(staff_allowed(&Method::GET, "/tasks"));
        assert!(staff_allowed(&Method::POST, "/tasks/3/ack"));
        assert!(!staff_allowed(&Method::POST, "/tasks/x/ack"));
        assert!(!staff_allowed(&Method::POST, "/scenario"));
        assert!(!staff_allowed(&Method::GET, "/settings"));
        assert!(!staff_allowed(&Method::POST, "/dispatch"));
        // floor-plan editing is for managers
        assert!(!staff_allowed(&Method::POST, "/spaces"));
        assert!(!staff_allowed(&Method::POST, "/spaces/check"));
        assert!(!staff_allowed(&Method::DELETE, "/spaces/custom-1"));
        assert!(!staff_allowed(&Method::GET, "/sites/custom-1/space"));
    }

    #[test]
    fn staff_may_list_sites_but_not_switch_them() {
        assert!(staff_allowed(&Method::GET, "/sites"));
        assert!(!staff_allowed(&Method::POST, "/site"));
    }

    #[test]
    fn rate_window_counts() {
        let a = Auth::open();
        for _ in 0..3 {
            assert!(a.rate_ok("k", "x", 3, Duration::from_secs(60)));
        }
        assert!(!a.rate_ok("k", "x", 3, Duration::from_secs(60)));
        assert!(a.rate_ok("other", "x", 3, Duration::from_secs(60)));
    }

    #[test]
    fn join_checks_the_code_and_devices_need_a_stream() {
        let a = Auth::new(Some("4821".into()), None);
        assert!(a.join("0000", "Tuan", Role::Manager).is_err());
        let (t, _) = a.join("4821", "Tuan", Role::Manager).unwrap();
        assert_eq!(t.len(), 32);
        assert!(a.devices().is_empty());
        a.stream_opened(&t);
        assert_eq!(a.devices().len(), 1);
        a.stream_closed(&t);
        assert!(a.devices().is_empty());
    }
}
