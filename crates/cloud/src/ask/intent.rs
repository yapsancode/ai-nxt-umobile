//! Step 1 of Ask HY4: the question becomes a strict intent. HY4 does it; if its reply is not valid
//! JSON of the right shape, a plain keyword parser (no AI) does it instead.

use crate::history::{DayFilter, parse_date, weekday_of};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    ExpectedCrowd,
    Staffing,
    Closing,
    Kiosks,
    Layout,
    /// What to DO about the floor now (reduce the crowd, clear the walkway, free a cashier).
    Advise,
    /// How many customers the floor can take before the line reaches the walkway.
    Capacity,
    Other,
}

impl Kind {
    fn parse(s: &str) -> Option<Kind> {
        Some(match s.trim().to_lowercase().as_str() {
            "expected_crowd" => Kind::ExpectedCrowd,
            "staffing" => Kind::Staffing,
            "closing" => Kind::Closing,
            "kiosks" => Kind::Kiosks,
            "layout" => Kind::Layout,
            "advise" => Kind::Advise,
            "capacity" => Kind::Capacity,
            "other" => Kind::Other,
            _ => return None,
        })
    }
}

/// What the question asks (contract `AskIntent`). Anything not stated is null.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Intent {
    pub kind: Kind,
    pub expected_people: Option<u32>,
    /// `YYYY-MM-DD`
    pub date: Option<String>,
    /// `mon`..`sun`
    pub weekday: Option<String>,
    /// `HH:MM`
    pub open: Option<String>,
    pub close: Option<String>,
    pub target_wait_min: Option<f64>,
}

pub const INTENT_PROMPT: &str = "You turn a shop owner's question into STRICT JSON for a queue-planning tool. \
Reply with ONE JSON object and nothing else (no markdown, no prose): \
{\"kind\": one of \"expected_crowd\" (how busy will it be on a day: a forecast of people expected), \"staffing\" (how many checkouts to open), \
\"closing\" (when to stop the line before closing time), \"kiosks\" (self-service kiosks), \"layout\" (floor layout), \
\"advise\" (what to DO about the floor right now: any question about how to clear, reduce, shorten, ease, fix, manage or get rid of the crowd, a queue, a line, a wait, congestion or a blocked walkway; a line that is too long; a quiet floor; free a cashier; what should I do), \
\"capacity\" (how many customers or people the floor can handle before the crowd fills or the line reaches the walkway; what is our capacity or limit; how many one checkout can handle), \
\"other\"; \"expected_people\": integer or null (people expected in the whole day); \"date\": \"YYYY-MM-DD\" or null; \
\"weekday\": \"mon\"|\"tue\"|\"wed\"|\"thu\"|\"fri\"|\"sat\"|\"sun\" or null; \"open\": \"HH:MM\" 24-hour or null; \
\"close\": \"HH:MM\" 24-hour or null; \"target_wait_min\": number or null (the longest acceptable wait)}. \
A question that gives an expected number of people, a weekday or date, or says expect or tomorrow is a planning question (expected_crowd, staffing or closing), never advise or capacity. \
Use null for anything the question does not say. Do not guess numbers.";

