//! Optional Telegram messages to the floor team. Off unless a bot token and chat id are set
//! (Settings page or `TELEGRAM_BOT_TOKEN` / `TELEGRAM_CHAT_ID`). Only short text leaves: no video,
//! images or positions. The token sits in the request URL, so errors are never logged raw.

mod dispatch;

pub use dispatch::DispatchNotice;

use crate::settings::{AiConfig, Engine, TelegramConfig};
use crate::state::Shared;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::time::Duration;
use tokio::sync::mpsc;

/// A floor alert or dispatch message never waits longer than this for the model's wording.
pub(crate) const WORDING_DEADLINE: Duration = Duration::from_secs(4);
/// The longest `retry_after` a floor alert will wait out once before giving up.
const MAX_RETRY_AFTER_S: u64 = 10;

/// The model's wording for an alert, or `None` (the caller sends the built-in text). Capped at
/// `deadline` in total on every engine. The CLI needs 8 to 30 s, so on that engine the model is
/// skipped and `draft` is never even started.
pub(crate) async fn bounded_wording<F>(cfg: &AiConfig, deadline: Duration, draft: F) -> Option<String>
where
    F: Future<Output = Option<String>>,
{
    if cfg.engine == Engine::Cli {
        return None;
    }
    tokio::time::timeout(deadline, draft).await.ok().flatten()
}

/// The source named in a message footer: the model that really wrote it, else `built-in`.
pub(crate) fn wording_source(cfg: &AiConfig, drafted: bool) -> String {
    if drafted {
        crate::ai::model_name(cfg, false)
    } else {
        "built-in".into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Pending,
    Sent,
    Unconfirmed,
    Skipped,
}

/// `123456789:AA...`: digits, a colon, then letters, digits, `_` or `-`.
pub fn valid_bot_token(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, key)| {
        !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_digit())
            && !key.is_empty()
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// The HTTP client every send shares. It never follows redirects and gives up after 6 s.
pub fn http_client() -> Client {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6))
        .build()
        .unwrap_or_default()
}

#[derive(Clone)]
pub struct Telegram {
    client: Client,
    endpoint: String,
    chat_id: i64,
}

impl Telegram {
    pub fn from_config(client: Client, cfg: &TelegramConfig) -> Self {
        Self::with_client(
            client,
            format!("https://api.telegram.org/bot{}/sendMessage", cfg.token),
            cfg.chat_id,
        )
    }

    /// A bot at any endpoint (tests point this at a local fake).
    pub fn with_client(client: Client, endpoint: String, chat_id: i64) -> Self {
        Self {
            client,
            endpoint,
            chat_id,
        }
    }

    pub async fn send(&self, text: &str) -> Result<(), String> {
        self.attempt(text).await.map_err(|f| match f {
            Fail::RateLimited(_) => "HTTP 429".to_owned(),
            Fail::Other(reason) => reason,
        })
    }

    /// Floor alerts only: a 429 means Telegram did not send the message, so waiting out a short
    /// `retry_after` and sending once more cannot page anyone twice. Dispatch messages use
    /// [`send`](Self::send) and are never repeated.
    pub async fn send_floor(&self, text: &str) -> Result<(), String> {
        match self.attempt(text).await {
            Err(Fail::RateLimited(Some(wait))) if wait <= Duration::from_secs(MAX_RETRY_AFTER_S) => {
                tokio::time::sleep(wait).await;
                self.send(text).await
            }
            Err(Fail::RateLimited(_)) => Err("HTTP 429".to_owned()),
            Err(Fail::Other(reason)) => Err(reason),
            Ok(()) => Ok(()),
        }
    }

    async fn attempt(&self, text: &str) -> Result<(), Fail> {
        #[derive(Deserialize)]
        struct Reply {
            ok: bool,
        }
        #[derive(Deserialize)]
        struct Limited {
            parameters: Option<Params>,
        }
        #[derive(Deserialize)]
        struct Params {
            retry_after: Option<u64>,
        }
        // The request URL contains the token; never log a reqwest error or a raw bot response.
        let response = self
            .client
            .post(&self.endpoint)
            .json(&serde_json::json!({ "chat_id": self.chat_id, "text": text }))
            .send()
            .await
            .map_err(|_| Fail::Other("connection failed or timed out".to_owned()))?;
        let status = response.status();
        if status.as_u16() == 429 {
            let wait = response
                .json::<Limited>()
                .await
                .ok()
                .and_then(|l| l.parameters)
                .and_then(|p| p.retry_after)
                .map(Duration::from_secs);
            return Err(Fail::RateLimited(wait));
        }
        if !status.is_success() {
            return Err(Fail::Other(format!("HTTP {}", status.as_u16())));
        }
        match response.json::<Reply>().await {
            Ok(reply) if reply.ok => Ok(()),
            _ => Err(Fail::Other("Telegram did not confirm the message".to_owned())),
        }
    }
}

enum Fail {
    /// Telegram refused for now and may say when to try again.
    RateLimited(Option<Duration>),
    Other(String),
}

/// `POST /api/settings/telegram-test`: one short message so the host can see it arrive.
pub async fn send_test(state: &Shared) -> Result<(), String> {
    let bot = state
        .telegram()
        .ok_or("Telegram is off: save a bot token and a chat ID first")?;
    bot.send("Flowline · SCENARIO · test message. Floor alerts will arrive in this chat.")
        .await
}

