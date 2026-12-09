//! Outbound Telegram messages for shared-floor alerts and supervisor dispatches.
use crate::settings::{AiConfig, read_dotenv};
use crate::staff_brief::{StaffForecast, people_waiting};
use crate::state::{Shared, Task, TaskStatus};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sim::Sim;
use std::path::Path;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Pending,
    Sent,
    Unconfirmed,
    Skipped,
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

/// The channel wakes one worker. The pending notices belong to the floor and disappear on reset.
pub fn floor_sender(state: Shared) -> mpsc::Sender<()> {
    let (tx, mut rx) = mpsc::channel(1);
    tokio::spawn(async move {
        let Some(bot) = &state.telegram else { return };
        while rx.recv().await.is_some() {
            'pending: loop {
                let next = state.lock().floor_alerts.next();
                let Some(notice) = next else { break };
                let config = state.settings().ai_config();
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
                let text = match result {
                    Some(message) => format!("{message}\nWording by {}", config.fast_model),
                    None => format!("{}\nBuilt-in wording", notice.fallback()),
                };
                // A timeout can follow a successful send. Retrying could page staff twice.
                if let Err(reason) = bot.send(&text).await {
                    tracing::warn!(%reason, "Telegram floor alert delivery unconfirmed");
                }
            }
        }
    });
    tx
}

/// Captured when the supervisor presses Send. The durability middleware releases it after commit.
#[derive(Clone)]
pub struct DispatchNotice {
    task_id: u32,
    header: String,
    fallback: String,
    fresh: Option<StaffForecast>,
    config: AiConfig,
}

impl DispatchNotice {
    pub fn new(task: &Task, sim: &Sim, briefing: Result<StaffForecast, String>, config: AiConfig) -> Self {
        let (fallback, fresh) = match briefing {
            Ok(facts) => (
                format!(
                    "{} At this pace, expect about {:.0} in line in 3 minutes.",
                    people_waiting(facts.waiting),
                    facts.forecast.queue_in_3min
                ),
                Some(facts),
            ),
            Err(check) => (check, None),
        };
        let header = format!(
            "SCENARIO · {}\nYour supervisor sent Task #{} for {}.\n{} · {} simulated time",
            task.title, task.id, sim.layout.queue_name, sim.space.name, task.created
        );
        Self {
            task_id: task.id,
            header,
            fallback,
            fresh,
            config,
        }
    }

    pub fn set_delivery(&self, state: &Shared, delivery: Delivery) {
        if let Some(task) = state.lock().tasks.iter_mut().find(|t| t.id == self.task_id) {
            task.telegram = Some(delivery);
        }
    }

    pub async fn deliver(self, state: Shared) {
        let Some(bot) = &state.telegram else { return };
        let config = &self.config;
        let draft = match &self.fresh {
            Some(facts) => facts.draft(&state.http, config).await,
            None => None,
        };
        // The floor team can close a task or the supervisor can reset the floor while HY4 drafts.
        {
            let mut floor = state.lock();
            let Some(task) = floor.tasks.iter_mut().find(|t| t.id == self.task_id) else {
                return;
            };
            if matches!(task.status, TaskStatus::Done | TaskStatus::Declined) {
                task.telegram = Some(Delivery::Skipped);
                return;
            }
        }
        let (evidence, source) = match &draft {
            Some(text) => (text.as_str(), config.fast_model.as_str()),
            None => (self.fallback.as_str(), "built-in"),
        };
        let text = format!(
            "{}\n{evidence}\nTap Got it in Flowline’s floor team view, then Done when finished.\nQueue brief · {source}",
            self.header
        );
        let status = match bot.send(&text).await {
            Ok(()) => Delivery::Sent,
            Err(reason) => {
                tracing::warn!(task_id = self.task_id, %reason, "Telegram dispatch unconfirmed");
                Delivery::Unconfirmed
            }
        };
        self.set_delivery(&state, status);
    }
}
