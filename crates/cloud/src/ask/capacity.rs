//! "How many customers can I handle before the crowd fills?": the simulator finds the highest steady
//! rate at which the line stays off the walkway for the floor as it is set up now (`sim::plan::capacity`,
//! the same panel runs as "what should I do?"). Every number comes from those runs; the model only words
//! the result inside a deadline, and the built-in sentence reads well on its own.

use super::advise::{cap, lanes_word, num};
use serde::Serialize;
use serde_json::{Value, json};
use sim::plan::Capacity;

pub use super::advise::MODEL_DEADLINE;
/// The probes look this far ahead (simulated minutes).
pub const MINUTES: f64 = sim::plan::CAPACITY_MINUTES;

pub const CAPACITY_PROMPT: &str = "You are Flowline's operations advisor. A shop supervisor asked how many customers the floor can handle \
before the crowd fills the walkway. A simulation produced the RESULT JSON you are given. Write 3 to 4 short plain sentences using ONLY \
the RESULT. 1) Say how many customers a minute the floor can take with RESULT.capacity.lanes_open lanes open before the line reaches the \
walkway (safe_per_min) and how many people the line holds (people_in_line). 2) Compare with now_per_min: if headroom_per_min is negative \
say they are over by that many (without the minus sign), else say how much room is left. 3) If safe_per_min_one_more is present, say what \
opening one_more_label raises it to. 4) Say it was tested over RESULT.capacity.minutes minutes on the simulated floor. Use RESULT.site.lane_noun \
for a lane. Rules: quote every number exactly as it is written in the RESULT; never convert, round, add, subtract or compute a new number; \
do not mention a number that is not in the RESULT. No markdown, no lists, no JSON, no headings. The supervisor decides; do not say anything \
has been changed.";

/// The numbers of the answer, as the screen reads them.
#[derive(Debug, Clone, Serialize)]
pub struct CapacityOut {
    /// People one line holds before it reaches the walkway.
    pub people_in_line: u32,
    /// What the open lanes can serve a minute.
    pub service_per_min: f64,
    /// The highest steady customers a minute at which the walkway stays clear.
    pub safe_per_min: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safe_per_min_one_more: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub one_more_label: Option<String>,
    /// Arrivals a minute on the live floor now.
    pub now_per_min: f64,
    /// `safe_per_min` minus `now_per_min` (negative = already over).
    pub headroom_per_min: i64,
    pub minutes: u32,
    pub lanes_open: u32,
    pub seed: u64,
}

pub struct Answered {
    pub inputs_used: Value,
    pub result: Value,
    pub capacity: CapacityOut,
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub fn build(c: &Capacity, from_live: bool) -> Answered {
    let now = r1(c.now_per_min);
    let out = CapacityOut {
        people_in_line: c.people_in_line,
        service_per_min: r1(c.service_per_min),
        safe_per_min: c.safe_per_min,
        safe_per_min_one_more: c.one_more.as_ref().map(|m| m.safe_per_min),
        one_more_label: c.one_more.as_ref().map(|m| m.label.clone()),
        now_per_min: now,
        headroom_per_min: i64::from(c.safe_per_min) - now.round() as i64,
        minutes: c.minutes as u32,
        lanes_open: c.lanes_open,
        seed: c.seed,
    };
    let result = json!({
        "kind": "capacity", "supported": true,
        "site": { "lane_noun": c.noun },
        "capacity": out,
        "simulated": true,
    });
    let inputs_used = json!({
        "from": if from_live { "the live floor's set-up" } else { "the site's starting set-up" },
        "start": "an empty floor", "minutes": c.minutes, "seed": c.seed, "runs": c.runs,
        "note": "Same lanes, seconds per customer, line layout and people walking past as now; the crowd in line this minute is not counted.",
    });
    Answered {
        inputs_used,
        result,
        capacity: out,
    }
}

fn people(n: u64) -> &'static str {
    if n == 1 { "person" } else { "people" }
}

/// The built-in answer, built only from numbers in `result`.
pub fn template(r: &Value) -> String {
    if r["supported"] == false {
        return r["note"].as_str().unwrap_or_default().to_string();
    }
    let c = &r["capacity"];
    let noun = r["site"]["lane_noun"].as_str().unwrap_or("checkout");
    let u = |k: &str| c[k].as_u64().unwrap_or(0);
    let who = if noun == "gate" { "people" } else { "customers" };
    let lanes = lanes_word(noun, u("lanes_open") as u32);
    let (safe, fit) = (u("safe_per_min"), u("people_in_line"));
    let mut out = vec![];
    if safe == 0 {
        out.push(format!(
            "With {lanes} the line reaches the walkway even when only a few {who} arrive each minute, so this set-up needs a change first (another {noun} or a different line layout). The line holds about {fit} {}.",
            people(fit)
        ));
    } else {
        let who = if safe == 1 && who == "customers" {
            "customer"
        } else {
            who
        };
        out.push(format!(
            "With {lanes} you can take about {safe} {who} a minute before the line reaches the walkway; the line holds about {fit} {}.",
            people(fit)
        ));
        let (now, room) = (num(&c["now_per_min"]), c["headroom_per_min"].as_i64().unwrap_or(0));
        out.push(match room {
            0 => format!("You are at about {now} a minute now, right at that limit."),
            r if r < 0 => format!(
                "You are at about {now} a minute now, so you are over by about {}.",
                r.unsigned_abs()
            ),
            r => format!("You are at about {now} a minute now, so there is room for about {r} more a minute."),
        });
    }
    if let (Some(more), Some(label)) = (c["safe_per_min_one_more"].as_u64(), c["one_more_label"].as_str()) {
        out.push(if more > safe {
            format!("Opening {label} raises that to about {more} a minute.")
        } else {
            format!("Opening {label} would not raise that: the line is what limits it.")
        });
    }
    out.push(format!(
        "Tested over {} minutes on the simulated floor.",
        num(&c["minutes"])
    ));
    cap(&out.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn result(safe: u64, now: f64, room: i64, more: Option<u64>) -> Value {
        let mut c = json!({ "people_in_line": 5, "service_per_min": 6.0, "safe_per_min": safe, "now_per_min": now,
            "headroom_per_min": room, "minutes": 15, "lanes_open": 1, "seed": 42 });
        if let Some(m) = more {
            c["safe_per_min_one_more"] = json!(m);
            c["one_more_label"] = json!("Checkout 2");
        }
        json!({ "kind": "capacity", "supported": true, "site": { "lane_noun": "checkout" }, "capacity": c })
    }

    #[test]
    fn the_sentence_says_over_room_and_what_a_lane_buys() {
        let t = template(&result(5, 11.0, -6, Some(10)));
        assert_eq!(
            t,
            "With 1 checkout open you can take about 5 customers a minute before the line reaches the walkway; the line holds about 5 people. You are at about 11 a minute now, so you are over by about 6. Opening Checkout 2 raises that to about 10 a minute. Tested over 15 minutes on the simulated floor."
        );
        let t = template(&result(8, 3.0, 5, None));
        assert!(
            t.contains("room for about 5 more a minute") && !t.contains("Opening"),
            "{t}"
        );
        let t = template(&result(5, 5.0, 0, Some(5)));
        assert!(
            t.contains("right at that limit") && t.contains("would not raise"),
            "{t}"
        );
        let t = template(&result(0, 4.0, -4, None));
        assert!(t.contains("even when only a few"), "{t}");
    }
}
