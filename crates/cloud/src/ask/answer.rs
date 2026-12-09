//! Step 3 of Ask HY4: plain sentences from the result. HY4 writes them; a template writes them when
//! HY4 is off, fails, or quotes a number the result does not contain.

use serde_json::Value;

pub const ANSWER_PROMPT: &str = "You are Flowline's operations advisor. A shop owner asked a question and a simulation \
has produced the RESULT JSON you are given. Write 2 to 4 short plain sentences that answer the question using ONLY the \
RESULT. Rules: quote every number exactly as it is written in the RESULT; never convert units, round, add, subtract or \
compute a new number; do not mention a number that is not in the RESULT; say the figures come from simulation and, if \
basis.synthetic is true, from synthetic history; if basis.days_used is 0, say no history was available and the day was \
assumed; if `supported` is false, say so using the `note`. No markdown, no lists, no JSON, no headings. Spell weekdays in full (Saturday, not sat) and say \"minute\" rather than a decimal target. HY4 recommends; \
the owner decides.";

/// Every number in `text`, in order: `12`, `9.3`, `1,200` (a comma only before exactly three digits).
/// `12:45` is two numbers, 12 and 45.
pub fn numbers_in(text: &str) -> Vec<f64> {
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if !cs[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut s = String::new();
        while i < cs.len() {
            let c = cs[i];
            let next_digit = cs.get(i + 1).is_some_and(char::is_ascii_digit);
            if c.is_ascii_digit() || (c == '.' && next_digit) {
                s.push(c);
            } else if c == ','
                && (1..=3).all(|k| cs.get(i + k).is_some_and(char::is_ascii_digit))
                && !cs.get(i + 4).is_some_and(char::is_ascii_digit)
            {
                // thousands separator: skip it
            } else {
                break;
            }
            i += 1;
        }
        if let Ok(v) = s.parse::<f64>() {
            out.push(v);
        }
    }
    out
}

/// True when every number in `answer` also appears in `result` (compared as numbers).
pub fn is_grounded(answer: &str, result: &Value) -> bool {
    let known = numbers_in(&result.to_string());
    numbers_in(answer)
        .iter()
        .all(|a| known.iter().any(|k| (a - k).abs() < 1e-6))
}

/// Unwanted shapes: empty, JSON, markdown, far too long.
pub fn looks_like_prose(answer: &str) -> bool {
    let t = answer.trim();
    !t.is_empty()
        && t.chars().count() <= 900
        && !t.starts_with('{')
        && !t.starts_with('[')
        && !t.contains("```")
        && !t.contains('#')
        && !t.contains("**")
}

