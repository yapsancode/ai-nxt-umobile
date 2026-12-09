//! "What should I do?": the Ask box proposes a CONTROL PLAN for the live floor and the supervisor
//! decides. The plan (which lanes to open or close, which line layout, how many people a line may
//! hold before it reaches the walkway) is found by the simulator on the same seeded customers as
//! Simulate's Before / After (`sim::plan::advise`); every number comes from those runs. HY4 only words
//! the result, inside a deadline, and the built-in sentence reads well on its own.

use super::{TextModel, answer};
use serde::Serialize;
use serde_json::{Value, json};
use sim::LineMode;
use sim::plan::{Advice, PlanSummary};
use std::time::Duration;

/// How long the model may take to word the answer over the API (the CLI is too slow for a chat turn).
pub const MODEL_DEADLINE: Duration = Duration::from_secs(4);
/// The plan looks this far ahead.
pub const MINUTES: f64 = 15.0;

pub const ADVISE_PROMPT: &str = "You are Flowline's operations advisor. A shop supervisor asked what to do about the floor now. \
A simulation produced the RESULT JSON you are given. Write 3 to 4 short plain sentences using ONLY the RESULT. \
1) Name the move exactly as in RESULT.move. 2) If RESULT.line_limit is not null, say to keep each line to about that many people. \
3) Say what changes over the next RESULT.minutes minutes, quoting the strings in RESULT.words exactly. \
4) End by naming the trade-off using RESULT.staff (people needed or freed). If RESULT.decision is \"nothing\", say nothing needs \
to change right now and why, using RESULT.note. Rules: quote every number exactly as it is written in the RESULT; never convert, \
round, add, subtract or compute a new number; do not mention a number that is not in the RESULT. No markdown, no lists, no JSON, \
no headings. The supervisor decides; do not say the change has been made.";

/// One setting of the plan, as `from` -> `to`. `value` is for the screen to apply it.
#[derive(Debug, Clone, Serialize)]
pub struct Change {
    /// `lanes`, `line` or `line_limit`.
    pub control: &'static str,
    pub label: String,
    pub from: String,
    pub to: String,
    /// The lane to open or close (`lanes` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    /// lanes: `"open"` or `"closed"`; line: `normal`, `folded`, `into_aisle`, `shared`; line_limit: people.
    pub value: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct Metrics {
    pub blocked_s: f64,
    pub avg_wait_s: f64,
    pub peak_queue: u32,
    /// Staffed lanes open.
    pub staff: u32,
}

/// What the Ask box offers the supervisor ("Do you want me to apply this?").
#[derive(Debug, Clone, Serialize)]
pub struct Proposal {
    pub changes: Vec<Change>,
    pub before: Metrics,
    pub after: Metrics,
    pub minutes: f64,
    /// The live floor's own seed; Simulate runs both sides on the copy the answer was made from.
    pub seed: u64,
}

pub struct Advised {
    pub inputs_used: Value,
    pub result: Value,
    pub proposal: Option<Proposal>,
}

fn metrics(s: &PlanSummary, staff: u32) -> Metrics {
    Metrics {
        blocked_s: (s.blocked_min * 60.0).round(),
        avg_wait_s: s.avg_wait_s,
        peak_queue: s.peak_queue,
        staff,
    }
}

/// Seconds in plain words: `35 s` under a minute (to 5 s), else `3 min`.
pub fn dur(s: f64) -> String {
    if s < 60.0 {
        format!("{} s", ((s / 5.0).round() * 5.0) as i64)
    } else {
        format!("{} min", ((s / 60.0).round() as i64).max(1))
    }
}

fn line_to_value(m: LineMode) -> &'static str {
    match m {
        LineMode::Normal => "normal",
        LineMode::Folded => "folded",
        LineMode::IntoAisle => "into_aisle",
        LineMode::Shared => "shared",
    }
}

/// The line layout as a thing, for from -> to rows.
fn line_name(m: LineMode, barriers: bool) -> &'static str {
    match m {
        LineMode::Normal => "straight line",
        LineMode::Folded if barriers => "folded line",
        LineMode::Folded => "staff-guided line",
        LineMode::IntoAisle => "line into the aisle",
        LineMode::Shared => "one shared line",
    }
}

/// The line layout as an instruction.
fn line_move(m: LineMode, barriers: bool) -> &'static str {
    match m {
        LineMode::Normal => "straighten the line",
        LineMode::Folded if barriers => "fold the line",
        LineMode::Folded => "have staff guide the line",
        LineMode::IntoAisle => "send the line into the aisle",
        LineMode::Shared => "use one shared line",
    }
}

pub(super) fn lanes_word(noun: &str, n: u32) -> String {
    format!("{n} {noun}{} open", if n == 1 { "" } else { "s" })
}

