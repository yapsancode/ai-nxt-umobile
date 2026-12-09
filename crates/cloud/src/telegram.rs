//! Optional, outbound-only notifications for supervisor dispatches.
use crate::settings::read_dotenv;
use crate::state::{Shared, Task};
use proto::RecordStatus;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sim::Sim;
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Pending,
    Sent,
    Unconfirmed,
}

pub struct Telegram {
    client: Client,
    endpoint: String,
    chat_id: i64,
}

impl Telegram {
    pub fn load(dotenv: &Path) -> Option<Self> {
        let setting = |name| {
            std::env::var(name)
                .ok()
                .or_else(|| read_dotenv(dotenv, name))
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let token = setting("TELEGRAM_BOT_TOKEN");
        let chat = setting("TELEGRAM_CHAT_ID");
        if token.is_none() && chat.is_none() {
            return None;
        }
        let (Some(token), Some(chat_id)) = (token, chat.and_then(|id| id.parse::<i64>().ok()).filter(|id| *id != 0))
        else {
            tracing::warn!("Telegram disabled: set TELEGRAM_BOT_TOKEN and a numeric TELEGRAM_CHAT_ID");
            return None;
        };
        let valid_token = token.split_once(':').is_some_and(|(id, key)| {
            !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_digit())
                && !key.is_empty()
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        });
        if !valid_token {
            tracing::warn!("Telegram disabled: invalid TELEGRAM_BOT_TOKEN format");
            return None;
        }
        Self::new(format!("https://api.telegram.org/bot{token}/sendMessage"), chat_id)
            .map_err(|_| tracing::warn!("Telegram disabled: could not initialize HTTP client"))
            .ok()
    }

    pub(super) fn new(endpoint: String, chat_id: i64) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(6))
            .build()?;
        Ok(Self {
            client,
            endpoint,
            chat_id,
        })
    }

    async fn send(&self, text: &str) -> Result<(), String> {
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

/// Captured when the supervisor presses Send. The durability middleware releases it after commit.
#[derive(Clone)]
pub struct DispatchNotice {
    task_id: u32,
    text: String,
}

impl DispatchNotice {
    pub fn new(task: &Task, sim: &Sim) -> Self {
        let snap = sim.snapshot();
        let record = snap.records.iter().find(|r| r.zone == task.zone);
        let evidence = match record.map(|r| (r.status, r.waiting_est, r.last_obs_age_s)) {
            Some((RecordStatus::Ok, Some(waiting), _)) => format!(
                "{waiting} waiting now. Expect about {:.0} in 3 minutes if current rates hold.",
                snap.forecast.queue_in_3min
            ),
            Some((RecordStatus::Uncertain, Some(_), age)) => {
                format!("Queue count uncertain. Last observation {age:.0} s ago. Check the floor.")
            }
            Some((_, _, age)) => format!("Queue count unknown. Last observation {age:.0} s ago. Check the floor."),
            None => "Queue count unknown. Check the floor.".to_owned(),
        };
        let text = format!(
            "Flowline · SCENARIO · {}\nTask #{} at {} · {}\n{}\n{}\nTap Got it in Flowline’s floor team view, then Done when finished.",
            sim.space.name, task.id, task.created, sim.layout.queue_name, task.title, evidence
        );
        Self { task_id: task.id, text }
    }

    pub fn set_delivery(&self, state: &Shared, delivery: Delivery) {
        if let Some(task) = state.lock().tasks.iter_mut().find(|t| t.id == self.task_id) {
            task.telegram = Some(delivery);
        }
    }

    pub async fn deliver(self, state: Shared) {
        let Some(bot) = &state.telegram else { return };
        let status = match bot.send(&self.text).await {
            Ok(()) => Delivery::Sent,
            Err(reason) => {
                tracing::warn!(task_id = self.task_id, %reason, "Telegram dispatch unconfirmed");
                Delivery::Unconfirmed
            }
        };
        self.set_delivery(&state, status);
    }
}
