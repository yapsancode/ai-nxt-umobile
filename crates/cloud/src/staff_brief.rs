//! The fast model writes the checkout briefing. The server owns the action, quantities and time horizon.
use crate::ai::{ModelTier, chat};
use crate::settings::{AiConfig, Engine};
use proto::{Forecast, WhatIfId};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

#[derive(Clone)]
pub struct StaffForecast {
    pub waiting: u32,
    pub forecast: Forecast,
    pub action: WhatIfId,
}

const PROMPT: &str = "Write a short checkout update for floor staff in plain English. The supervisor has already chosen the action; Flowline prints it separately. \
Reply with JSON containing current, outlook, and detail. Write current as a present-tense clause about the people in line, using {waiting} once. \
Write outlook as a clause about the possible queue length, using {projected} once. Flowline adds the three-minute horizon and the condition about current rates. \
Use simple queue language such as 'the line could grow to', 'the line may shrink to', or 'the queue could stay at', consistent with the counts. Use literal placeholders and omit other numbers, instructions and time expressions. \
Choose the most useful extra evidence for the approved action: detail is walkway (only when spill_in_s is present), throughput, or none. \
Example shape: {\"current\":\"There are {waiting} people in line\",\"outlook\":\"the queue could reach {projected}\",\"detail\":\"walkway\"}.";

const QUEUE_WORDS: &str =
    "a the of in line queue checkout at customers customer people person shoppers shopper waiting";
const CURRENT_WORDS: &str = "are is there currently now has";
const OUTLOOK_WORDS: &str = "could may might reach be about around roughly total number to";

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Detail {
    Walkway,
    Throughput,
    None,
}

#[derive(Deserialize)]
struct Draft {
    current: String,
    outlook: String,
    detail: Detail,
}

impl StaffForecast {
    fn trend_words(&self) -> &'static str {
        match (self.forecast.queue_in_3min.round() as u32).cmp(&self.waiting) {
            std::cmp::Ordering::Less => "ease shrink fall drop shorten decrease",
            std::cmp::Ordering::Equal => "remain stay hold",
            std::cmp::Ordering::Greater => "grow rise build increase lengthen",
        }
    }

    pub async fn draft(&self, client: &reqwest::Client, cfg: &AiConfig) -> Option<String> {
        if cfg.engine == Engine::Off || cfg.api_key.is_none() {
            return None;
        }
        let context = json!({
            "approved_action": self.action.id_str(),
            "waiting": self.waiting,
            "projected_in_three_minutes": self.forecast.queue_in_3min.round() as u32,
            "arrivals_per_min": self.forecast.arrivals_per_min,
            "capacity_per_min": self.forecast.capacity_per_min,
            "spill_in_s": self.forecast.spill_in_s,
        });
        let instructions = format!(
            "{PROMPT}\nAllowed words for either clause: {QUEUE_WORDS}. Additional current words: {CURRENT_WORDS}. Additional outlook words: {OUTLOOK_WORDS} {}.",
            self.trend_words()
        );
        let messages = json!([
            {"role":"system","content":instructions},
            {"role":"user","content":context.to_string()}
        ]);
        let completion = chat(client, cfg, ModelTier::Fast, messages, 180, true);
        // Bound the entire draft, including the client's JSON-compatibility retry.
        let reply = tokio::time::timeout(Duration::from_secs(4), completion)
            .await
            .ok()?
            .ok()?;
        let draft = serde_json::from_str(&reply).ok()?;
        self.render(draft)
    }

    fn render(&self, draft: Draft) -> Option<String> {
        let projected = self.forecast.queue_in_3min.round() as u32;
        let current = clause(&draft.current, "{waiting}", CURRENT_WORDS, "")?;
        let outlook = clause(&draft.outlook, "{projected}", OUTLOOK_WORDS, self.trend_words())?;
        // Each model-written clause has one quantity with a fixed meaning. The vocabulary excludes
        // new instructions, invented counts, negation and unverified claims about other zones.
        let current = current.replace("{waiting}", &self.waiting.to_string());
        let outlook = outlook
            .to_ascii_lowercase()
            .replace("{projected}", &projected.to_string());
        let mut text = format!("{current}. If current rates hold, {outlook} in 3 minutes.");
        match draft.detail {
            Detail::Walkway => {
                let seconds = self.forecast.spill_in_s?;
                if seconds <= 0.0 {
                    text.push_str(" The queue is at the estimated walkway threshold.");
                } else {
                    text.push_str(&format!(" The queue could reach the walkway in about {seconds:.0} s."));
                }
            }
            Detail::Throughput => text.push_str(&format!(
                " Checkout arrivals are {:.1}/min against capacity of {:.1}/min.",
                self.forecast.arrivals_per_min, self.forecast.capacity_per_min
            )),
            Detail::None => {}
        }
        Some(text)
    }
}

