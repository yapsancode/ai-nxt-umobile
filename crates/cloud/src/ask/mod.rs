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

pub mod advise;
mod answer;
mod capacity;
mod engine;
mod intent;

pub use intent::Intent;

use crate::ai;
use crate::history::{HistoryStore, weekday_of};
use crate::settings::{AiConfig, Engine};
use serde_json::Value;
use space::Space;
use std::future::Future;
use std::pin::Pin;
use std::time::Instant;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One text answer from a model. `Err` is a short sentence, safe to show.
pub trait TextModel: Send + Sync {
    /// The source label shown with an answer (`hy4`).
    fn name(&self) -> &str;
    fn complete<'a>(&'a self, system: &'a str, user: &'a str) -> BoxFut<'a, Result<String, String>>;
}

/// The configured model: the OpenAI-compatible API (own key) or the WorkBuddy CLI.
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
            Engine::Cli => "cli",
            _ => "hy4",
        }
    }

    fn complete<'a>(&'a self, system: &'a str, user: &'a str) -> BoxFut<'a, Result<String, String>> {
        Box::pin(
            async move { ai::complete(&self.client, &self.cfg, system, user, ai::Opts::fast(500, false, None)).await },
        )
    }
}

/// What the answer needs besides the question.
pub struct AskInput<'a> {
    pub question: &'a str,
    pub space: &'a Space,
    pub store: Option<&'a HistoryStore>,
    /// Today's date (`YYYY-MM-DD`), for "today" and "tomorrow".
    pub today: &'a str,
    /// A frozen copy of the live floor, for "what should I do now?" (`None` = nothing to look at).
    pub live: Option<&'a sim::Sim>,
}

/// The response of `POST /api/ask` (contract `AskResponse`).
#[derive(Debug, serde::Serialize)]
pub struct AskResponse {
    pub intent: Intent,
    pub inputs_used: Value,
    pub result: Value,
    pub answer: String,
    /// Who wrote the answer: `hy4` (API), `cli` (WorkBuddy CLI) or `template`.
    pub source: String,
    /// Who read the question: `hy4` (the configured model) or `fallback` (keyword parser).
    pub intent_source: String,
    /// Why a fallback was used, if one was.
    pub notes: Vec<String>,
    pub latency_ms: u64,
    /// A control plan for the live floor, for `advise` questions the simulator found a better way for.
    /// The supervisor decides; nothing is applied by asking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<advise::Proposal>,
    /// The numbers of a `capacity` answer, all from the simulator.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity: Option<capacity::CapacityOut>,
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
    // "what should I do about the crowd?" is read by keywords: no model call is spent before the
    // deadline-bound sentence, and the simulator decides the plan either way
    let keywords = intent::fallback(question, inp.today);
    let (intent, intent_source) = match model {
        _ if matches!(keywords.kind, intent::Kind::Advise | intent::Kind::Capacity) => {
            (keywords, "fallback".to_string())
        }
        Some(m) => {
            let today = weekday_of(inp.today).unwrap_or("mon");
            let user = format!("Today is {} ({today}).\nQuestion: {question}", inp.today);
            match m.complete(intent::INTENT_PROMPT, &user).await {
                Ok(text) => match intent::from_model_text(&text) {
                    Some(i) => (i, m.name().to_string()),
                    None => {
                        notes.push("The AI's reading of the question was not valid, so keywords were used.".into());
                        (intent::fallback(question, inp.today), "fallback".into())
                    }
                },
                Err(e) => {
                    notes.push(format!("The AI could not read the question ({e}); keywords were used."));
                    (intent::fallback(question, inp.today), "fallback".into())
                }
            }
        }
        None => (intent::fallback(question, inp.today), "fallback".into()),
    };

    if intent.kind == intent::Kind::Advise {
        return advise_answer(model, question, inp.live, intent, intent_source, notes, started).await;
    }

    if intent.kind == intent::Kind::Capacity {
        return capacity_answer(model, question, &inp, intent, intent_source, notes, started).await;
    }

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
        proposal: None,
        capacity: None,
    })
}