/// Read the model's reply as an intent. `None` when it is not a valid intent (the caller then uses
/// the keyword parser).
pub fn from_model_text(text: &str) -> Option<Intent> {
    let v = crate::ai::extract_json(text)?;
    let kind = Kind::parse(v.get("kind")?.as_str()?)?;
    let people = match v.get("expected_people") {
        None | Some(Value::Null) => None,
        Some(n) => {
            let f = n.as_f64()?;
            if !(1.0..=200_000.0).contains(&f) || f.fract() != 0.0 {
                return None;
            }
            Some(f as u32)
        }
    };
    let date = match v.get("date") {
        None | Some(Value::Null) => None,
        Some(d) => {
            let d = d.as_str()?.trim();
            parse_date(d)?;
            Some(d.to_string())
        }
    };
    let weekday = match v.get("weekday") {
        None | Some(Value::Null) => None,
        Some(w) => match DayFilter::parse(w.as_str()?)? {
            DayFilter::One(d) => Some(d.to_string()),
            _ => return None,
        },
    };
    let clock = |k: &str| -> Option<Option<String>> {
        match v.get(k) {
            None | Some(Value::Null) => Some(None),
            Some(t) => parse_clock(t.as_str()?).map(|m| Some(fmt_clock(m))),
        }
    };
    let target = match v.get("target_wait_min") {
        None | Some(Value::Null) => None,
        Some(n) => {
            let f = n.as_f64()?;
            if !(0.5..=120.0).contains(&f) {
                return None;
            }
            Some(f)
        }
    };
    Some(Intent {
        kind,
        expected_people: people,
        date,
        weekday,
        open: clock("open")?,
        close: clock("close")?,
        target_wait_min: target,
    })
}

/// `HH:MM` to minutes after midnight (24 h; `24:00` allowed for a midnight close).
pub fn parse_clock(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    ((h < 24 && m < 60) || (h == 24 && m == 0)).then_some(h * 60 + m)
}