fn num(v: &Value) -> String {
    match v.as_f64() {
        Some(f) if f.fract() == 0.0 => format!("{}", f as i64),
        Some(f) => format!("{f}"),
        None => v.as_str().unwrap_or_default().to_string(),
    }
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn day_word(w: &str) -> String {
    match w {
        "mon" => "Monday",
        "tue" => "Tuesday",
        "wed" => "Wednesday",
        "thu" => "Thursday",
        "fri" => "Friday",
        "sat" => "Saturday",
        "sun" => "Sunday",
        other => other,
    }
    .to_string()
}

fn checkouts(n: &Value, noun: &str) -> String {
    format!("{} {noun}{}", num(n), if n.as_u64() == Some(1) { "" } else { "s" })
}

fn basis_sentence(r: &Value) -> String {
    let b = &r["basis"];
    if b["source"] == "assumed" {
        return "No history was available, so a flat day at the site's usual rate was assumed; the figures come from simulation."
            .into();
    }
    let n = b["days_used"].as_u64().unwrap_or(0);
    let syn = if b["synthetic"] == true { "synthetic " } else { "" };
    let day = match s(&b["weekday"]) {
        "any day" => "day".to_string(),
        w => day_word(w),
    };
    format!(
        "This is based on {} past {day}{} of {syn}history, simulated.",
        num(&b["days_used"]),
        if n == 1 { "" } else { "s" }
    )
}

/// The fallback answer, built only from numbers in `result`.
pub fn template(r: &Value) -> String {
    if r["supported"] == false {
        return s(&r["note"]).to_string();
    }
    let peak = format!(
        "About {} people are expected, and the busiest {} minutes start at {} at about {} customers a minute.",
        num(&r["expected_people"]),
        num(&r["window_min"]),
        s(&r["peak"]["start"]),
        num(&r["peak"]["customers_per_min"]),
    );
    let rows = r["staffing"].as_array().cloned().unwrap_or_default();
    let noun = r["site"]["lane_noun"].as_str().unwrap_or("checkout");
    let n = &r["recommended_checkouts"];
    let row = rows
        .iter()
        .find(|x| x["checkouts_open"] == *n)
        .cloned()
        .unwrap_or(Value::Null);
    let target = num(&r["target_wait_min"]);
    let mut out = vec![peak];
    if r["kind"] == "closing" {
        out = vec![format!(
            "Closing at {}, about {} customers a minute are still joining in the last {} minutes.",
            s(&r["hours"]["close"]),
            num(&r["last_window_customers_per_min"]),
            num(&r["window_min"]),
        )];
    }
    if !row.is_null() {
        if r["meets_target"] == true {
            out.push(format!(
                "Opening {} keeps the simulated average wait to {} ({} s), within your {target} minute target, with a peak line of {} people and the walkway blocked for {} minutes.",
                checkouts(n, noun),
                s(&row["avg_wait"]),
                num(&row["avg_wait_s"]),
                num(&row["peak_queue"]),
                num(&row["walkway_blocked_min"]),
            ));
        } else {
            out.push(format!(
                "Even with {} open the simulated average wait is {} ({} s) with the walkway blocked for {} minutes, so your {target} minute target is not met.",
                checkouts(n, noun),
                s(&row["avg_wait"]),
                num(&row["avg_wait_s"]),
                num(&row["walkway_blocked_min"]),
            ));
        }
        if r["kind"] == "closing" && row["stop_new_joiners_at"].is_string() {
            out.push(format!(
                "To be done by closing, stop letting people join the line at {}.",
                s(&row["stop_new_joiners_at"])
            ));
        }
    }
    out.push(basis_sentence(r));
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_are_found_with_decimals_times_and_thousands() {
        assert_eq!(
            numbers_in("about 9.3 a minute at 12:45, 1,200 people"),
            vec![9.3, 12.0, 45.0, 1200.0]
        );
        assert_eq!(numbers_in("1, 2 and 3,4"), vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(numbers_in("end. 3.5."), vec![3.5]);
        assert!(numbers_in("no digits, only words").is_empty());
    }

    #[test]
    fn grounding_rejects_a_number_the_result_lacks() {
        let r = json!({"peak": {"start": "12:45", "customers_per_min": 9.3}, "expected_people": 500, "target_wait_min": 3.0});
        assert!(is_grounded(
            "About 500 people; the peak is at 12:45 with 9.3 a minute and a 3 minute target.",
            &r
        ));
        assert!(is_grounded("9.30 is 9.3", &r), "compared as numbers");
        assert!(!is_grounded("About 520 people are expected.", &r));
        assert!(!is_grounded("Open 4 checkouts.", &r));
        assert!(is_grounded("No figures here at all.", &r));
    }

    #[test]
    fn prose_check_rejects_json_and_markdown() {
        assert!(looks_like_prose("Open two checkouts at noon."));
        for bad in ["", "{\"a\":1}", "```x```", "## Heading", "**bold** move"] {
            assert!(!looks_like_prose(bad), "{bad}");
        }
    }

    fn staffing_result(meets: bool) -> Value {
        json!({
            "kind": "staffing", "expected_people": 500, "window_min": 15,
            "basis": {"days_used": 4, "synthetic": true, "weekday": "wed", "source": "history"},
            "peak": {"start": "18:00", "customers_per_min": 9.3},
            "target_wait_min": 3.0,
            "staffing": [
                {"checkouts_open": 1, "avg_wait_s": 400.0, "avg_wait": "6:40", "peak_queue": 30, "meets_target": false},
                {"checkouts_open": 2, "avg_wait_s": 95.0, "avg_wait": "1:35", "peak_queue": 9, "meets_target": meets},
            ],
            "recommended_checkouts": 2, "meets_target": meets,
        })
    }

    #[test]
    fn the_template_is_grounded_in_its_own_result() {
        for meets in [true, false] {
            let r = staffing_result(meets);
            let t = template(&r);
            assert!(is_grounded(&t, &r), "{t}");
            assert!(
                t.contains("500 people") && t.contains("2 checkouts") && t.contains("1:35"),
                "{t}"
            );
            assert!(t.contains("4 past Wednesdays of synthetic history"), "{t}");
        }
        let t = template(&json!({"supported": false, "note": "Not simulated yet."}));
        assert_eq!(t, "Not simulated yet.");
        let mut closing = staffing_result(true);
        closing["kind"] = json!("closing");
        closing["hours"] = json!({"close": "21:00"});
        closing["last_window_customers_per_min"] = json!(4.2);
        closing["staffing"][1]["stop_new_joiners_at"] = json!("20:58");
        let t = template(&closing);
        assert!(is_grounded(&t, &closing) && t.contains("20:58"), "{t}");
    }
}
