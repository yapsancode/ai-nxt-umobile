//! The message sent when the supervisor dispatches a task. Captured at dispatch, delivered after.

use super::Delivery;
use crate::settings::AiConfig;
use crate::staff_brief::StaffForecast;
use crate::state::{Shared, Task, TaskStatus};
use sim::Sim;

#[derive(Clone)]
pub struct DispatchNotice {
    task_id: u32,
    header: String,
    fallback: String,
    fresh: Option<StaffForecast>,
    config: AiConfig,
}

impl DispatchNotice {
    /// `briefing` is the queue facts at the latest observation, or why there are none.
    pub fn new(task: &Task, sim: &Sim, briefing: Result<StaffForecast, String>, config: AiConfig) -> Self {
        let (fallback, fresh) = match briefing {
            Ok(facts) => (
                format!(
                    "{} waiting at the latest observation. Expect about {:.0} in 3 minutes if current rates hold.",
                    facts.waiting, facts.forecast.queue_in_3min
                ),
                Some(facts),
            ),
            Err(check) => (check, None),
        };
        let who = task
            .assignee_name
            .as_deref()
            .map(|n| format!(" · for {n}"))
            .unwrap_or_default();
        let header = format!(
            "Flowline · SCENARIO · {}\nTask #{} at {}{who} · {}\n{}",
            sim.space.name, task.id, task.created, sim.layout.queue_name, task.title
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

    /// Best-effort: the HY4 wording is an add-on, the built-in text always works.
    pub async fn deliver(self, state: Shared) {
        let Some(bot) = state.telegram() else { return };
        let draft = match &self.fresh {
            Some(facts) => facts.draft(&state.http, &self.config).await,
            None => None,
        };
        // The team can close the task, or the supervisor reset the floor, while HY4 drafts.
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
            Some(text) => (text.as_str(), self.config.fast_model.as_str()),
            None => (self.fallback.as_str(), "built-in"),
        };
        let text = format!(
            "{}\n{evidence}\nTap Got it in Flowline\u{2019}s floor team view, then Done when finished.\nQueue brief · {source}",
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