/// "How many customers can I handle?": the simulator finds the safe rate for the live floor's set-up
/// (an empty floor, same lanes, line and passers); the model (API only, 4 s) words the result.
async fn capacity_answer(
    model: Option<&dyn TextModel>,
    question: &str,
    inp: &AskInput<'_>,
    intent: Intent,
    intent_source: String,
    mut notes: Vec<String>,
    started: Instant,
) -> Result<AskResponse, String> {
    // with no live floor, the site's own starting set-up is the floor
    let from_live = inp.live.is_some();
    let floor = match inp.live {
        Some(l) => l.clone(),
        None => sim::Sim::new(inp.space.clone(), sim::Controls::for_space(inp.space)),
    };
    let c = tokio::task::spawn_blocking(move || sim::plan::capacity(&floor, capacity::MINUTES))
        .await
        .map_err(|e| format!("the simulation failed: {e}"))??;
    let done = capacity::build(&c, from_live);
    let (answer, source) = advise::sentence_with(
        capacity::CAPACITY_PROMPT,
        capacity::template,
        model,
        question,
        &done.result,
        capacity::MODEL_DEADLINE,
        &mut notes,
    )
    .await;
    Ok(AskResponse {
        intent,
        inputs_used: done.inputs_used,
        result: done.result,
        answer,
        source,
        intent_source,
        notes,
        latency_ms: started.elapsed().as_millis() as u64,
        proposal: None,
        capacity: Some(done.capacity),
    })
}

