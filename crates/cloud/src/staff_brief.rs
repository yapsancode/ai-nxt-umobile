//! The fast model writes the checkout briefing. The server owns the action, quantities and time horizon.
use crate::ai::{self, Opts};
use crate::floor_alerts::{FloorNotice, NoticeKind};
use crate::settings::AiConfig;
use proto::{Forecast, WhatIfId};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

#[derive(Clone)]
pub struct StaffForecast {
    pub waiting: u32,
    pub forecast: Forecast,
    pub action: WhatIfId,
    /// The venue's word for a staffed lane ("checkout", "gate", "counter", "kiosk", "till").
    pub noun: &'static str,
}

pub fn people_waiting(count: u32) -> String {
    match count {
        0 => "Nobody is waiting.".into(),
        1 => "One person is waiting.".into(),
        n => format!("{n} people are waiting."),
    }
}

pub fn duration_words(seconds: f64) -> String {
    let seconds = seconds.round() as u64;
    let minutes = seconds / 60;
    let remaining = seconds % 60;
    let mins = if minutes == 1 { "minute" } else { "minutes" };
    let secs = if remaining == 1 { "second" } else { "seconds" };
    match (minutes, remaining) {
        (0, 0) => "less than a second".into(),
        (0, s) => format!("{s} {secs}"),
        (m, 0) => format!("{m} {mins}"),
        (m, s) => format!("{m} {mins} {s} {secs}"),
    }
}

pub fn forecast_duration(seconds: f64) -> String {
    let step = if seconds >= 60.0 {
        15.0
    } else if seconds >= 10.0 {
        5.0
    } else {
        1.0
    };
    duration_words((seconds / step).round() * step)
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
    /// The same facts, worded for this venue's noun for a staffed lane.
    pub fn with_noun(mut self, noun: &'static str) -> Self {
        self.noun = noun;
        self
    }

    /// The words a model clause may use: the fixed list, plus this venue's noun (singular and plural).
    fn queue_words(&self) -> String {
        if self.noun == "checkout" {
            QUEUE_WORDS.to_string()
        } else {
            format!("{QUEUE_WORDS} {} {}s", self.noun, self.noun)
        }
    }

    /// What serves the line, as the built-in sentence names it ("tills" for checkouts).
    fn servers(&self) -> String {
        if self.noun == "checkout" {
            "tills".to_string()
        } else {
            format!("{}s", self.noun)
        }
    }

    fn trend_words(&self) -> &'static str {
        match (self.forecast.queue_in_3min.round() as u32).cmp(&self.waiting) {
            std::cmp::Ordering::Less => "ease shrink fall drop shorten decrease",
            std::cmp::Ordering::Equal => "remain stay hold",
            std::cmp::Ordering::Greater => "grow rise build increase lengthen",
        }
    }

    pub async fn draft(&self, client: &reqwest::Client, cfg: &AiConfig) -> Option<String> {
        // Off, or no key: the built-in text.
        if ai::unavailable(cfg).is_some() {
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
        let prompt = PROMPT.replacen("checkout update", &format!("{} update", self.noun), 1);
        let instructions = format!(
            "{prompt}\nAllowed words for either clause: {}. Additional current words: {CURRENT_WORDS}. Additional outlook words: {OUTLOOK_WORDS} {}.",
            self.queue_words(),
            self.trend_words()
        );
        // Bound the entire draft, including the client's JSON-compatibility retry. The caller
        // (telegram) also caps it and skips the slow CLI engine.
        let deadline = Duration::from_secs(4);
        let reply = ai::complete(
            client,
            cfg,
            &instructions,
            &context.to_string(),
            Opts::fast(180, true, Some(deadline)),
        )
        .await
        .ok()?;
        let draft = serde_json::from_str(&reply).ok()?;
        self.render(draft)
    }

    fn render(&self, draft: Draft) -> Option<String> {
        let projected = self.forecast.queue_in_3min.round() as u32;
        let queue = self.queue_words();
        let current = clause(&draft.current, "{waiting}", &queue, CURRENT_WORDS, "")?;
        let outlook = clause(&draft.outlook, "{projected}", &queue, OUTLOOK_WORDS, self.trend_words())?;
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
                    text.push_str(" The queue may already be at the edge of the walkway.");
                } else {
                    text.push_str(&format!(
                        " The queue could reach the walkway in about {}.",
                        forecast_duration(seconds)
                    ));
                }
            }
            Detail::Throughput => text.push_str(&format!(
                " Each minute, about {:.1} people join the line and the {} can serve about {:.1}.",
                self.forecast.arrivals_per_min,
                self.servers(),
                self.forecast.capacity_per_min
            )),
            Detail::None => {}
        }
        Some(text)
    }
}