pub(super) fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// Turn the simulator's advice into the result the model words and the proposal the screen applies.
pub fn build(a: &Advice, seed: u64) -> Advised {
    let b = &a.baseline;
    let noun = a.noun.as_str();
    let base_blocked_s = (b.blocked_min * 60.0).round();
    let mut result = json!({
        "kind": "advise", "supported": true, "minutes": a.minutes,
        "site": { "lane_noun": noun },
        "tried": a.tried,
        "line_limit": Value::Null,
    });
    let inputs_used = json!({
        "from": "the live floor", "clock": a.clock, "minutes": a.minutes, "seed": seed,
        "options_tried": a.tried,
        "note": "Each option runs on the same customers as doing nothing.",
    });
    let Some(p) = &a.plan else {
        result["decision"] = json!("nothing");
        result["moves"] = json!([]);
        result["staff"] = json!({ "before": a.staff_before, "after": a.staff_before, "extra": 0, "freed": 0 });
        result["words"] = json!({ "walkway_before": dur(base_blocked_s), "wait_before": dur(b.avg_wait_s) });
        result["walkway"] = json!({ "before_s": base_blocked_s });
        result["note"] = json!(if base_blocked_s < 1.0 {
            format!(
                "The walkway stays clear and the average wait is about {}.",
                dur(b.avg_wait_s)
            )
        } else {
            format!(
                "The line is too long for one change to fix in this time: none of the {} options tried clears the walkway sooner or shortens the wait by much.",
                a.tried
            )
        });
        return Advised {
            inputs_used,
            result,
            proposal: None,
        };
    };
    let s = &p.summary;
    let after_blocked_s = (s.blocked_min * 60.0).round();
    let barriers = a.has_barriers;
    let mut changes: Vec<Change> = vec![];
    let mut moves: Vec<String> = vec![];
    for l in &p.lanes {
        let verb = if l.open { "Open" } else { "Close" };
        moves.push(format!("{verb} {}", l.label));
        changes.push(Change {
            control: "lanes",
            label: format!("{verb} {}", l.label),
            from: lanes_word(noun, l.open_from),
            to: lanes_word(noun, l.open_to),
            lane: Some(l.id.clone()),
            value: json!(if l.open { "open" } else { "closed" }),
        });
    }
    if p.line != p.line_from {
        moves.push(line_move(p.line, barriers).to_string());
        changes.push(Change {
            control: "line",
            label: "Line layout".into(),
            from: line_name(p.line_from, barriers).into(),
            to: line_name(p.line, barriers).into(),
            lane: None,
            value: json!(line_to_value(p.line)),
        });
    }
    // guidance for the people on the floor: worth saying when the line matters
    let limit = (b.blocked_min >= 0.1 || b.peak_queue > p.line_limit).then_some(p.line_limit);
    if let Some(n) = limit {
        changes.push(Change {
            control: "line_limit",
            label: "Line limit".into(),
            from: "no limit".into(),
            to: format!("about {n} people"),
            lane: None,
            value: json!(n),
        });
    }
    let extra = p.staff_after.saturating_sub(a.staff_before);
    let freed = a.staff_before.saturating_sub(p.staff_after);
    result["decision"] = json!(if b.blocked_min < 0.1 && freed > 0 {
        "calm_close"
    } else {
        "change"
    });
    result["move"] = json!(cap(&moves.join(" and ")));
    result["moves"] = json!(moves);
    result["line_limit"] = json!(limit);
    result["staff"] = json!({ "before": a.staff_before, "after": p.staff_after, "extra": extra, "freed": freed });
    result["walkway"] = json!({ "before_s": base_blocked_s, "after_s": after_blocked_s });
    result["wait"] = json!({ "before_s": b.avg_wait_s, "after_s": s.avg_wait_s });
    result["peak_queue"] = json!({ "before": b.peak_queue, "after": s.peak_queue });
    result["words"] = json!({
        "walkway_before": dur(base_blocked_s), "walkway_after": dur(after_blocked_s),
        "wait_before": dur(b.avg_wait_s), "wait_after": dur(s.avg_wait_s),
    });
    Advised {
        inputs_used,
        result,
        proposal: Some(Proposal {
            changes,
            before: metrics(b, a.staff_before),
            after: metrics(s, p.staff_after),
            minutes: a.minutes,
            seed,
        }),
    }
}

/// The result when there is no live floor to look at.
pub fn no_floor() -> Advised {
    Advised {
        inputs_used: json!({}),
        result: json!({
            "kind": "advise", "supported": false,
            "note": "I can only advise on a live floor, and there is none to look at right now.",
        }),
        proposal: None,
    }
}

fn count_word(n: u64) -> String {
    match n {
        1 => "one".into(),
        2 => "two".into(),
        3 => "three".into(),
        n => n.to_string(),
    }
}

pub(super) fn num(v: &Value) -> String {
    match v.as_f64() {
        Some(f) if f.fract() == 0.0 => format!("{}", f as i64),
        Some(f) => format!("{f}"),
        None => String::new(),
    }
}

