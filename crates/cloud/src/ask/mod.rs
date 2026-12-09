//! Ask HY4, grounded: a plain-language question about the day ("I expect 500 people today, how many
//! checkouts?") answered from the simulator, never from the model's own numbers.
//!
//! 1. HY4 turns the question into a strict intent (`intent.rs`); a keyword parser is the fallback.
//! 2. The server, with no AI, builds the arrival curve from history and runs the seeded planner
//!    (`engine.rs`).
//! 3. HY4 writes 2 to 4 sentences from the result only; a sentence with a number that is not in the
//!    result is thrown away and a template sentence is used instead (`answer.rs`).
//!
//! The model sits behind [`TextModel`] so everything but the real call is testable offline.

mod answer;
mod engine;
mod intent;

pub use intent::Intent;

use crate::ai;
use crate::history::{HistoryStore, weekday_of};
use crate::settings::{AiConfig, Engine};
use serde_json::{Value, json};
use space::Space;
use std::future::Future;
use std::pin::Pin;
use std::time::Instant;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One text answer from a model. `Err` is a short sentence, safe to show.
pub trait TextModel: Send + Sync {
    /// The source label shown with an answer (`codebuddy`, `hy4`).
    fn name(&self) -> &str;
    fn complete<'a>(&'a self, system: &'a str, user: &'a str) -> BoxFut<'a, Result<String, String>>;
}

/// HY4 through the configured engine: the CodeBuddy CLI (`hy4-flash`) or the TokenHub API.
pub struct LiveModel {
    client: reqwest::Client,
    cfg: AiConfig,
}

impl LiveModel {
    /// `None` when the engine is off.
    pub fn from_config(client: reqwest::Client, cfg: AiConfig) -> Option<LiveModel> {
        (cfg.engine != Engine::Off).then_some(LiveModel { client, cfg })
    }
}

impl TextModel for LiveModel {
    fn name(&self) -> &str {
        match self.cfg.engine {
            Engine::Codebuddy => "codebuddy",
            _ => "hy4",
        }
    }

    fn complete<'a>(&'a self, system: &'a str, user: &'a str) -> BoxFut<'a, Result<String, String>> {
        Box::pin(async move {
            match self.cfg.engine {
                Engine::Codebuddy => {
                    ai::run_codebuddy(&self.cfg, system, "Answer using the Flowline data on stdin.", user).await
                }
                Engine::Api => {
                    let msgs = json!([
                        {"role": "system", "content": system},
                        {"role": "user", "content": user},
                    ]);
                    ai::chat(&self.client, &self.cfg, &self.cfg.fast_model, msgs, 500, false).await
                }
                Engine::Off => Err("AI engine is set to off".into()),
            }
        })
    }
}

/// What the answer needs besides the question.
pub struct AskInput<'a> {
    pub question: &'a str,
    pub space: &'a Space,
    pub store: Option<&'a HistoryStore>,
    /// Today's date (`YYYY-MM-DD`), for "today" and "tomorrow".
    pub today: &'a str,
}

/// The response of `POST /api/ask` (contract `AskResponse`).
#[derive(Debug, serde::Serialize)]
pub struct AskResponse {
    pub intent: Intent,
    pub inputs_used: Value,
    pub result: Value,
    pub answer: String,
    /// Who wrote the answer: `codebuddy`, `hy4` or `template`.
    pub source: String,
    /// Who read the question: `codebuddy`, `hy4` or `fallback` (keyword parser).
    pub intent_source: String,
    /// Why a fallback was used, if one was.
    pub notes: Vec<String>,
    pub latency_ms: u64,
}

const MAX_QUESTION_CHARS: usize = 400;