pub fn fmt_clock(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

// ---------------------------------------------------------------- keyword parser

fn words(q: &str) -> Vec<String> {
    q.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == ':' || c == '.' || c == ',' || c == '-' || c == '\''))
        .map(|w| {
            w.trim_matches(|c: char| c == '.' || c == ',' || c == '-' || c == '\'')
                .to_string()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// `500`, `1,200`, `2k`, `1.5k` as a number of people.
fn count_word(w: &str) -> Option<u32> {
    let (num, mult) = match w.strip_suffix('k') {
        Some(n) => (n, 1000.0),
        None => (w, 1.0),
    };
    let f: f64 = num.replace(',', "").parse().ok()?;
    let v = f * mult;
    ((1.0..=200_000.0).contains(&v) && v.fract().abs() < 1e-9).then_some(v as u32)
}

const PEOPLE_WORDS: [&str; 12] = [
    "people",
    "persons",
    "visitors",
    "customers",
    "shoppers",
    "guests",
    "attendees",
    "pax",
    "walk-ins",
    "patrons",
    "diners",
    "fans",
];

/// `9am`, `9:30pm`, `21:00`, `9 pm` (given the next word) as minutes after midnight.
fn time_at(ws: &[String], i: usize) -> Option<(u32, usize)> {
    let w = ws[i].as_str();
    let ampm = |rest: &str| match rest {
        "am" => Some(false),
        "pm" => Some(true),
        _ => None,
    };
    let to_min = |h: u32, m: u32, pm: Option<bool>| -> Option<u32> {
        let h = match pm {
            Some(p) if (1..=12).contains(&h) => (h % 12) + if p { 12 } else { 0 },
            Some(_) => return None,
            None => h,
        };
        ((h < 24 && m < 60) || (h == 24 && m == 0)).then_some(h * 60 + m)
    };
    if let Some(p) = w.strip_suffix("am").or_else(|| w.strip_suffix("pm")) {
        let pm = ampm(&w[p.len()..]);
        let (h, m) = match p.split_once(':') {
            Some((h, m)) => (h.parse().ok()?, m.parse().ok()?),
            None => (p.parse().ok()?, 0),
        };
        return to_min(h, m, pm).map(|t| (t, 1));
    }
    if let Some((h, m)) = w.split_once(':')
        && let (Ok(h), Ok(m)) = (h.parse::<u32>(), m.parse::<u32>())
    {
        if let Some(next) = ws.get(i + 1)
            && let Some(pm) = ampm(next)
        {
            return to_min(h, m, Some(pm)).map(|t| (t, 2));
        }
        return to_min(h, m, None).map(|t| (t, 1));
    }
    if let Ok(h) = w.parse::<u32>()
        && let Some(next) = ws.get(i + 1)
        && let Some(pm) = ampm(next)
    {
        return to_min(h, 0, Some(pm)).map(|t| (t, 2));
    }
    None
}

fn weekday_word(w: &str) -> Option<&'static str> {
    let w = match w {
        "tues" => "tue",
        "thur" | "thurs" => "thu",
        other => other,
    };
    if (w.len() == 3 || w.len() >= 6)
        && let Some(DayFilter::One(d)) = DayFilter::parse(w)
    {
        return Some(d);
    }
    None
}

fn add_days(date: &str, n: i64) -> Option<String> {
    parse_date(date).map(|d| crate::history::format_date(d + n))
}

/// Phrases that ask what to do about the floor now (lower case). Checked after the planning kinds.
const ADVISE_PHRASES: [&str; 31] = [
    "reduce the crowd",
    "reduce the queue",
    "reduce the line",
    "reduce the wait",
    "reduce crowd",
    "reduce congestion",
    "clear the walkway",
    "clear the passage",
    "clear the aisle",
    "clear the line",
    "clear the queue",
    "unblock",
    "too long",
    "too crowded",
    "too busy",
    "what should i do",
    "what should we do",
    "what can i do",
    "what can we do",
    "what do i do",
    "what do we do",
    "free a cashier",
    "free up a",
    "free a staff",
    "free one",
    "close a checkout",
    "close a counter",
    "close a lane",
    "close a till",
    "close a gate",
    "we are quiet",
];

/// Words that act on a crowd (with their usual endings).
const ACTION_WORDS: &[&str] = &[
    "clear",
    "clears",
    "cleared",
    "clearing",
    "reduce",
    "reduces",
    "reduced",
    "reducing",
    "shorten",
    "shortens",
    "shortened",
    "shortening",
    "cut",
    "cuts",
    "cutting",
    "ease",
    "eases",
    "eased",
    "easing",
    "fix",
    "fixes",
    "fixed",
    "fixing",
    "manage",
    "manages",
    "managing",
    "control",
    "controls",
    "controlling",
    "lower",
    "lowers",
    "lowering",
    "shrink",
    "shrinks",
    "shrinking",
    "thin",
    "thins",
    "thinning",
    "unblock",
    "unblocks",
    "unblocking",
    "free",
    "frees",
    "freeing",
    "move",
    "tackle",
    "tackling",
    "relieve",
    "relieving",
    "resolve",
    "resolving",
    "solve",
    "solving",
    "tame",
    "disperse",
    "dispersing",
    "stop",
    "stopping",
    "limit",
];

/// What a crowd is made of: the things an owner wants cleared (with plurals).
const THING_WORDS: &[&str] = &[
    "crowd",
    "crowds",
    "queue",
    "queues",
    "queueing",
    "line",
    "lines",
    "wait",
    "waits",
    "walkway",
    "walkways",
    "passage",
    "passageway",
    "aisle",
    "aisles",
    "entrance",
    "entrances",
    "congestion",
    "jam",
    "jams",
    "blockage",
    "blockages",
    "backlog",
    "bottleneck",
    "bottlenecks",
];

/// How many words apart an action word and the thing it acts on may be.
const ACTION_WINDOW: usize = 10;

/// "clear up the crowd", "the crowd is building, how do I fix it", "get this line down", "sort out
/// the queue", "deal with the jam": an action word and a thing word close together, in either order.
fn action_on_thing(ws: &[String]) -> bool {
    let at = |i: usize| ws.get(i).map(String::as_str).unwrap_or("");
    let things: Vec<usize> = (0..ws.len()).filter(|&i| THING_WORDS.contains(&at(i))).collect();
    if things.is_empty() {
        return false;
    }
    let near = |i: usize, j: usize| i.abs_diff(j) <= ACTION_WINDOW;
    let is_action = |i: usize| {
        let w = at(i);
        let next = at(i + 1);
        ACTION_WORDS.contains(&w)
            || (w == "sort" && next == "out")
            || (w == "deal" && next == "with")
            || (w == "get" && next == "rid")
            || (w == "speed" && next == "up")
            || (matches!(w, "get" | "bring" | "keep" | "push" | "cut")
                && ws[i..].iter().take(ACTION_WINDOW).any(|x| x == "down"))
    };
    (0..ws.len())
        .filter(|&i| is_action(i))
        .any(|i| things.iter().any(|&j| i != j && near(i, j)))
}

/// "how many customers can I handle before the crowd fills", "what is our capacity", "how busy can we
/// get before it blocks", "how many can one checkout handle", "what is the limit".
fn asks_capacity(lower: &str, ws: &[String]) -> bool {
    let has = |ks: &[&str]| ks.iter().any(|k| lower.contains(k));
    let word = |ks: &[&str]| ws.iter().any(|w| ks.contains(&w.as_str()));
    let how = has(&["how many", "how much", "how busy", "how big", "how far"]);
    let staffing = word(&["open", "should", "need", "needs"]);
    word(&["capacity", "capacities"])
        || has(&[
            "how busy can",
            "how busy could",
            "the limit",
            "our limit",
            "most people",
            "most customers",
        ])
        || (how
            && word(&["before"])
            && word(&[
                "fill",
                "fills",
                "filling",
                "full",
                "block",
                "blocks",
                "blocked",
                "blocking",
                "reach",
                "reaches",
                "reaching",
                "overflow",
                "overflows",
                "spill",
                "spills",
                "jam",
                "jams",
                "clog",
                "clogs",
                "choke",
            ]))
        || (has(&["how many", "how much"])
            && word(&["can", "could"])
            && word(&[
                "handle",
                "take",
                "serve",
                "cope",
                "process",
                "hold",
                "fit",
                "support",
                "accommodate",
                "manage",
            ])
            && !staffing)
}

/// Keyword parser: numbers before people words, weekday names, times with open/close cues, "N min wait".
pub fn fallback(question: &str, today: &str) -> Intent {
    let ws = words(question);
    let lower = question.to_lowercase();
    let mut people = None;
    let mut weekday: Option<String> = None;
    let mut date: Option<String> = None;
    // a named day other than today (tomorrow, a weekday, a date): a planning question
    let mut other_day = false;
    let (mut open, mut close, mut target) = (None, None, None);
    let mut i = 0;
    while i < ws.len() {
        let w = ws[i].as_str();
        let next = ws.get(i + 1).map(String::as_str).unwrap_or("");
        let before = |k: usize| {
            i.checked_sub(k)
                .and_then(|j| ws.get(j))
                .map(String::as_str)
                .unwrap_or("")
        };
        // a clock time, with the word before it saying whether it opens or closes
        if let Some((t, used)) = time_at(&ws, i) {
            let cue = [before(1), before(2)];
            if cue
                .iter()
                .any(|c| matches!(*c, "open" | "opens" | "opening" | "from" | "start" | "starts" | "at"))
                && open.is_none()
                && !cue.iter().any(|c| matches!(*c, "close" | "closes" | "closing"))
            {
                open = Some(t);
            } else if cue.iter().any(|c| {
                matches!(
                    *c,
                    "close" | "closes" | "closing" | "until" | "till" | "til" | "to" | "by" | "end" | "ends"
                )
            }) && close.is_none()
            {
                close = Some(t);
            }
            i += used;
            continue;
        }
        if w == "today" {
            date = Some(today.to_string());
        } else if w == "tomorrow" {
            date = add_days(today, 1);
            other_day = true;
        } else if w == "yesterday" {
            date = add_days(today, -1);
            other_day = true;
        } else if parse_date(w).is_some() {
            date = Some(w.to_string());
            other_day = true;
        } else if let Some(d) = weekday_word(w) {
            weekday.get_or_insert_with(|| d.to_string());
            other_day = true;
        } else if let Some(n) = count_word(w) {
            let after_people = PEOPLE_WORDS.contains(&next);
            let expecting = [
                "expect",
                "expecting",
                "expected",
                "about",
                "around",
                "roughly",
                "approx",
            ]
            .iter()
            .any(|c| before(1) == *c || before(2) == *c);
            if people.is_none()
                && (after_people || (expecting && !matches!(next, "min" | "mins" | "minute" | "minutes")))
            {
                people = Some(n);
            }
            if matches!(next, "min" | "mins" | "minute" | "minutes") && target.is_none() {
                let near = (i.saturating_sub(4)..(i + 5).min(ws.len())).any(|j| {
                    matches!(
                        ws[j].as_str(),
                        "wait" | "waiting" | "waits" | "queue" | "line" | "under" | "within" | "below"
                    )
                });
                if near {
                    target = Some(f64::from(n));
                }
            }
        }
        i += 1;
    }
    if weekday.is_none()
        && let Some(d) = date.as_deref().and_then(weekday_of)
    {
        weekday = Some(d.to_string());
    }
    let has = |ks: &[&str]| ks.iter().any(|k| lower.contains(k));
    // a head count, a named day or "expect" makes it a planning question, never advice or capacity
    let planning = people.is_some() || other_day || has(&["expect", "tomorrow", "yesterday"]);
    let how_many = has(&["how many"]);
    let capacity = !planning && asks_capacity(&lower, &ws);
    let advise = !planning && !how_many && (has(&ADVISE_PHRASES) || action_on_thing(&ws));
    let kind = if has(&["kiosk"]) {
        Kind::Kiosks
    } else if has(&["layout", "rearrange", "floor plan", "floorplan"]) {
        Kind::Layout
    } else if has(&[
        "closing",
        "close the line",
        "stop the line",
        "last customer",
        "cut off",
        "cut-off",
        "cutoff",
        "closes at",
        "close at",
    ]) {
        Kind::Closing
    } else if capacity {
        Kind::Capacity
    } else if advise {
        Kind::Advise
    } else if has(&["move the"]) {
        Kind::Layout
    } else if has(&["checkout", "cashier", "staff", "till", "lanes", "counters", "gates"]) {
        Kind::Staffing
    } else if has(&[
        "expect",
        "busy",
        "crowd",
        "how many people",
        "visitors",
        "customers",
        "people",
    ]) {
        Kind::ExpectedCrowd
    } else {
        Kind::Other
    };
    Intent {
        kind,
        expected_people: people,
        date,
        weekday,
        open: open.map(fmt_clock),
        close: close.map(fmt_clock),
        target_wait_min: target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-09"; // a Wednesday

    #[test]
    fn keyword_parser_reads_people_weekday_and_hours() {
        let i = fallback(
            "I expect 500 people on Saturday, open 9am to 9pm. How many checkouts should I open to keep the wait under 3 minutes?",
            TODAY,
        );
        assert_eq!(i.kind, Kind::Staffing);
        assert_eq!(i.expected_people, Some(500));
        assert_eq!(i.weekday.as_deref(), Some("sat"));
        assert_eq!((i.open.as_deref(), i.close.as_deref()), (Some("09:00"), Some("21:00")));
        assert_eq!(i.target_wait_min, Some(3.0));
        assert_eq!(i.date, None);
    }

    #[test]
    fn today_tomorrow_and_dates_give_a_weekday() {
        let i = fallback("I expect 1,200 visitors today", TODAY);
        assert_eq!((i.kind, i.expected_people), (Kind::ExpectedCrowd, Some(1200)));
        assert_eq!((i.date.as_deref(), i.weekday.as_deref()), (Some(TODAY), Some("wed")));
        let i = fallback("what will tomorrow look like, maybe 2k people?", TODAY);
        assert_eq!(
            (i.date.as_deref(), i.weekday.as_deref()),
            (Some("2026-12-10"), Some("thu"))
        );
        assert_eq!(i.expected_people, Some(2000));
        let i = fallback("how busy is 2026-12-12?", TODAY);
        assert_eq!(i.weekday.as_deref(), Some("sat"));
    }

    #[test]
    fn closing_kiosks_layout_and_other() {
        let i = fallback("When should I stop the line before we close at 8:30pm?", TODAY);
        assert_eq!(i.kind, Kind::Closing);
        assert_eq!(i.close.as_deref(), Some("20:30"));
        assert_eq!(fallback("Would two kiosks help?", TODAY).kind, Kind::Kiosks);
        assert_eq!(fallback("Should I rearrange the layout?", TODAY).kind, Kind::Layout);
        let i = fallback("tell me a joke", TODAY);
        assert_eq!((i.kind, i.expected_people, i.weekday), (Kind::Other, None, None));
        // times are not people: "9am" and "12:30" must not become a head count
        assert_eq!(
            fallback("we open at 9am and expect to close at 12:30", TODAY).expected_people,
            None
        );
    }

    #[test]
    fn what_to_do_questions_are_advice_without_the_ai() {
        for q in [
            "How do we reduce the crowd?",
            "the line is too long, what should I do",
            "how do I clear the walkway",
            "We are quiet. What can we do?",
            "can I free a cashier?",
            "what should I do now?",
            "Can I close a counter?",
        ] {
            assert_eq!(fallback(q, TODAY).kind, Kind::Advise, "{q}");
        }
        // planning questions keep their own kinds
        assert_eq!(
            fallback("I expect 500 people today, how many checkouts should I open?", TODAY).kind,
            Kind::Staffing
        );
        assert_eq!(
            fallback("how busy will the crowd be tomorrow?", TODAY).kind,
            Kind::ExpectedCrowd
        );
        assert_eq!(
            fallback("When should we close the line tonight?", TODAY).kind,
            Kind::Closing
        );
        assert_eq!(fallback("How many checkouts at 12:30?", TODAY).kind, Kind::Staffing);
    }

    #[test]
    fn what_to_do_phrasings_reach_advise_by_meaning() {
        for q in [
            "how do i clear up the crowd",
            "how do I clear the crowd?",
            "How do we reduce the crowd?",
            "the crowd is building, how do I fix it",
            "get this line down",
            "can you help me shorten the queue",
            "how can I ease the congestion at the entrance",
            "how do I sort out the queue",
            "we need to deal with the crowd at the walkway",
            "how do i get rid of the jam",
            "how can I speed up the line",
            "what's the best way to cut the wait",
            "the walkway is blocked, how can I unblock it",
            "how do i manage this crowd",
            "how can we lower the wait",
            "help me thin out the crowd",
            "how do I control the queue",
            "the aisle is packed, how do I free it up",
            "how do I move the crowd along",
            "how do I clear up the crowd today?",
            "the queue is long: how do I fix that",
            "how do I shrink the line",
        ] {
            assert_eq!(fallback(q, TODAY).kind, Kind::Advise, "{q}");
        }
    }

    #[test]
    fn planning_and_other_questions_do_not_become_advise() {
        for (q, kind) in [
            ("how busy will the crowd be tomorrow?", Kind::ExpectedCrowd),
            (
                "I expect 500 people today, how do I clear the queue?",
                Kind::ExpectedCrowd,
            ),
            ("How busy will it be on Saturday?", Kind::ExpectedCrowd),
            ("how big will the crowd be?", Kind::ExpectedCrowd),
            ("how many people are expected today", Kind::ExpectedCrowd),
            ("When should we close the line tonight?", Kind::Closing),
            (
                "how many checkouts should I open to cut the wait to 3 minutes?",
                Kind::Staffing,
            ),
            (
                "I expect 500 people today, how many checkouts should I open?",
                Kind::Staffing,
            ),
            ("How many checkouts at 12:30?", Kind::Staffing),
            ("Would two kiosks help the line?", Kind::Kiosks),
            ("Should I rearrange the layout to clear the walkway?", Kind::Layout),
            ("tell me a joke", Kind::Other),
        ] {
            assert_eq!(fallback(q, TODAY).kind, kind, "{q}");
        }
        // an action word alone, or a thing word alone, is not an action question
        assert_ne!(fallback("the line moves slowly", TODAY).kind, Kind::Advise);
        assert_ne!(fallback("what is a long wait?", TODAY).kind, Kind::Advise);
    }

    #[test]
    fn capacity_phrasings_are_capacity_not_a_forecast() {
        for q in [
            "how many customers can I handle before the crowd fills",
            "at what capacity of people can i handle before the crowd fills",
            "at what capacity of people can i handle before the crowd fills",
            "how many customers can we handle before the walkway blocks?",
            "how many people before the line reaches the walkway",
            "what is our capacity",
            "what is our capacity right now?",
            "how busy can we get before it blocks",
            "how many can one checkout handle",
            "what is the limit",
            "how many people can the floor take before the queue blocks the walkway?",
            "how many customers can we serve a minute",
            "how much can we cope with before the line jams the aisle",
            "what's our limit before the entrance is blocked",
            "how many customers can this gate handle?",
            "how many visitors can I handle before the line overflows",
        ] {
            assert_eq!(fallback(q, TODAY).kind, Kind::Capacity, "{q}");
        }
        // a head count or a day makes it a forecast question again
        for q in [
            "how many people can we handle if I expect 500 people today",
            "how busy will it be tomorrow",
            "how many checkouts should I open to handle the crowd",
        ] {
            assert_ne!(fallback(q, TODAY).kind, Kind::Capacity, "{q}");
        }
    }

    #[test]
    fn a_model_reply_can_name_the_capacity_kind() {
        let i = from_model_text(r#"{"kind":"capacity","expected_people":null}"#).unwrap();
        assert_eq!(i.kind, Kind::Capacity);
        let i = from_model_text(
            "```json
{\"kind\": \"Capacity\"}
```",
        )
        .unwrap();
        assert_eq!(i.kind, Kind::Capacity);
        assert!(INTENT_PROMPT.contains("capacity") && INTENT_PROMPT.contains("planning question"));
    }

    #[test]
    fn a_model_reply_can_name_the_advise_kind() {
        let i = from_model_text(r#"{"kind":"advise","expected_people":null,"weekday":null}"#).unwrap();
        assert_eq!(i.kind, Kind::Advise);
        let i = from_model_text(
            "```json
{\"kind\": \"Advise\"}
```",
        )
        .unwrap();
        assert_eq!(i.kind, Kind::Advise);
    }

    #[test]
    fn model_json_is_validated() {
        let ok = r#"```json
{"kind":"staffing","expected_people":500,"date":null,"weekday":"Wednesday","open":"9:00","close":"21:00","target_wait_min":3}
```"#;
        let i = from_model_text(ok).unwrap();
        assert_eq!(
            (i.kind, i.expected_people, i.weekday.as_deref()),
            (Kind::Staffing, Some(500), Some("wed"))
        );
        assert_eq!((i.open.as_deref(), i.close.as_deref()), (Some("09:00"), Some("21:00")));
        for bad in [
            "not json",
            r#"{"kind":"weather"}"#,
            r#"{"kind":"staffing","expected_people":-5}"#,
            r#"{"kind":"staffing","expected_people":12.5}"#,
            r#"{"kind":"staffing","date":"2026-02-30"}"#,
            r#"{"kind":"staffing","weekday":"someday"}"#,
            r#"{"kind":"staffing","weekday":"weekend"}"#,
            r#"{"kind":"staffing","open":"25:00"}"#,
            r#"{"kind":"staffing","target_wait_min":"soon"}"#,
            r#"{"expected_people":5}"#,
        ] {
            assert!(from_model_text(bad).is_none(), "{bad}");
        }
    }
}