/// "What should I do?": the simulator searches the control plans on a copy of the live floor; the
/// model (API only, 4 s) words the result; the proposal never waits on the model.
async fn advise_answer(
    model: Option<&dyn TextModel>,
    question: &str,
    live: Option<&sim::Sim>,
    intent: Intent,
    intent_source: String,
    mut notes: Vec<String>,
    started: Instant,
) -> Result<AskResponse, String> {
    let advised = match live {
        Some(l) => {
            let l = l.clone();
            let seed = l.controls().seed;
            let a = tokio::task::spawn_blocking(move || sim::plan::advise(&l, advise::MINUTES))
                .await
                .map_err(|e| format!("the simulation failed: {e}"))??;
            advise::build(&a, seed)
        }
        None => advise::no_floor(),
    };
    let (answer, source) = advise::sentence(model, question, &advised.result, advise::MODEL_DEADLINE, &mut notes).await;
    Ok(AskResponse {
        intent,
        inputs_used: advised.inputs_used,
        result: advised.result,
        answer,
        source,
        intent_source,
        notes,
        latency_ms: started.elapsed().as_millis() as u64,
        proposal: advised.proposal,
        capacity: None,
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
                    notes.push("The AI's answer was not plain sentences, so the built-in sentence was used.".into());
                } else if !answer::is_grounded(&text, result) {
                    notes.push(
                        "The AI's answer quoted a number that is not in the result, so the built-in sentence was used."
                            .into(),
                    );
                } else {
                    return (text, m.name().to_string());
                }
            }
            Err(e) => notes.push(format!(
                "The AI could not write the answer ({e}); the built-in sentence was used."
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
            live: None,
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

    // ------------------------------------------------------------ advise (what should I do now?)

    use sim::plan::{From as PlanFrom, PlanRequest, Situation, try_plan};
    use sim::{Controls, DT, LineMode, Preset, Sim};

    fn floor_of(id: &str, preset: Option<Preset>, secs: f64) -> Sim {
        let space = Space::by_id(id).unwrap();
        let mut s = Sim::new(space.clone(), Controls::for_space(&space));
        s.heat_enabled = false;
        if let Some(p) = preset {
            s.apply_preset(p);
        }
        for _ in 0..(secs / DT) as usize {
            s.step(DT);
        }
        s
    }

    fn quiet_floor() -> Sim {
        let space = Space::demo_concourse();
        let c = Controls {
            checkout_per_min: 2.0,
            passers_per_min: 4.0,
            tills: 2,
            lane2: true,
            seed: 7,
            ..Controls::for_space(&space)
        };
        let mut s = Sim::new(space, c);
        s.heat_enabled = false;
        for _ in 0..(540.0 / DT) as usize {
            s.step(DT);
        }
        s
    }

    fn advice_input<'a>(q: &'a str, sp: &'a Space, live: &'a Sim) -> AskInput<'a> {
        AskInput {
            question: q,
            space: sp,
            store: None,
            today: "2026-12-09",
            live: Some(live),
        }
    }

    const BUSY_Q: &str = "How do we reduce the crowd?";

    /// The proposal's plan as the panel request Simulate sends.
    fn request_of(p: &advise::Proposal) -> PlanRequest {
        let line = p
            .changes
            .iter()
            .find(|c| c.control == "line")
            .map(|c| match c.value.as_str() {
                Some("folded") => LineMode::Folded,
                Some("into_aisle") => LineMode::IntoAisle,
                Some("shared") => LineMode::Shared,
                _ => LineMode::Normal,
            });
        PlanRequest {
            from: PlanFrom::Live,
            situation: Situation::AsNow,
            minutes: p.minutes,
            checkouts: Some(
                p.changes
                    .iter()
                    .filter(|c| c.control == "lanes")
                    .map(|c| sim::plan::CheckoutPlan {
                        id: c.lane.clone().unwrap(),
                        open: c.value == "open",
                        service_s: None,
                        at_s: Some(0.0),
                    })
                    .collect(),
            ),
            line: Some(line.unwrap_or(LineMode::Normal)),
            line_at_s: Some(0.0),
            ..PlanRequest::default()
        }
    }

    #[tokio::test]
    async fn a_busy_floor_gets_a_proposal_that_matches_a_direct_plan_run() {
        let live = floor_of("demo-concourse", Some(Preset::Spot), 150.0);
        let sp = live.space.clone();
        let a = ask(None, advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        assert_eq!(a.intent.kind, intent::Kind::Advise);
        assert_eq!((a.source.as_str(), a.intent_source.as_str()), ("template", "fallback"));
        let p = a.proposal.as_ref().expect("a proposal on a busy floor");
        assert!(p.after.blocked_s < p.before.blocked_s, "{p:?}");
        assert_eq!(p.minutes, 15.0);
        assert!(p.changes.iter().any(|c| c.control == "lanes"), "{p:?}");
        let direct = try_plan(&live.space, Some(&live), &request_of(p)).unwrap();
        assert_eq!(p.before.blocked_s, (direct.baseline.summary.blocked_min * 60.0).round());
        assert_eq!(p.after.blocked_s, (direct.suggested.summary.blocked_min * 60.0).round());
        assert_eq!(p.before.avg_wait_s, direct.baseline.summary.avg_wait_s);
        assert_eq!(p.after.avg_wait_s, direct.suggested.summary.avg_wait_s);
        assert_eq!(p.after.peak_queue, direct.suggested.summary.peak_queue);
        // the sentence is grounded in the result and names the move and the trade-off
        assert!(answer::is_grounded(&a.answer, &a.result), "{}", a.answer);
        assert!(a.answer.starts_with("Open Checkout 2"), "{}", a.answer);
        assert!(a.answer.contains("It needs one more person."), "{}", a.answer);
        assert!(a.answer.contains("instead of"), "{}", a.answer);
        // the line limit is the layout's own number, and it is in the result
        let limit = p
            .changes
            .iter()
            .find(|c| c.control == "line_limit")
            .map(|c| c.value.as_u64().unwrap());
        assert_eq!(a.result["line_limit"].as_u64(), limit);
    }

    #[tokio::test]
    async fn a_calm_floor_with_two_lanes_proposes_closing_one() {
        let live = quiet_floor();
        let sp = live.space.clone();
        let a = ask(None, advice_input("We are quiet. What can we do?", &sp, &live))
            .await
            .unwrap();
        let p = a.proposal.as_ref().expect("close a lane");
        let lanes: Vec<_> = p.changes.iter().filter(|c| c.control == "lanes").collect();
        assert_eq!(lanes.len(), 1);
        assert_eq!(lanes[0].value, "closed");
        assert_eq!((p.before.staff, p.after.staff), (2, 1));
        assert!(a.answer.starts_with("Close "), "{}", a.answer);
        assert!(a.answer.contains("It frees one person"), "{}", a.answer);
    }

    #[tokio::test]
    async fn when_nothing_beats_doing_nothing_it_says_so_with_no_proposal() {
        // one lane, nobody around: no move helps and the last lane is never closed
        let space = Space::demo_concourse();
        let mut live = Sim::new(
            space.clone(),
            Controls {
                checkout_per_min: 0.5,
                passers_per_min: 2.0,
                seed: 3,
                ..Controls::for_space(&space)
            },
        );
        live.heat_enabled = false;
        for _ in 0..(300.0 / DT) as usize {
            live.step(DT);
        }
        let sp = live.space.clone();
        let a = ask(None, advice_input("what should I do now?", &sp, &live))
            .await
            .unwrap();
        assert!(a.proposal.is_none());
        assert!(a.answer.starts_with("Nothing to change right now:"), "{}", a.answer);
        assert!(answer::is_grounded(&a.answer, &a.result), "{}", a.answer);
        let v = serde_json::to_value(&a).unwrap();
        assert!(v.get("proposal").is_none(), "no proposal key when there is none");
    }

    #[tokio::test]
    async fn the_model_words_it_but_an_invented_number_is_replaced_by_the_template() {
        let live = floor_of("demo-concourse", Some(Preset::Spot), 150.0);
        let sp = live.space.clone();
        let none = ask(None, advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        let words = &none.result["words"];
        let good = format!(
            "Open Checkout 2 and fold the line. Over the next {} minutes the walkway would be blocked for about {} instead of {}. It needs one more person.",
            none.result["minutes"],
            words["walkway_after"].as_str().unwrap(),
            words["walkway_before"].as_str().unwrap()
        );
        let m = Fake::new(vec![Ok(good.as_str())]);
        let r = ask(Some(&m), advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        assert_eq!((r.source.as_str(), r.intent_source.as_str()), ("fake", "fallback"));
        assert_eq!(r.answer, good);
        assert_eq!(
            m.asked.lock().unwrap().len(),
            1,
            "keywords read the question, the model words the answer"
        );
        // a number that is not in the result: the template, same proposal
        let m = Fake::new(vec![Ok("Open 9 checkouts and the wait drops to 41 minutes.")]);
        let bad = ask(Some(&m), advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        assert_eq!(bad.source, "template");
        assert!(
            bad.notes.iter().any(|n| n.contains("not in the result")),
            "{:?}",
            bad.notes
        );
        assert_eq!(bad.answer, none.answer);
        // no model at all: the same proposal, byte for byte
        assert_eq!(
            serde_json::to_value(&bad.proposal).unwrap(),
            serde_json::to_value(&none.proposal).unwrap()
        );
        assert_eq!(bad.result, none.result);
    }

    struct Slow;
    impl TextModel for Slow {
        fn name(&self) -> &str {
            "slow"
        }
        fn complete<'a>(&'a self, _s: &'a str, _u: &'a str) -> BoxFut<'a, Result<String, String>> {
            Box::pin(async {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                Ok("too late".to_string())
            })
        }
    }

    #[tokio::test]
    async fn a_slow_model_and_the_cli_engine_get_the_built_in_sentence() {
        let result = serde_json::json!({"kind": "advise", "supported": true, "minutes": 15, "decision": "nothing",
            "note": "The walkway stays clear and the average wait is about 5 s.", "words": {}});
        let mut notes = vec![];
        let t = std::time::Instant::now();
        let (text, src) = advise::sentence(
            Some(&Slow),
            "what now",
            &result,
            std::time::Duration::from_millis(100),
            &mut notes,
        )
        .await;
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(src, "template");
        assert!(text.starts_with("Nothing to change right now:"), "{text}");
        assert!(notes[0].contains("did not answer"), "{notes:?}");
        // the CLI engine is never asked
        struct Cli;
        impl TextModel for Cli {
            fn name(&self) -> &str {
                "cli"
            }
            fn complete<'a>(&'a self, _s: &'a str, _u: &'a str) -> BoxFut<'a, Result<String, String>> {
                panic!("the CLI is too slow for a chat turn")
            }
        }
        let mut notes = vec![];
        let (_, src) = advise::sentence(Some(&Cli), "x", &result, advise::MODEL_DEADLINE, &mut notes).await;
        assert_eq!(src, "template");
        assert!(notes[0].contains("CLI"), "{notes:?}");
    }

    #[tokio::test]
    async fn another_venue_words_the_move_in_its_own_word() {
        let live = floor_of("event-entry", Some(Preset::Spot), 150.0);
        let sp = live.space.clone();
        let a = ask(None, advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        let p = a.proposal.as_ref().expect("a proposal on a busy event entry");
        let lane = p.changes.iter().find(|c| c.control == "lanes");
        if let Some(c) = lane {
            assert!(c.label.contains("Gate"), "{c:?}");
            assert!(c.from.contains("gate"), "{c:?}");
            assert!(a.answer.contains("Gate"), "{}", a.answer);
        }
        assert_eq!(a.result["site"]["lane_noun"], "gate");
    }

    // ------------------------------------------------------------ capacity (how many can we handle?)

    const CAP_Q: &str = "how many customers can we handle before the walkway blocks?";

    #[tokio::test]
    async fn capacity_is_answered_from_the_simulator_for_the_set_up_now() {
        let live = floor_of("demo-concourse", None, 30.0);
        let sp = live.space.clone();
        let a = ask(None, advice_input(CAP_Q, &sp, &live)).await.unwrap();
        assert_eq!(a.intent.kind, intent::Kind::Capacity);
        assert_eq!((a.source.as_str(), a.intent_source.as_str()), ("template", "fallback"));
        assert!(a.proposal.is_none() && a.result["kind"] == "capacity");
        let c = a.capacity.as_ref().expect("the numbers");
        assert_eq!((c.lanes_open, c.minutes, c.seed), (1, 15, live.controls().seed));
        assert!(
            c.safe_per_min >= 1 && f64::from(c.safe_per_min) <= c.service_per_min + 2.0,
            "{c:?}"
        );
        assert_eq!(
            c.service_per_min,
            (live.nominal_capacity_per_min() * 10.0).round() / 10.0
        );
        assert_eq!(a.result["capacity"]["safe_per_min"], c.safe_per_min);
        // the same numbers as direct panel runs: clear at the safe rate, failing three above it
        let at = sim::plan::capacity_run(&live, f64::from(c.safe_per_min), 15.0, false).unwrap();
        assert!(at.blocked_min < 0.05 && at.peak_queue <= c.people_in_line, "{at:?}");
        let over = sim::plan::capacity_run(&live, f64::from(c.safe_per_min + 3), 15.0, false).unwrap();
        assert!(
            over.blocked_min >= 0.05 || over.peak_queue > c.people_in_line,
            "{over:?}"
        );
        // one more lane takes more, and the sentence says so with numbers from the result
        let more = c.safe_per_min_one_more.expect("a second lane to open");
        assert!(more > c.safe_per_min, "{c:?}");
        assert_eq!(c.one_more_label.as_deref(), Some("Checkout 2"));
        assert!(
            a.answer.contains("Opening Checkout 2 raises that to about"),
            "{}",
            a.answer
        );
        assert!(answer::is_grounded(&a.answer, &a.result), "{}", a.answer);
        assert!(
            a.answer.contains("Tested over 15 minutes on the simulated floor."),
            "{}",
            a.answer
        );
        // same floor, same answer
        let b = ask(None, advice_input(CAP_Q, &sp, &live)).await.unwrap();
        assert_eq!((a.result.clone(), a.answer.clone()), (b.result, b.answer));
        // the live floor is only copied
        assert_eq!(live.lanes_open(), 1);
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["capacity"]["safe_per_min"], c.safe_per_min);
    }

    #[tokio::test]
    async fn capacity_in_another_venue_says_gate_and_the_crowd_now_does_not_change_it() {
        let live = floor_of("event-entry", None, 30.0);
        let sp = live.space.clone();
        let a = ask(
            None,
            advice_input(
                "how many people can we handle before the line reaches the walkway",
                &sp,
                &live,
            ),
        )
        .await
        .unwrap();
        assert_eq!(a.intent.kind, intent::Kind::Capacity);
        assert_eq!(a.result["site"]["lane_noun"], "gate");
        assert!(a.answer.contains("gate"), "{}", a.answer);
        assert!(!a.answer.to_lowercase().contains("checkout"), "{}", a.answer);
        // a busy floor of the same set-up gives the same safe rate (the answer is about the set-up)
        let busy = floor_of("demo-concourse", Some(Preset::Spot), 150.0);
        let calm = floor_of("demo-concourse", None, 30.0);
        let (b, c) = (
            ask(None, advice_input(CAP_Q, &busy.space.clone(), &busy))
                .await
                .unwrap(),
            ask(None, advice_input(CAP_Q, &calm.space.clone(), &calm))
                .await
                .unwrap(),
        );
        assert!(b.capacity.as_ref().unwrap().now_per_min >= c.capacity.as_ref().unwrap().now_per_min);
        assert!(b.capacity.unwrap().safe_per_min >= 1);
    }

    #[tokio::test]
    async fn the_model_words_a_capacity_answer_but_an_invented_number_falls_back() {
        let live = floor_of("demo-concourse", None, 30.0);
        let sp = live.space.clone();
        let none = ask(None, advice_input(CAP_Q, &sp, &live)).await.unwrap();
        let c = none.capacity.as_ref().unwrap();
        // keywords read the question; the model is asked once, to word the answer
        let good = format!(
            "About {} customers a minute is the most the line can take before it reaches the walkway, and it holds {} people. Tested over {} minutes on the simulated floor.",
            c.safe_per_min, c.people_in_line, c.minutes
        );
        let m = Fake::new(vec![Ok(good.as_str())]);
        let r = ask(Some(&m), advice_input(CAP_Q, &sp, &live)).await.unwrap();
        assert_eq!((r.source.as_str(), r.intent_source.as_str()), ("fake", "fallback"));
        assert_eq!(r.answer, good);
        assert_eq!(m.asked.lock().unwrap().len(), 1);
        assert_eq!(r.result, none.result, "the model never changes the numbers");
        // a number the simulator did not produce: the template, same numbers
        let m = Fake::new(vec![Ok("You can take 97 customers a minute.")]);
        let bad = ask(Some(&m), advice_input(CAP_Q, &sp, &live)).await.unwrap();
        assert_eq!(bad.source, "template");
        assert!(
            bad.notes.iter().any(|n| n.contains("not in the result")),
            "{:?}",
            bad.notes
        );
        assert_eq!(bad.answer, none.answer);
        // a model that names the kind for a question the keywords miss still gets the same answer
        let m = Fake::new(vec![
            Ok(r#"{"kind":"capacity"}"#),
            Ok("not used because it is not grounded: 97"),
        ]);
        let r = ask(Some(&m), advice_input("tell me about the headroom", &sp, &live))
            .await
            .unwrap();
        assert_eq!(
            (r.intent.kind, r.intent_source.as_str()),
            (intent::Kind::Capacity, "fake")
        );
        assert_eq!(r.result, none.result);
        assert_eq!(r.answer, none.answer);
    }

    #[tokio::test]
    async fn capacity_with_no_live_floor_uses_the_sites_own_set_up() {
        let (st, dir) = store("capnolive");
        let sp = Space::demo_concourse();
        let a = ask(None, input(CAP_Q, &sp, &st)).await.unwrap();
        assert_eq!(a.intent.kind, intent::Kind::Capacity);
        assert!(a.capacity.unwrap().safe_per_min >= 1);
        assert_eq!(a.inputs_used["from"], "the site's starting set-up");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn forecast_and_advise_questions_keep_their_own_answers() {
        let live = floor_of("demo-concourse", Some(Preset::Spot), 150.0);
        let sp = live.space.clone();
        let a = ask(None, advice_input("how do i clear up the crowd", &sp, &live))
            .await
            .unwrap();
        assert_eq!(a.intent.kind, intent::Kind::Advise);
        assert!(a.capacity.is_none());
        let v = serde_json::to_value(&a).unwrap();
        assert!(
            v.get("capacity").is_none(),
            "no capacity key unless it is a capacity answer"
        );
        let (st, dir) = store("keepkinds");
        let f = ask(None, input("how busy will the crowd be tomorrow?", &sp, &st))
            .await
            .unwrap();
        assert_eq!(f.intent.kind, intent::Kind::ExpectedCrowd);
        let _ = std::fs::remove_dir_all(dir);
    }

    // ------------------------------------------------------------ advise: escalate until it finds a way

    /// A floor left to fill at a rate the lanes cannot carry (seed fixed): a big backlog.
    fn heavy_floor(id: &str) -> Sim {
        let space = Space::by_id(id).unwrap();
        let c = Controls {
            checkout_per_min: 27.0,
            seed: 5,
            ..Controls::for_space(&space)
        };
        let mut s = Sim::new(space, c);
        s.heat_enabled = false;
        for _ in 0..(1800.0 / DT) as usize {
            s.step(DT);
        }
        s
    }

    #[tokio::test]
    async fn a_jammed_floor_gets_a_way_out_and_a_next_step() {
        let live = heavy_floor("demo-concourse");
        let sp = live.space.clone();
        let a = ask(None, advice_input("how do i clear up the crowd", &sp, &live))
            .await
            .unwrap();
        assert_eq!(a.intent.kind, intent::Kind::Advise);
        let p = a.proposal.as_ref().expect("a jammed floor always gets a plan");
        assert!(!a.answer.starts_with("Nothing to change"), "{}", a.answer);
        assert!(
            p.clears && p.after.clears_at.is_some() && p.after.blocked_s < p.before.blocked_s,
            "{p:?}"
        );
        assert!((3..=4).contains(&p.tier) && p.tried >= 8, "{p:?}");
        // the hold is in the plan as a row, the people asked back come from the run
        let hold = p.changes.iter().find(|c| c.control == "line_hold").expect("a hold row");
        assert!(hold.to.starts_with("hold at about "), "{hold:?}");
        assert!(
            p.changes.iter().all(|c| c.control != "line_limit"),
            "the hold replaces the guidance row"
        );
        assert!(p.after.asked_back > 0 && p.before.asked_back == 0, "{p:?}");
        assert_eq!(a.result["hold"]["asked_back"], p.after.asked_back);
        // what comes next: at most two steps, in plain words
        assert!(!p.next.is_empty() && p.next.len() <= 2, "{:?}", p.next);
        assert!(p.next.iter().all(|n| !n.trigger.is_empty() && !n.action.is_empty()));
        assert!(a.answer.contains("Next: "), "{}", a.answer);
        assert!(a.answer.contains("would be asked to come back later"), "{}", a.answer);
        assert!(!a.answer.to_lowercase().contains("balk"), "{}", a.answer);
        // every number in the sentence is in the result
        assert!(answer::is_grounded(&a.answer, &a.result), "{}", a.answer);
        // the same floor, the same plan
        let b = ask(None, advice_input("how do i clear up the crowd", &sp, &live))
            .await
            .unwrap();
        assert_eq!(
            serde_json::to_value(&a.proposal).unwrap(),
            serde_json::to_value(&b.proposal).unwrap()
        );
        assert_eq!(a.answer, b.answer);
        let v = serde_json::to_value(&a).unwrap();
        assert!(v["proposal"]["next"].is_array() && v["proposal"]["after"].get("clears_at").is_some());
    }

    #[tokio::test]
    async fn the_next_step_closes_the_extra_lane_when_one_was_opened() {
        let live = floor_of("demo-concourse", Some(Preset::Spot), 150.0);
        let sp = live.space.clone();
        let a = ask(None, advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        let p = a.proposal.as_ref().unwrap();
        assert!(
            p.changes.iter().any(|c| c.control == "lanes" && c.value == "open"),
            "{p:?}"
        );
        let n = p
            .next
            .iter()
            .find(|n| n.action.starts_with("close Checkout 2"))
            .expect("close it again");
        assert!(n.trigger.starts_with("when the line is back to about"), "{n:?}");
        assert!(n.action.ends_with("free the cashier"), "{n:?}");
        assert!(
            a.answer.contains("Next: ") && a.answer.contains("close Checkout 2"),
            "{}",
            a.answer
        );
        assert!(answer::is_grounded(&a.answer, &a.result), "{}", a.answer);
    }

    #[tokio::test]
    async fn closing_time_is_mentioned_only_when_it_is_near() {
        let mut live = floor_of("demo-concourse", Some(Preset::Spot), 150.0);
        let sp = live.space.clone();
        let plain = ask(None, advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        assert!(!plain.answer.contains("To finish by"), "{}", plain.answer);
        let now = space::parse_clock(&sim::clock_of(live.t())).unwrap();
        let at = |m: f64| {
            format!(
                "{:02}:{:02}",
                ((now + m * 60.0) / 3600.0) as u32,
                ((now + m * 60.0) / 60.0) as u32 % 60
            )
        };
        live.set_hours(Some(space::Hours::new("09:00", None, &at(45.0))));
        let near = ask(None, advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        assert!(
            near.answer.contains(&format!(
                "To finish by {}, stop new customers joining at about ",
                at(45.0)
            )),
            "{}",
            near.answer
        );
        assert!(answer::is_grounded(&near.answer, &near.result), "{}", near.answer);
        live.set_hours(Some(space::Hours::new("09:00", None, &at(240.0))));
        let far = ask(None, advice_input(BUSY_Q, &sp, &live)).await.unwrap();
        assert!(!far.answer.contains("To finish by"), "{}", far.answer);
    }

    #[tokio::test]
    async fn another_venue_gets_its_own_words_in_the_way_out_and_the_next_step() {
        let live = heavy_floor("event-entry");
        let sp = live.space.clone();
        let a = ask(None, advice_input("how do i clear up the crowd", &sp, &live))
            .await
            .unwrap();
        let text = a.answer.to_lowercase();
        assert!(a.proposal.is_some(), "{}", a.answer);
        assert!(
            !text.contains("checkout") && !text.contains("cashier") && !text.contains("balk"),
            "{}",
            a.answer
        );
        assert!(
            !a.answer.contains("customers"),
            "a gate talks about people: {}",
            a.answer
        );
        if let Some(c) = a.proposal.unwrap().changes.iter().find(|c| c.control == "lanes") {
            assert!(c.label.contains("Gate"), "{c:?}");
        }
        assert!(answer::is_grounded(&a.answer, &a.result), "{}", a.answer);
    }

    #[test]
    fn a_plan_that_does_not_clear_says_it_gets_closest() {
        let r = serde_json::json!({
            "kind": "advise", "supported": true, "minutes": 30, "decision": "change", "clears": false, "clears_at": null,
            "move": "Open Checkout 2 and hold the line at about 5 people", "line_limit": null,
            "hold": { "people": 5, "asked_back": 41 }, "cutoff": null,
            "walkway": { "before_s": 1800.0, "after_s": 1500.0, "after_min": 25 },
            "wait": { "before_s": 100.0, "after_s": 100.0 },
            "words": { "walkway_before": "30 min", "walkway_after": "25 min", "wait_before": "2 min", "wait_after": "2 min" },
            "staff": { "before": 1, "after": 2, "extra": 1, "freed": 0 },
            "next": [], "closing": null,
        });
        let t = advise::template(&r);
        assert!(t.contains("This gets closest: Over the next 30 minutes the walkway would still be blocked for about 25 of the next 30 minutes"), "{t}");
        assert!(t.contains("About 41 people would be asked to come back later."), "{t}");
        assert!(!t.contains("Next:") && answer::is_grounded(&t, &r), "{t}");
        // a jammed floor where no plan beats waiting does not say "nothing to change"
        let r = serde_json::json!({ "kind": "advise", "supported": true, "minutes": 15, "decision": "wait",
            "note": "None of the 40 plans tried clears the walkway sooner than waiting, so keep watching the line.",
            "words": { "walkway_before": "15 min" }, "next": [], "closing": null });
        assert!(!advise::template(&r).starts_with("Nothing to change"));
    }

    #[tokio::test]
    async fn with_no_live_floor_the_answer_says_so() {
        let (st, dir) = store("nolive");
        let sp = Space::demo_concourse();
        let a = ask(None, input(BUSY_Q, &sp, &st)).await.unwrap();
        assert!(
            a.proposal.is_none() && a.answer.contains("no live floor") || a.answer.contains("none to look at"),
            "{}",
            a.answer
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