pub async fn ask(model: Option<&dyn TextModel>, inp: AskInput<'_>) -> Result<AskResponse, String> {
    let started = Instant::now();
    let question: String = inp
        .question
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(MAX_QUESTION_CHARS)
        .collect();
    let question = question.trim();
    if question.is_empty() {
        return Err("Type a question first.".into());
    }
    let mut notes = Vec::new();

    // 1. the intent: HY4, else keywords. The model fills nothing the question does not say.
    let (intent, intent_source) = match model {
        Some(m) => {
            let today = weekday_of(inp.today).unwrap_or("mon");
            let user = format!("Today is {} ({today}).\nQuestion: {question}", inp.today);
            match m.complete(intent::INTENT_PROMPT, &user).await {
                Ok(text) => match intent::from_model_text(&text) {
                    Some(i) => (i, m.name().to_string()),
                    None => {
                        notes.push("HY4's reading of the question was not valid, so keywords were used.".into());
                        (intent::fallback(question, inp.today), "fallback".into())
                    }
                },
                Err(e) => {
                    notes.push(format!("HY4 could not read the question ({e}); keywords were used."));
                    (intent::fallback(question, inp.today), "fallback".into())
                }
            }
        }
        None => (intent::fallback(question, inp.today), "fallback".into()),
    };

    // 2. the numbers: no AI, seeded
    let space = inp.space.clone();
    let store = inp.store.cloned();
    let it = intent.clone();
    let computed = tokio::task::spawn_blocking(move || engine::compute(&space, store.as_ref(), &it))
        .await
        .map_err(|e| format!("the simulation failed: {e}"))??;

    // 3. the sentences
    let (answer, source) = write_answer(model, question, &computed.result, &mut notes).await;
    Ok(AskResponse {
        intent,
        inputs_used: computed.inputs_used,
        result: computed.result,
        answer,
        source,
        intent_source,
        notes,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

async fn write_answer(
    model: Option<&dyn TextModel>,
    question: &str,
    result: &Value,
    notes: &mut Vec<String>,
) -> (String, String) {
    // nothing for HY4 to say when the question is not one we can simulate
    if let Some(m) = model.filter(|_| result["supported"] != false) {
        let user = format!("Question: {question}\nRESULT:\n{result}\n");
        match m.complete(answer::ANSWER_PROMPT, &user).await {
            Ok(text) => {
                let text = text.trim().to_string();
                if !answer::looks_like_prose(&text) {
                    notes.push("HY4's answer was not plain sentences, so the built-in sentence was used.".into());
                } else if !answer::is_grounded(&text, result) {
                    notes.push(
                        "HY4's answer quoted a number that is not in the result, so the built-in sentence was used."
                            .into(),
                    );
                } else {
                    return (text, m.name().to_string());
                }
            }
            Err(e) => notes.push(format!(
                "HY4 could not write the answer ({e}); the built-in sentence was used."
            )),
        }
    }
    (answer::template(result), "template".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::DaySummary;
    use std::sync::Mutex;

    /// Replies in order, then fails; remembers what it was asked.
    struct Fake {
        replies: Mutex<Vec<Result<String, String>>>,
        asked: Mutex<Vec<String>>,
    }
    impl Fake {
        fn new(replies: Vec<Result<&str, &str>>) -> Fake {
            Fake {
                replies: Mutex::new(
                    replies
                        .into_iter()
                        .rev()
                        .map(|r| r.map(str::to_string).map_err(str::to_string))
                        .collect(),
                ),
                asked: Mutex::new(vec![]),
            }
        }
    }
    impl TextModel for Fake {
        fn name(&self) -> &str {
            "fake"
        }
        fn complete<'a>(&'a self, _system: &'a str, user: &'a str) -> BoxFut<'a, Result<String, String>> {
            self.asked.lock().unwrap().push(user.to_string());
            let r = self
                .replies
                .lock()
                .unwrap()
                .pop()
                .unwrap_or(Err("no more replies".into()));
            Box::pin(async move { r })
        }
    }

    fn store(name: &str) -> (HistoryStore, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("flowline-askmod-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = HistoryStore::new(&dir);
        for date in ["2026-12-02", "2026-12-09"] {
            let a = vec![30u32, 40, 70, 90, 60, 40];
            store
                .write(&DaySummary {
                    site: "demo-concourse".into(),
                    date: date.into(),
                    weekday: weekday_of(date).unwrap().into(),
                    synthetic: true,
                    source: "generated".into(),
                    seed: Some(1),
                    start: "09:00".into(),
                    window_min: 15,
                    arrivals: a.iter().sum(),
                    served: a.iter().sum(),
                    arrivals_per_15: a.clone(),
                    wait_mean_s: 20.0,
                    wait_p90_s: 40.0,
                    peak_queue: 3,
                    peak_at: "09:45".into(),
                    walkway_blocked_min: 0.0,
                    service_mean_s: 10.0,
                    staffing_per_15: vec![1; a.len()],
                })
                .unwrap();
        }
        (store, dir)
    }

    const Q: &str = "I expect 500 people today. How many checkouts should I open to keep the wait under 3 minutes?";

    fn input<'a>(q: &'a str, sp: &'a Space, st: &'a HistoryStore) -> AskInput<'a> {
        AskInput {
            question: q,
            space: sp,
            store: Some(st),
            today: "2026-12-09",
        }
    }

    #[tokio::test]
    async fn same_question_twice_gives_identical_result_json() {
        let (st, dir) = store("same");
        let sp = Space::demo_concourse();
        let a = ask(None, input(Q, &sp, &st)).await.unwrap();
        let b = ask(None, input(Q, &sp, &st)).await.unwrap();
        assert_eq!(a.result, b.result, "same question + same data = same result");
        assert_eq!(a.inputs_used, b.inputs_used);
        assert_eq!(a.answer, b.answer);
        assert_eq!((a.source.as_str(), a.intent_source.as_str()), ("template", "fallback"));
        assert_eq!(a.intent.expected_people, Some(500));
        assert_eq!(a.intent.weekday.as_deref(), Some("wed"));
        assert_eq!(a.result["expected_people"], 500);
        assert_eq!(a.result["basis"]["days_used"], 2);
        assert_eq!(a.result["basis"]["synthetic"], true);
        assert_eq!(a.inputs_used["days_used"], 2);
        let rows = a.result["staffing"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "the concourse has two staffed checkouts");
        assert!(rows[0]["avg_wait_s"].as_f64().unwrap() >= rows[1]["avg_wait_s"].as_f64().unwrap());
        assert!(answer::is_grounded(&a.answer, &a.result), "{}", a.answer);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn hy4_intent_and_a_grounded_answer_are_used() {
        let (st, dir) = store("hy4");
        let sp = Space::demo_concourse();
        // first call: the intent; second: a sentence quoting only result numbers (found by probing)
        let probe = ask(None, input(Q, &sp, &st)).await.unwrap();
        let people = probe.result["expected_people"].as_u64().unwrap();
        let good = format!("Plan for about {people} people. This comes from simulation.");
        let m = Fake::new(vec![
            Ok(r#"{"kind":"staffing","expected_people":500,"weekday":"wed","target_wait_min":3}"#),
            Ok(good.as_str()),
        ]);
        let r = ask(Some(&m), input(Q, &sp, &st)).await.unwrap();
        assert_eq!((r.intent_source.as_str(), r.source.as_str()), ("fake", "fake"));
        assert_eq!(r.answer, good);
        assert_eq!(r.result, probe.result, "the model never changes the numbers");
        let asked = m.asked.lock().unwrap();
        assert!(asked[0].contains("Today is 2026-12-09 (wed)") && asked[0].contains("I expect 500 people"));
        assert!(asked[1].contains("RESULT") && asked[1].contains("\"expected_people\":500"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_invented_number_is_rejected_and_the_template_used() {
        let (st, dir) = store("liar");
        let sp = Space::demo_concourse();
        let m = Fake::new(vec![
            Ok(r#"{"kind":"staffing","expected_people":500,"weekday":"wed"}"#),
            Ok("Open 7 checkouts and expect a 41 minute wait."),
        ]);
        let r = ask(Some(&m), input(Q, &sp, &st)).await.unwrap();
        assert_eq!(r.source, "template");
        assert_eq!(r.intent_source, "fake");
        assert!(r.notes.iter().any(|n| n.contains("not in the result")), "{:?}", r.notes);
        assert!(answer::is_grounded(&r.answer, &r.result), "{}", r.answer);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn bad_intent_and_model_failures_fall_back_without_losing_the_answer() {
        let (st, dir) = store("fail");
        let sp = Space::demo_concourse();
        let m = Fake::new(vec![Ok("sure, here you go!"), Err("timed out")]);
        let r = ask(Some(&m), input(Q, &sp, &st)).await.unwrap();
        assert_eq!((r.intent_source.as_str(), r.source.as_str()), ("fallback", "template"));
        assert_eq!(r.intent.expected_people, Some(500));
        assert_eq!(r.notes.len(), 2, "{:?}", r.notes);
        // a model that returns JSON for the answer is not prose either
        let m = Fake::new(vec![Err("down"), Ok("{\"answer\": 500}")]);
        let r = ask(Some(&m), input(Q, &sp, &st)).await.unwrap();
        assert_eq!(r.source, "template");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn unsupported_and_empty_questions_are_handled_plainly() {
        let (st, dir) = store("odd");
        let sp = Space::demo_concourse();
        assert!(ask(None, input("   ", &sp, &st)).await.is_err());
        let r = ask(None, input("Would two kiosks help?", &sp, &st)).await.unwrap();
        assert_eq!(r.result["supported"], false);
        assert!(r.answer.contains("kiosks"), "{}", r.answer);
        // HY4 is not asked to write about something we did not simulate
        let m = Fake::new(vec![Ok(r#"{"kind":"kiosks"}"#)]);
        let r = ask(Some(&m), input("Would two kiosks help?", &sp, &st)).await.unwrap();
        assert_eq!(r.source, "template");
        assert_eq!(m.asked.lock().unwrap().len(), 1);
        // no history: assumed flat day, said so
        let none = HistoryStore::new(dir.join("empty"));
        let r = ask(None, input("how busy will it be, 300 people", &sp, &none))
            .await
            .unwrap();
        assert_eq!(r.result["basis"]["source"], "assumed");
        assert!(r.answer.contains("assumed"), "{}", r.answer);
        let _ = std::fs::remove_dir_all(dir);
    }
}