/// The built-in answer, built only from numbers in `result`.
pub fn template(r: &Value) -> String {
    if r["supported"] == false {
        return r["note"].as_str().unwrap_or_default().to_string();
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let w = &r["words"];
    let minutes = num(&r["minutes"]);
    if r["decision"] == "nothing" {
        return format!(
            "Nothing to change right now: {} Over the next {minutes} minutes keep watching; the supervisor can ask again if the floor changes.",
            s(&r["note"])
        );
    }
    let mut out = vec![format!("{}.", s(&r["move"]))];
    if let Some(n) = r["line_limit"].as_u64() {
        out.push(format!("Keep each line to about {n} people."));
    }
    let f = |v: &Value| v.as_f64().unwrap_or(0.0);
    let (wb, wa) = (f(&r["walkway"]["before_s"]), f(&r["walkway"]["after_s"]));
    let (tb, ta) = (f(&r["wait"]["before_s"]), f(&r["wait"]["after_s"]));
    let walkway = if wb < 1.0 && wa < 1.0 {
        None
    } else if wa < 1.0 {
        Some(format!(
            "the walkway would stay clear instead of being blocked for about {}",
            s(&w["walkway_before"])
        ))
    } else if s(&w["walkway_after"]) == s(&w["walkway_before"]) {
        Some(format!(
            "the walkway would still be blocked for about {}",
            s(&w["walkway_before"])
        ))
    } else {
        Some(format!(
            "the walkway would be blocked for about {} instead of {}",
            s(&w["walkway_after"]),
            s(&w["walkway_before"])
        ))
    };
    let wait = ((tb - ta).abs() >= 15.0 && s(&w["wait_before"]) != s(&w["wait_after"])).then(|| {
        format!(
            "the average wait {} from {} to {}",
            if ta < tb { "drops" } else { "rises" },
            s(&w["wait_before"]),
            s(&w["wait_after"])
        )
    });
    out.push(match (walkway, wait) {
        (Some(a), Some(b)) => format!("Over the next {minutes} minutes {a}, and {b}."),
        (Some(a), None) | (None, Some(a)) => format!("Over the next {minutes} minutes {a}."),
        (None, None) => format!(
            "Over the next {minutes} minutes the walkway stays clear and the average wait stays about {}.",
            s(&w["wait_before"])
        ),
    });
    let st = &r["staff"];
    let (extra, freed) = (st["extra"].as_u64().unwrap_or(0), st["freed"].as_u64().unwrap_or(0));
    let people = |n: u64| if n == 1 { "person" } else { "people" };
    out.push(if extra > 0 {
        format!("It needs {} more {}.", count_word(extra), people(extra))
    } else if freed > 0 {
        format!("It frees {} {} for other work.", count_word(freed), people(freed))
    } else {
        "It needs no extra staff.".into()
    });
    out.join(" ")
}

/// The sentence for the answer: the model's when it is plain, grounded and in time; else the
/// built-in one. The CLI engine is skipped (too slow for a chat turn).
pub async fn sentence(
    model: Option<&dyn TextModel>,
    question: &str,
    result: &Value,
    deadline: Duration,
    notes: &mut Vec<String>,
) -> (String, String) {
    sentence_with(ADVISE_PROMPT, template, model, question, result, deadline, notes).await
}

/// `sentence` for any kind of answer that works the same way: its own prompt and built-in sentence.
pub async fn sentence_with(
    prompt: &str,
    built_in: fn(&Value) -> String,
    model: Option<&dyn TextModel>,
    question: &str,
    result: &Value,
    deadline: Duration,
    notes: &mut Vec<String>,
) -> (String, String) {
    if let Some(m) = model.filter(|_| result["supported"] != false) {
        if m.name() == "cli" {
            notes.push("The WorkBuddy CLI is too slow for a chat turn, so the built-in sentence was used.".into());
        } else {
            let user = format!("Question: {question}\nRESULT:\n{result}\n");
            match tokio::time::timeout(deadline, m.complete(prompt, &user)).await {
                Ok(Ok(text)) => {
                    let text = text.trim().to_string();
                    if !answer::looks_like_prose(&text) {
                        notes
                            .push("The AI's answer was not plain sentences, so the built-in sentence was used.".into());
                    } else if !answer::is_grounded(&text, result) {
                        notes.push(
                            "The AI's answer quoted a number that is not in the result, so the built-in sentence was used."
                                .into(),
                        );
                    } else {
                        return (text, m.name().to_string());
                    }
                }
                Ok(Err(e)) => notes.push(format!(
                    "The AI could not write the answer ({e}); the built-in sentence was used."
                )),
                Err(_) => notes.push(format!(
                    "The AI did not answer within {} s, so the built-in sentence was used.",
                    deadline.as_secs()
                )),
            }
        }
    }
    (built_in(result), "template".into())
}