fn clause<'a>(raw: &'a str, slot: &str, verbs: &str, trend: &str) -> Option<&'a str> {
    let text = raw.trim().trim_end_matches('.');
    if text.len() > 100 || text.matches(slot).count() != 1 || text.split_whitespace().count() < 3 {
        return None;
    }
    text.split(' ')
        .all(|word| {
            word == slot
                || [QUEUE_WORDS, verbs, trend]
                    .iter()
                    .flat_map(|list| list.split_ascii_whitespace())
                    .any(|allowed| word.eq_ignore_ascii_case(allowed))
        })
        .then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::Los;

    fn facts() -> StaffForecast {
        StaffForecast {
            waiting: 7,
            forecast: Forecast {
                arrivals_per_min: 10.3,
                capacity_per_min: 6.0,
                queue_now: 7,
                queue_in_3min: 19.9,
                spill_in_s: Some(41.0),
                passage_los_in_3min: Los::E,
            },
            action: WhatIfId::OpenLane2,
        }
    }

    fn draft(outlook: &str) -> Draft {
        Draft {
            current: "There are {waiting} customers in line.".into(),
            outlook: outlook.into(),
            detail: Detail::Walkway,
        }
    }

    #[tokio::test]
    #[ignore = "calls the live TokenHub API with the host's API key"]
    async fn live_tokenhub_staff_brief() {
        use crate::settings::{SettingsStore, read_dotenv};
        let dotenv = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.env");
        let key = std::env::var("TOKENHUB_API_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .or_else(|| read_dotenv(&dotenv, "TOKENHUB_API_KEY"))
            .expect("Set TOKENHUB_API_KEY on the host");
        let cfg = SettingsStore::load(None, Some(key)).ai_config();
        let text = facts()
            .draft(&reqwest::Client::new(), &cfg)
            .await
            .expect("TokenHub did not return a usable staff brief within the dispatch deadline");
        println!("SCENARIO · {}\n{text}", cfg.fast_model);
    }

    #[test]
    fn renders_dispatch_snapshot_and_refuses_unsupported_claims() {
        let mut f = facts();
        let outlook = "the line could reach {projected}";
        assert_eq!(
            f.render(draft(outlook)).unwrap(),
            "There are 7 customers in line. If current rates hold, the line could reach 20 in 3 minutes. The queue could reach the walkway in about 41 s."
        );
        for bad in [
            "the line could reach 95",
            "open another till for {projected}",
            "the lobby is empty",
            "{projected} people at checkout and 100 more",
            "{projected} {projected} waiting",
            "only {waiting} waiting",
            "the queue may shrink to {projected}",
        ] {
            assert!(f.render(draft(bad)).is_none(), "{bad}");
        }
        f.forecast.spill_in_s = None;
        assert!(f.render(draft(outlook)).is_none());
        let mut rates = draft(outlook);
        rates.detail = Detail::Throughput;
        assert!(
            f.render(rates)
                .unwrap()
                .ends_with("10.3/min against capacity of 6.0/min.")
        );
        f.forecast.queue_in_3min = 2.0;
        let mut easing = draft("the queue could shrink to {projected}");
        easing.detail = Detail::None;
        assert!(f.render(easing).unwrap().contains("could shrink to 2 in 3 minutes"));
    }

    #[tokio::test]
    async fn slow_model_has_a_total_deadline_and_disabled_ai_skips_the_call() {
        use crate::settings::SettingsStore;
        use axum::{Router, routing::post};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = SettingsStore::load(None, None).ai_config();
        cfg.base_url = format!("http://{}", listener.local_addr().unwrap());
        let (attempt, mut attempts) = tokio::sync::mpsc::unbounded_channel();
        let app = Router::new().route(
            "/chat/completions",
            post(move || {
                attempt.send(()).unwrap();
                std::future::pending::<&'static str>()
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::new();
        let forecast = facts();
        assert!(forecast.draft(&client, &cfg).await.is_none());
        cfg.api_key = Some("local-test".into());
        cfg.engine = Engine::Off;
        assert!(forecast.draft(&client, &cfg).await.is_none());
        assert!(attempts.try_recv().is_err());
        cfg.engine = Engine::Api;
        cfg.timeout_s = 30;
        let draft = tokio::time::timeout(Duration::from_secs(8), forecast.draft(&client, &cfg))
            .await
            .unwrap();
        assert!(draft.is_none());
        assert!(attempts.try_recv().is_ok());
        server.abort();
    }
}