/// Number words a model could use to slip a figure past a digit check.
const NUMBER_WORDS: &[&str] = &[
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
    "thirty",
    "forty",
    "fifty",
    "sixty",
    "seventy",
    "eighty",
    "ninety",
    "hundred",
    "thousand",
    "half",
    "double",
    "twice",
    "dozen",
    "couple",
];

/// Does a model-written sentence carry a quantity? Any numeric character in any script (full-width
/// digits, Arabic-Indic digits, roman numeral and fraction signs...) or a spelled-out number.
/// Every number in a notice comes from the server's `details`, never from the model.
fn has_number(sentence: &str) -> bool {
    sentence.chars().any(char::is_numeric)
        || sentence
            .split(|c: char| !c.is_alphabetic())
            .map(str::to_lowercase)
            .any(|w| {
                NUMBER_WORDS.contains(&w.as_str())
                    || w.strip_suffix('s').is_some_and(|plural| NUMBER_WORDS.contains(&plural))
                    || w.strip_suffix("th").is_some_and(|stem| {
                        matches!(stem, "four" | "fif" | "six" | "seven" | "ten" | "twen" | "hundred")
                    })
            })
}

fn clause<'a>(raw: &'a str, slot: &str, queue: &str, verbs: &str, trend: &str) -> Option<&'a str> {
    let text = raw.trim().trim_end_matches('.');
    if text.len() > 100 || text.matches(slot).count() != 1 || text.split_whitespace().count() < 3 {
        return None;
    }
    text.split(' ')
        .all(|word| {
            word == slot
                || [queue, verbs, trend]
                    .iter()
                    .flat_map(|list| list.split_ascii_whitespace())
                    .any(|allowed| word.eq_ignore_ascii_case(allowed))
        })
        .then_some(text)
}

/// The model writes the staff-facing sentence and chooses where the verified details go.
/// Only the server supplies locations, measurements, forecasts and approved instructions.
impl FloorNotice {
    pub async fn draft(&self, client: &reqwest::Client, cfg: &AiConfig) -> Option<String> {
        if ai::unavailable(cfg).is_some() {
            return None;
        }
        let guide = match self.kind {
            NoticeKind::Forecast => "Ask staff to watch the line. Example: Please keep an eye on {area}.",
            NoticeKind::Clear => {
                "Say that people can move through both areas again. Example: People can get through {area} again."
            }
            NoticeKind::Check => "Ask staff to check on site. Example: Please take a look at {area} in person.",
            _ => "Ask staff to check the affected location. Example: Can someone check {area}?",
        };
        let prompt = format!(
            "Write a friendly Telegram alert for floor staff in plain English. {guide} \
             Use your own short sentence with the literal placeholder {{area}} exactly once. \
             A separate line must contain the literal {{details}}. Put these two lines in the order you would send them. \
             Flowline will insert the actual location and readings. Do not add numbers, facts, urgency or interventions. \
             Return JSON with one string field named message."
        );
        let facts = json!({"event": self.kind, "area": self.area, "details": self.details});
        let deadline = Duration::from_secs(4);
        let reply = ai::complete(
            client,
            cfg,
            &prompt,
            &facts.to_string(),
            Opts::fast(160, true, Some(deadline)),
        )
        .await
        .ok()?;
        let message = crate::ai::extract_json(&reply)?;
        self.render_draft(message.get("message")?.as_str()?)
    }

