//! Optional Telegram messages to the floor team. Off unless a bot token and chat id are set
//! (Settings page or `TELEGRAM_BOT_TOKEN` / `TELEGRAM_CHAT_ID`). Only short text leaves: no video,
//! images or positions. The token sits in the request URL, so errors are never logged raw.

mod dispatch;

pub use dispatch::DispatchNotice;

use crate::settings::TelegramConfig;
use crate::state::Shared;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::mpsc;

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
        #[derive(Deserialize)]
        struct Reply {
            ok: bool,
        }
        // The request URL contains the token; never log a reqwest error or a raw bot response.
        let response = self
            .client
            .post(&self.endpoint)
            .json(&serde_json::json!({ "chat_id": self.chat_id, "text": text }))
            .send()
            .await
            .map_err(|_| "connection failed or timed out".to_owned())?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status().as_u16()));
        }
        match response.json::<Reply>().await {
            Ok(reply) if reply.ok => Ok(()),
            _ => Err("Telegram did not confirm the message".to_owned()),
        }
    }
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
                // The model only words the sentence (a few seconds at most); the built-in text
                // is the fallback. A newer notice may replace this one while it drafts.
                let draft = notice.draft(&state.http, &config);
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
                    Some(message) => format!("{message}\nWording by {}", config.fast_model),
                    None => format!("{}\nBuilt-in wording", notice.fallback()),
                };
                if let Err(reason) = bot.send(&text).await {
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
}
