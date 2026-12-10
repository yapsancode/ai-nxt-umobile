//! "What should I do?": the Ask box proposes a CONTROL PLAN for the live floor and the supervisor
//! decides. The plan (which lanes to open or close, which line layout, whether to hold the line or cut
//! it off, and what to do once the line has cleared) is found by the simulator on the same seeded
//! customers as Simulate's Before / After (`sim::plan::advise`); every number comes from those runs.
//! HY4 only words the result, inside a deadline, and the built-in sentence reads well on its own.

use super::{TextModel, answer};
use serde::Serialize;
use serde_json::{Value, json};
use sim::LineMode;
use sim::plan::{Advice, NextKind, NextStep, PlanSummary};
use std::time::Duration;

/// How long the model may take to word the answer over the API (the CLI is too slow for a chat turn).
pub const MODEL_DEADLINE: Duration = Duration::from_secs(4);
/// The plan looks this far ahead (it looks 30 when this is too short for anything to clear).
pub const MINUTES: f64 = 15.0;

pub const ADVISE_PROMPT: &str = "You are Flowline's operations advisor. A shop supervisor asked what to do about the floor now. \
A simulation produced the RESULT JSON you are given. Write 4 short plain sentences and then one line starting with \"Next:\", using ONLY the RESULT. \
1) Name the move exactly as in RESULT.move (it may hold the line or stop new customers joining). 2) If RESULT.hold or RESULT.cutoff is not null, say how many people are asked to \
come back (asked_back); else if RESULT.line_limit is not null, say to keep each line to about that many people. \
3) Say what changes over the next RESULT.minutes minutes, quoting the strings in RESULT.words exactly, and when the walkway is clear (RESULT.clears_at) \
or, if RESULT.clears is false, that this gets closest. 4) Name the trade-off using RESULT.staff (people needed or freed). \
If RESULT.closing is not null add one sentence: to finish by closing.close, stop new customers joining at about closing.stop_at. \
End with \"Next:\" and RESULT.next in order, each as its when (if any), trigger and action. If RESULT.decision is \"nothing\", say nothing needs \
to change right now and why, using RESULT.note. Rules: quote every number exactly as it is written in the RESULT; never convert, \
round, add, subtract or compute a new number; do not mention a number that is not in the RESULT. No markdown, no lists, no JSON, \
no headings. The supervisor decides; do not say the change has been made.";