/// The channel wakes one worker. Pending notices belong to the floor and vanish on reset.
pub fn floor_sender(state: Shared) -> mpsc::Sender<()> {
    let (tx, mut rx) = mpsc::channel(1);
    tokio::spawn(async move {
        while rx.recv().await.is_some() {
            'pending: loop {
                let next = state.lock().floor_alerts.next();
                let Some(notice) = next else { break };
                let config = state.settings().ai_config();
                // The model only words the sentence and never holds the alert up: at most 4 s
                // in total on any engine, and the (slow) CLI is not asked at all. The built-in
                // text is the fallback. A newer notice may replace this one while it drafts.
                let draft = bounded_wording(&config, WORDING_DEADLINE, notice.draft(&state.http, &config));
                tokio::pin!(draft);
                let result = loop {
                    tokio::select! {
                        result = &mut draft => break result,
                        wake = rx.recv() => {
                            if wake.is_none() { return; }
                            if !state.lock().floor_alerts.is_next(&notice) {
                                continue 'pending;
                            }
                        }
                    }
                };
                {
                    let mut floor = state.lock();
                    if !floor.floor_alerts.is_next(&notice) {
                        continue;
                    }
                    floor.floor_alerts.take_next();
                }
                // Switched off meanwhile: drop it. A timeout can follow a successful send, so
                // a failed send is never retried (it could page staff twice).
                let Some(bot) = state.telegram() else { continue };
                let text = match result {
                    Some(message) => format!("{message}\nWording by {}", wording_source(&config, true)),
                    None => format!("{}\nBuilt-in wording", notice.fallback()),
                };
                if let Err(reason) = bot.send_floor(&text).await {
                    tracing::warn!(%reason, "Telegram floor alert delivery unconfirmed");
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_shape() {
        assert!(valid_bot_token("123456:AA-b_9"));
        for bad in ["", "abc", "123:", ":abc", "12a:abc", "123:ab c", "123:ab/c"] {
            assert!(!valid_bot_token(bad), "{bad}");
        }
    }

    fn cfg(engine: Engine) -> AiConfig {
        let mut c = crate::settings::SettingsStore::load(None, Some("k-1234567890".into())).ai_config();
        c.engine = engine;
        c.fast_model = "fast-one".into();
        c.cli_model = "cli-one".into();
        c
    }

    #[tokio::test]
    async fn wording_is_capped_and_the_cli_is_not_asked() {
        let slow = async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Some("late".to_string())
        };
        let started = std::time::Instant::now();
        let got = bounded_wording(&cfg(Engine::Api), Duration::from_millis(50), slow).await;
        assert!(got.is_none() && started.elapsed() < Duration::from_secs(5));
        let quick = async { Some("hello".to_string()) };
        assert_eq!(
            bounded_wording(&cfg(Engine::Api), Duration::from_secs(4), quick)
                .await
                .as_deref(),
            Some("hello")
        );
        // CLI engine: the draft future is never polled
        let polled = std::sync::atomic::AtomicBool::new(false);
        let draft = async {
            polled.store(true, std::sync::atomic::Ordering::SeqCst);
            Some("x".to_string())
        };
        assert!(
            bounded_wording(&cfg(Engine::Cli), Duration::from_secs(4), draft)
                .await
                .is_none()
        );
        assert!(!polled.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn the_footer_names_the_model_that_answered() {
        assert_eq!(wording_source(&cfg(Engine::Api), true), "fast-one");
        assert_eq!(wording_source(&cfg(Engine::Cli), true), "cli-one");
        assert_eq!(wording_source(&cfg(Engine::Api), false), "built-in");
    }

    /// A fake Telegram: the first `limited` calls answer 429 with `retry_after`, then 200.
    async fn fake_bot(limited: usize, retry_after: u64) -> (Telegram, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use axum::{Json, Router, http::StatusCode, routing::post};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let app = Router::new().route(
            "/bot/sendMessage",
            post(move || {
                let n = seen.fetch_add(1, Ordering::SeqCst);
                async move {
                    if n < limited {
                        (
                            StatusCode::TOO_MANY_REQUESTS,
                            Json(serde_json::json!({"ok": false, "parameters": {"retry_after": retry_after}})),
                        )
                    } else {
                        (StatusCode::OK, Json(serde_json::json!({"ok": true})))
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/bot/sendMessage", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (Telegram::with_client(Client::new(), url, 1), calls)
    }

    #[tokio::test]
    async fn a_floor_alert_waits_out_one_429_but_a_dispatch_message_never_repeats() {
        use std::sync::atomic::Ordering;
        let (bot, calls) = fake_bot(1, 1).await;
        assert!(bot.send_floor("alert").await.is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 2, "one retry after retry_after");
        // dispatch: a single attempt, the 429 is reported
        let (bot, calls) = fake_bot(1, 1).await;
        assert_eq!(bot.send("dispatch").await.unwrap_err(), "HTTP 429");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        // a floor alert retries only once, and not when Telegram asks for a long wait
        let (bot, calls) = fake_bot(5, 1).await;
        assert!(bot.send_floor("alert").await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let (bot, calls) = fake_bot(5, 600).await;
        assert!(bot.send_floor("alert").await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