    fn render_draft(&self, raw: &str) -> Option<String> {
        let mut lines = raw.lines().map(str::trim).filter(|line| !line.is_empty());
        let first = lines.next()?;
        let second = lines.next()?;
        let (sentence, details_first) = match (first, second) {
            ("{details}", sentence) => (sentence, true),
            (sentence, "{details}") => (sentence, false),
            _ => return None,
        };
        // Every number in a notice comes from `details`: a digit in the model's sentence is refused.
        if lines.next().is_some()
            || sentence.len() > 110
            || sentence.matches("{area}").count() != 1
            || has_number(sentence)
        {
            return None;
        }
        let phrase = sentence
            .trim_end_matches(['.', '?'])
            .to_ascii_lowercase()
            .replace(',', " ");
        if self.kind == NoticeKind::Clear
            && (sentence.ends_with('?')
                || !["{area} are ", "people can ", "you can "]
                    .iter()
                    .any(|start| phrase.starts_with(start))
                || phrase.contains("open {area}")
                || phrase.contains("clear {area}"))
        {
            return None;
        }
        let (terms, intent): (&str, &[&str]) = match self.kind {
            NoticeKind::Forecast => (
                "watch monitor keep an a close eye on out for closely",
                &["watch", "monitor", "eye on", "eye out for"],
            ),
            NoticeKind::Clear => (
                "people can get move walk pass through freely open clear again now are both",
                &[
                    "are clear",
                    "are both clear",
                    "are open",
                    "are both open",
                    "can get through",
                    "can move through",
                    "can walk through",
                    "can pass through",
                ],
            ),
            _ => (
                "check take have a quick look at visit on site in person",
                &["check", "look at", "visit"],
            ),
        };
        let padded = format!(" {phrase} ");
        let allowed = "please can could you someone team {area}";
        if !phrase.split_whitespace().all(|w| {
            allowed
                .split_whitespace()
                .chain(terms.split_whitespace())
                .any(|term| term == w)
        }) || !intent.iter().any(|i| padded.contains(&format!(" {i} ")))
        {
            return None;
        }
        let lead = sentence.replace("{area}", &self.area);
        let body = if details_first {
            format!("{}\n{lead}", self.details)
        } else {
            format!("{lead}\n{}", self.details)
        };
        Some(self.format(&body))
    }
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
            noun: "checkout",
        }
    }

    #[test]
    fn a_gate_venue_gets_gate_wording_in_the_staff_brief() {
        let gate = facts().with_noun("gate");
        let text = gate
            .render(Draft {
                current: "There are {waiting} people at the gate.".into(),
                outlook: "the queue could reach {projected}".into(),
                detail: Detail::Throughput,
            })
            .expect("a sentence about the gate is allowed");
        assert!(text.contains("the gates can serve"), "{text}");
        assert!(
            !text.to_lowercase().contains("checkout") && !text.contains("tills"),
            "{text}"
        );
        // the checkout venues still refuse a word that is not on their list
        let draft = || Draft {
            current: "There are {waiting} people at the gate.".into(),
            outlook: "the queue could reach {projected}".into(),
            detail: Detail::None,
        };
        assert!(facts().render(draft()).is_none());
        assert!(gate.queue_words().contains("gate gates"));
    }

    fn draft(outlook: &str) -> Draft {
        Draft {
            current: "There are {waiting} customers in line.".into(),
            outlook: outlook.into(),
            detail: Detail::Walkway,
        }
    }

    #[test]
    fn renders_dispatch_snapshot_and_refuses_unsupported_claims() {
        let mut f = facts();
        let outlook = "the line could reach {projected}";
        assert_eq!(
            f.render(draft(outlook)).unwrap(),
            "There are 7 customers in line. If current rates hold, the line could reach 20 in 3 minutes. The queue could reach the walkway in about 40 seconds."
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
                .ends_with("about 10.3 people join the line and the tills can serve about 6.0.")
        );
        f.forecast.queue_in_3min = 2.0;
        let mut easing = draft("the queue could shrink to {projected}");
        easing.detail = Detail::None;
        assert!(f.render(easing).unwrap().contains("could shrink to 2 in 3 minutes"));
    }

    #[test]
    fn the_model_sentence_may_not_carry_any_number() {
        for ok in [
            "Please keep an eye on {area}.",
            "People can get through {area} again.",
            "Can someone check {area}?",
            "Someone should check on the line at the front, one moment please."
                .replace("one moment", "a moment")
                .as_str(),
        ] {
            assert!(!has_number(ok), "{ok}");
        }
        for bad in [
            "Please check {area} in 5 minutes",
            "Please check {area} in \u{ff15} minutes", // full-width digit
            "Please check {area} in \u{0665} minutes", // Arabic-Indic digit
            "Please check {area} in \u{2465} minutes", // circled digit
            "Please check {area} in \u{00bd} an hour", // vulgar fraction
            "Please check {area} in \u{2166} minutes", // roman numeral
            "Please check {area} in five minutes",
            "Please check {area}, twenty people are there",
            "Please check {area} in Thirty seconds",
            "A hundred people are at {area}",
            "Please check {area}: thousands wait",
            "Half the line has left {area}",
            "Please check {area} twice",
            "There is double the crowd at {area}",
            "Please check {area} for the fifth time",
            "Please check {area} one more time",
        ] {
            assert!(has_number(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn slow_model_has_a_total_deadline_and_disabled_ai_skips_the_call() {
        use crate::settings::{Engine, SettingsStore};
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