/// One setting of the plan, as `from` -> `to`. `value` is for the screen to apply it.
#[derive(Debug, Clone, Serialize)]
pub struct Change {
    /// `lanes`, `line`, `line_hold`, `cutoff` or `line_limit`.
    pub control: &'static str,
    pub label: String,
    pub from: String,
    pub to: String,
    /// The lane to open or close (`lanes` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    /// lanes: `"open"` or `"closed"`; line: `normal`, `folded`, `into_aisle`, `shared`; line_limit and
    /// line_hold: people; cutoff: the line size at which it reopens.
    pub value: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct Metrics {
    pub blocked_s: f64,
    pub avg_wait_s: f64,
    pub peak_queue: u32,
    /// Staffed lanes open.
    pub staff: u32,
    /// People asked to come back later (held or cut off), from the run's own count.
    pub asked_back: u32,
    /// Clock (`HH:MM`) when the walkway is clear and stays clear; null when it does not clear.
    pub clears_at: Option<String>,
}

/// What to do once the line has cleared.
#[derive(Debug, Clone, Serialize)]
pub struct Next {
    /// `HH:MM`, or null when it does not happen inside the window.
    pub when: Option<String>,
    pub trigger: String,
    pub action: String,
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
    /// 1 to 4: the lightest kind of change that clears the walkway (1 lanes and layout, 2 every lane,
    /// 3 hold the line, 4 cut the line off).
    pub tier: u8,
    /// How many plans the simulator tried.
    pub tried: u32,
    /// The walkway clears and stays clear inside the window (false: this is the closest plan found).
    pub clears: bool,
    /// At most two things to do after it clears.
    pub next: Vec<Next>,
}

pub struct Advised {
    pub inputs_used: Value,
    pub result: Value,
    pub proposal: Option<Proposal>,
}

fn metrics(s: &PlanSummary, staff: u32, asked_back: u32) -> Metrics {
    Metrics {
        blocked_s: (s.blocked_min * 60.0).round(),
        avg_wait_s: s.avg_wait_s,
        peak_queue: s.peak_queue,
        staff,
        asked_back,
        clears_at: s
            .walkway_clear_from_s
            .and(s.walkway_clear_clock.as_deref())
            .map(|c| c.chars().take(5).collect()),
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

/// Who queues, in the venue's word.
fn who(noun: &str) -> &'static str {
    if noun == "gate" { "people" } else { "customers" }
}

/// One next step in plain words.
fn next_words(n: &NextStep, noun: &str) -> Next {
    let down = |p: u32| format!("when the line is down to about {p}");
    let (trigger, action) = match n.kind {
        NextKind::ReopenLine => (down(n.line_down_to), format!("let new {} join again", who(noun))),
        NextKind::LiftHold => (down(n.line_down_to), "lift the hold on the line".to_string()),
        NextKind::CloseLane => {
            let lane = n.lane.clone().unwrap_or_default();
            let staff = if noun == "checkout" {
                "the cashier"
            } else {
                "the staff member"
            };
            let t = format!("when the line is back to about {} people", n.line_down_to);
            (
                if n.clock.is_none() && !n.arrivals_ease {
                    format!("{t} and the rush has eased")
                } else {
                    t
                },
                format!("close {lane} and free {staff}"),
            )
        }
    };
    Next {
        when: n.clock.clone(),
        trigger,
        action,
    }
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
        "hold": Value::Null, "cutoff": Value::Null,
        "next": [],
        "closing": a.closing.as_ref().map_or(Value::Null, |c| json!({
            "close": c.close, "stop_at": c.stop_at, "minutes_to_close": c.minutes_to_close,
        })),
    });
    let inputs_used = json!({
        "from": "the live floor", "clock": a.clock, "minutes": a.minutes, "seed": seed,
        "options_tried": a.tried,
        "note": "Each option runs on the same customers as doing nothing.",
    });
    let Some(p) = &a.plan else {
        let jammed = b.blocked_min >= 0.05;
        result["decision"] = json!(if jammed { "wait" } else { "nothing" });
        result["moves"] = json!([]);
        result["staff"] = json!({ "before": a.staff_before, "after": a.staff_before, "extra": 0, "freed": 0 });
        result["words"] = json!({ "walkway_before": dur(base_blocked_s), "wait_before": dur(b.avg_wait_s) });
        result["walkway"] = json!({ "before_s": base_blocked_s });
        result["note"] = json!(if jammed {
            format!(
                "None of the {} plans tried clears the walkway sooner than waiting, so keep watching the line.",
                a.tried
            )
        } else {
            format!(
                "The walkway stays clear and the average wait is about {}.",
                dur(b.avg_wait_s)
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
    let people = who(noun);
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
    if let Some(n) = p.cutoff_until {
        moves.push(format!("stop new {people} joining until the line is down to about {n}"));
        changes.push(Change {
            control: "cutoff",
            label: "Queue cut-off".into(),
            from: format!("open to new {people}"),
            to: format!("no new joiners until the line is down to about {n}"),
            lane: None,
            value: json!(n),
        });
    }
    if let Some(h) = p.hold {
        moves.push(format!("hold the line at about {h} people"));
        changes.push(Change {
            control: "line_hold",
            label: "Line hold".into(),
            from: "no limit".into(),
            to: format!("hold at about {h} people"),
            lane: None,
            value: json!(h),
        });
    }
    // guidance for the people on the floor: worth saying when the line matters (a hold is that, enforced)
    let limit = if p.hold.is_none() && (b.blocked_min >= 0.1 || b.peak_queue > p.line_limit) {
        Some(p.line_limit)
    } else {
        None
    };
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
    let next: Vec<Next> = p.next.iter().map(|n| next_words(n, noun)).collect();
    result["decision"] = json!(if b.blocked_min < 0.1 && freed > 0 {
        "calm_close"
    } else {
        "change"
    });
    result["move"] = json!(cap(&moves.join(" and ")));
    result["moves"] = json!(moves);
    result["line_limit"] = json!(limit);
    result["tier"] = json!(p.tier);
    result["clears"] = json!(p.clears);
    result["hold"] = json!(p.hold.map(|h| json!({ "people": h, "asked_back": p.asked_back })));
    result["cutoff"] = json!(p.cutoff_until.map(|n| json!({
        "until": n,
        "closed": p.closed_s.map(dur),
        "asked_back": p.asked_back,
    })));
    result["staff"] = json!({ "before": a.staff_before, "after": p.staff_after, "extra": extra, "freed": freed });
    result["walkway"] = json!({
        "before_s": base_blocked_s, "after_s": after_blocked_s, "after_min": s.blocked_min.round(),
    });
    result["wait"] = json!({ "before_s": b.avg_wait_s, "after_s": s.avg_wait_s });
    result["peak_queue"] = json!({ "before": b.peak_queue, "after": s.peak_queue });
    result["clears_at"] = json!(metrics(s, p.staff_after, p.asked_back).clears_at);
    result["clears_after_s"] = json!(s.walkway_clear_from_s);
    result["words"] = json!({
        "walkway_before": dur(base_blocked_s), "walkway_after": dur(after_blocked_s),
        "wait_before": dur(b.avg_wait_s), "wait_after": dur(s.avg_wait_s),
    });
    result["next"] = json!(next);
    Advised {
        inputs_used,
        result,
        proposal: Some(Proposal {
            changes,
            before: metrics(b, a.staff_before, 0),
            after: metrics(s, p.staff_after, p.asked_back),
            minutes: a.minutes,
            seed,
            tier: p.tier,
            tried: a.tried,
            clears: p.clears,
            next,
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

/// "Next: ..." from `result.next` (at most two steps).
fn next_line(r: &Value) -> Option<String> {
    let steps = r["next"].as_array().filter(|a| !a.is_empty())?;
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let parts: Vec<String> = steps
        .iter()
        .take(2)
        .map(|n| {
            let (trigger, action) = (s(&n["trigger"]), s(&n["action"]));
            match n["when"].as_str() {
                Some(w) => format!("about {w}, {trigger}: {action}."),
                None => format!("{trigger}: {action}."),
            }
        })
        .collect();
    Some(match parts.as_slice() {
        [one] => format!("Next: {}", cap(one)),
        [one, two] => format!("Next: {} Then {}", cap(one), two),
        _ => return None,
    })
}

/// The closing-time sentence, when closing is within the hour.
fn closing_line(r: &Value) -> Option<String> {
    let c = r["closing"].as_object()?;
    let (close, stop) = (c.get("close")?.as_str()?, c.get("stop_at")?.as_str()?);
    Some(format!(
        "To finish by {close}, stop new customers joining at about {stop}."
    ))
}

/// The built-in answer, built only from numbers in `result`.
pub fn template(r: &Value) -> String {
    if r["supported"] == false {
        return r["note"].as_str().unwrap_or_default().to_string();
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let w = &r["words"];
    let minutes = num(&r["minutes"]);
    let mut out: Vec<String> = vec![];
    if r["decision"] == "nothing" {
        out.push(format!(
            "Nothing to change right now: {} Over the next {minutes} minutes keep watching; the supervisor can ask again if the floor changes.",
            s(&r["note"])
        ));
    } else if r["decision"] == "wait" {
        out.push(format!(
            "{} Over the next {minutes} minutes the walkway would be blocked for about {}.",
            s(&r["note"]),
            s(&w["walkway_before"])
        ));
    } else {
        out.push(format!("{}.", s(&r["move"])));
        let people = |n: u64| if n == 1 { "person" } else { "people" };
        if r["cutoff"].is_object() {
            let n = r["cutoff"]["asked_back"].as_u64().unwrap_or(0);
            out.push(match (r["cutoff"]["closed"].as_str(), n) {
                (Some(c), 0) => {
                    format!("The line stays closed for about {c}, but nobody has to be asked to come back.")
                }
                (Some(c), n) => format!(
                    "The line stays closed for about {c}, and about {n} {} would be asked to come back later.",
                    people(n)
                ),
                (None, 0) => "Nobody would need to be asked to come back.".to_string(),
                (None, n) => format!("About {n} {} would be asked to come back later.", people(n)),
            });
        } else if r["hold"].is_object() {
            out.push(match r["hold"]["asked_back"].as_u64().unwrap_or(0) {
                0 => "Nobody would need to be asked to come back.".to_string(),
                n => format!("About {n} {} would be asked to come back later.", people(n)),
            });
        } else if let Some(n) = r["line_limit"].as_u64() {
            out.push(format!("Keep each line to about {n} people."));
        }
        let f = |v: &Value| v.as_f64().unwrap_or(0.0);
        let (wb, wa) = (f(&r["walkway"]["before_s"]), f(&r["walkway"]["after_s"]));
        let (tb, ta) = (f(&r["wait"]["before_s"]), f(&r["wait"]["after_s"]));
        let clears = r["clears"] != false;
        let walkway = if !clears {
            Some(format!(
                "the walkway would still be blocked for about {} of the next {minutes} minutes",
                num(&r["walkway"]["after_min"])
            ))
        } else if wb < 1.0 && wa < 1.0 {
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
        let clear_at = r["clears_at"]
            .as_str()
            .filter(|_| clears && r["clears_after_s"].as_f64().unwrap_or(0.0) > 0.0)
            .map(|c| format!("it is clear again by {c}"));
        let phrases: Vec<String> = [walkway, wait, clear_at].into_iter().flatten().collect();
        let lead = if clears { "" } else { "This gets closest: " };
        out.push(match phrases.as_slice() {
            [] => format!(
                "Over the next {minutes} minutes the walkway stays clear and the average wait stays about {}.",
                s(&w["wait_before"])
            ),
            [a] => format!("{lead}Over the next {minutes} minutes {a}."),
            [a, b] => format!("{lead}Over the next {minutes} minutes {a}, and {b}."),
            [a, b, c] => format!("{lead}Over the next {minutes} minutes {a}, {b}, and {c}."),
            _ => String::new(),
        });
        let st = &r["staff"];
        let (extra, freed) = (st["extra"].as_u64().unwrap_or(0), st["freed"].as_u64().unwrap_or(0));
        out.push(if extra > 0 {
            format!("It needs {} more {}.", count_word(extra), people(extra))
        } else if freed > 0 {
            format!("It frees {} {} for other work.", count_word(freed), people(freed))
        } else {
            "It needs no extra staff.".into()
        });
    }
    out.extend(closing_line(r));
    out.extend(next_line(r));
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
