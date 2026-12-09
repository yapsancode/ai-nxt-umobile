//! Step 2 of Ask HY4: no AI. Build the day's arrival curve from the history profile, run the seeded
//! planner for each staffing level and return the numbers as one JSON value.
//!
//! Same question + same history = same `result`: the curve is arithmetic on the stored days, the
//! runs are seeded (the planner starts a fresh floor on seed 42), and nothing in the result is a
//! timing or a date-of-now.
//!
//! Until the engine takes an arrival curve (a later wave), the busiest 15 minutes of the scaled
//! curve are run as steady `customers_per_min` on a fresh floor, once per number of open checkouts.

use super::intent::{Intent, Kind, fmt_clock, parse_clock};
use crate::history::{DayFilter, HistoryStore, WINDOW_MIN, profile_of, weekday_of};
use serde_json::{Value, json};
use sim::layout::SimLayout;
use sim::par::par_map;
use sim::plan::{CheckoutPlan, PlanRequest, PlanSummary, try_plan};
use space::Space;

/// Longest wait counted as fine when the question names none (an assumption, said in the result).
const DEFAULT_TARGET_MIN: f64 = 3.0;
/// Minutes the walkway may be crowded or blocked in the busiest 15 minutes before a staffing level is not fine.
const WALKWAY_OK_MIN: f64 = 1.0;
/// Assumed opening hours when there is no history to read them from.
const DEFAULT_OPEN: &str = "09:00";

pub struct Computed {
    /// What went in (contract `inputs_used`).
    pub inputs_used: Value,
    /// What came out; HY4 may only quote numbers from here.
    pub result: Value,
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub fn mmss(s: f64) -> String {
    let s = s.max(0.0).round() as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The day's arrivals per window (people joining a checkout line), from the profile.
struct Curve {
    start_min: u32,
    counts: Vec<f64>,
    source: &'static str,
    days_used: usize,
    synthetic: bool,
    weekday: String,
    note: Option<String>,
}

fn curve_for(space: &Space, store: Option<&HistoryStore>, it: &Intent) -> Result<Curve, String> {
    let wanted = match (it.weekday.as_deref(), it.date.as_deref().and_then(weekday_of)) {
        (Some(w), _) | (None, Some(w)) => DayFilter::parse(w).unwrap_or(DayFilter::Any),
        _ => DayFilter::Any,
    };
    let mut days = store
        .map(|s| s.days(&space.id, None, None, &wanted))
        .unwrap_or_default();
    let mut note = None;
    let mut used = wanted.clone();
    if days.is_empty() && wanted != DayFilter::Any {
        days = store
            .map(|s| s.days(&space.id, None, None, &DayFilter::Any))
            .unwrap_or_default();
        used = DayFilter::Any;
        if !days.is_empty() {
            note = Some(format!(
                "No {} days in the history, so all days were used.",
                wanted.words()
            ));
        }
    }
    if days.is_empty() {
        // no history: a flat day at the site's usual rate (an assumption)
        let rate = sim::Controls::for_space(space).checkout_per_min;
        return Ok(Curve {
            start_min: parse_clock(DEFAULT_OPEN).unwrap_or(540),
            counts: vec![rate * f64::from(WINDOW_MIN); 48],
            source: "assumed",
            days_used: 0,
            synthetic: false,
            weekday: wanted.words(),
            note: Some("No history for this site: a flat day at the usual rate is assumed.".into()),
        });
    }
    let p = profile_of(&space.id, &used, &days);
    Ok(Curve {
        start_min: parse_clock(&p.start).unwrap_or(540),
        counts: p.mean_arrivals_per_15,
        source: "history",
        days_used: p.days_used,
        synthetic: p.synthetic,
        weekday: used.words(),
        note,
    })
}

/// Staffed checkout ids in plan order.
fn staffed_ids(space: &Space) -> Result<Vec<String>, String> {
    let l = SimLayout::try_for_space(space)?;
    Ok(l.lane_ids.iter().take(l.n_staffed).cloned().collect())
}

/// One 15-minute run with the first `n` staffed checkouts open, from an empty floor.
fn run_with(space: &Space, ids: &[String], n: usize, per_min: f64) -> Result<PlanSummary, String> {
    let req = PlanRequest {
        minutes: f64::from(WINDOW_MIN),
        customers_per_min: Some(per_min),
        checkouts: Some(
            ids.iter()
                .enumerate()
                .map(|(i, id)| CheckoutPlan {
                    id: id.clone(),
                    open: i < n,
                    service_s: None,
                    at_s: Some(0.0),
                })
                .collect(),
        ),
        ..PlanRequest::default()
    };
    try_plan(space, None, &req).map(|r| r.suggested.summary)
}

fn level_word(l: sim::plan::Level) -> String {
    serde_json::to_value(l)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Run every staffing level at `per_min`; one entry per number of open checkouts.
fn staffing_table(space: &Space, per_min: f64, target_s: f64, close: Option<u32>) -> Result<Vec<Value>, String> {
    let ids = staffed_ids(space)?;
    let ns: Vec<usize> = (1..=ids.len().max(1)).collect();
    let runs = par_map(&ns, |&n| run_with(space, &ids, n, per_min));
    let mut out = Vec::new();
    for (n, run) in ns.iter().zip(runs) {
        let s = run?;
        let mut row = json!({
            "checkouts_open": n,
            "avg_wait_s": s.avg_wait_s,
            "avg_wait": mmss(s.avg_wait_s),
            "peak_queue": s.peak_queue,
            "walkway_blocked_min": s.blocked_min,
            "worst_entrance": level_word(s.worst_entrance),
            "gave_up": s.gave_up,
            // the wait is within the target AND the walkway is not blocked for more than a minute
            "meets_target": s.avg_wait_s <= target_s && s.blocked_min <= WALKWAY_OK_MIN,
        });
        if let Some(c) = close {
            // people already in line at closing need about their wait to be served
            let stop = c.saturating_sub((s.avg_wait_s / 60.0).ceil() as u32);
            row["stop_new_joiners_at"] = json!(fmt_clock(stop));
        }
        out.push(row);
    }
    Ok(out)
}

fn recommended(rows: &[Value]) -> (usize, bool) {
    match rows.iter().find(|r| r["meets_target"] == true) {
        Some(r) => (r["checkouts_open"].as_u64().unwrap_or(1) as usize, true),
        None => (rows.len().max(1), false),
    }
}

pub fn compute(space: &Space, store: Option<&HistoryStore>, it: &Intent) -> Result<Computed, String> {
    let c = curve_for(space, store, it)?;
    let open = it.open.as_deref().and_then(parse_clock).unwrap_or(c.start_min);
    let hist_end = c.start_min + c.counts.len() as u32 * WINDOW_MIN;
    let close = it
        .close
        .as_deref()
        .and_then(parse_clock)
        .unwrap_or(hist_end.min(24 * 60));
    if close <= open {
        return Err("The closing time must be after the opening time.".into());
    }
    // windows inside the hours asked about
    let mut win: Vec<(u32, f64)> = c
        .counts
        .iter()
        .enumerate()
        .map(|(i, v)| (c.start_min + i as u32 * WINDOW_MIN, *v))
        .filter(|(s, _)| *s >= open && s + WINDOW_MIN <= close)
        .collect();
    if win.is_empty() {
        return Err("The history has no windows inside those opening hours.".into());
    }
    let base_total: f64 = win.iter().map(|w| w.1).sum();
    let mut scale = 1.0;
    if let Some(p) = it.expected_people {
        if base_total <= 0.0 {
            return Err("The history has no arrivals to scale to your head count.".into());
        }
        scale = f64::from(p) / base_total;
        for w in &mut win {
            w.1 *= scale;
        }
    }
    let total: f64 = win.iter().map(|w| w.1).sum();
    let (peak_start, peak_count) = win
        .iter()
        .fold((win[0].0, win[0].1), |b, w| if w.1 > b.1 { *w } else { b });
    let peak_rate = r1(peak_count / f64::from(WINDOW_MIN));
    let last_rate = r1(win.last().map_or(0.0, |w| w.1) / f64::from(WINDOW_MIN));
    let target_min = it.target_wait_min.unwrap_or(DEFAULT_TARGET_MIN);
    let target_assumed = it.target_wait_min.is_none();

    let curve: Vec<f64> = win.iter().map(|w| r1(w.1)).collect();
    let basis = json!({
        "days_used": c.days_used,
        "synthetic": c.synthetic,
        "weekday": c.weekday,
        "source": c.source,
        "scaled_to_people": it.expected_people,
        "note": c.note,
    });
    let noun = SimLayout::try_for_space(space).map_or("checkout", |l| l.lane_noun());
    let site = json!({ "id": space.id, "name": space.name, "lane_noun": noun });
    let mut result = json!({
        "kind": it.kind,
        "site": site,
        "basis": basis,
        "hours": { "open": fmt_clock(open), "close": fmt_clock(close) },
        "expected_people": total.round() as u64,
        "window_min": WINDOW_MIN,
        "peak": { "start": fmt_clock(peak_start), "customers_per_min": peak_rate },
        "target_wait_min": target_min,
        "target_assumed": target_assumed,
    });
    let target_s = target_min * 60.0;
    match it.kind {
        Kind::ExpectedCrowd | Kind::Staffing => {
            let rows = staffing_table(space, peak_rate, target_s, None)?;
            let (n, meets) = recommended(&rows);
            result["staffing"] = Value::Array(rows);
            result["recommended_checkouts"] = json!(n);
            result["meets_target"] = json!(meets);
        }
        Kind::Closing => {
            let rows = staffing_table(space, last_rate, target_s, Some(close))?;
            let (n, meets) = recommended(&rows);
            result["last_window_customers_per_min"] = json!(last_rate);
            result["staffing"] = Value::Array(rows);
            result["recommended_checkouts"] = json!(n);
            result["meets_target"] = json!(meets);
        }
        // answered from the live floor in `advise.rs` and `capacity.rs`, never from the day's history
        Kind::Advise | Kind::Capacity | Kind::Kiosks | Kind::Layout => {
            result["supported"] = json!(false);
            result["note"] =
                json!("This build can compare checkout staffing only; kiosks and layouts are not simulated yet.");
        }
        Kind::Other => {
            result["supported"] = json!(false);
            result["note"] = json!(
                "I can answer questions about how busy it will be, how many checkouts to open and when to stop the line before closing."
            );
        }
    }
    let inputs_used = json!({
        "days_used": c.days_used,
        "synthetic": c.synthetic,
        "source": c.source,
        "weekday": c.weekday,
        "scale": r1(scale * 1000.0) / 1000.0,
        "profile": curve,
        "profile_start": fmt_clock(win[0].0),
        "window_min": WINDOW_MIN,
        "mean_total": r1(base_total),
        "note": c.note,
        "method": "busiest 15 minutes of the scaled profile as steady customers_per_min on a fresh floor, seeded, one run per number of open checkouts",
    });
    Ok(Computed { inputs_used, result })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{DaySummary, weekday_of};

    fn store_with(name: &str, days: &[(&str, bool, Vec<u32>)]) -> (HistoryStore, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("flowline-ask-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = HistoryStore::new(&dir);
        for (date, synthetic, arrivals) in days {
            store
                .write(&DaySummary {
                    site: "demo-concourse".into(),
                    date: date.to_string(),
                    weekday: weekday_of(date).unwrap().into(),
                    synthetic: *synthetic,
                    source: "generated".into(),
                    seed: Some(1),
                    start: "09:00".into(),
                    window_min: 15,
                    arrivals_per_15: arrivals.clone(),
                    arrivals: arrivals.iter().sum(),
                    served: arrivals.iter().sum(),
                    wait_mean_s: 20.0,
                    wait_p90_s: 40.0,
                    peak_queue: 3,
                    peak_at: "09:15".into(),
                    walkway_blocked_min: 0.0,
                    service_mean_s: 10.0,
                    staffing_per_15: vec![1; arrivals.len()],
                })
                .unwrap();
        }
        (store, dir)
    }

    fn intent(kind: Kind) -> Intent {
        Intent {
            kind,
            expected_people: None,
            date: None,
            weekday: None,
            open: None,
            close: None,
            target_wait_min: None,
        }
    }

    #[test]
    fn scaled_curve_totals_the_head_count_and_uses_matching_weekdays() {
        // two Wednesdays (12-02, 12-09) and a Saturday; windows 09:00-10:00
        let (store, dir) = store_with(
            "curve",
            &[
                ("2026-12-02", true, vec![30, 60, 90, 60]),
                ("2026-12-09", true, vec![50, 60, 70, 60]),
                ("2026-12-05", true, vec![200, 200, 200, 200]),
            ],
        );
        let sp = Space::demo_concourse();
        let mut it = intent(Kind::ExpectedCrowd);
        it.weekday = Some("wed".into());
        it.expected_people = Some(400);
        let c = compute(&sp, Some(&store), &it).unwrap();
        // Wednesday mean 40,60,80,60 = 240; scaled to 400 -> factor 1.667
        assert_eq!(c.inputs_used["days_used"], 2);
        assert_eq!(c.inputs_used["synthetic"], true);
        let curve: Vec<f64> = c.inputs_used["profile"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        assert_eq!(curve, vec![66.7, 100.0, 133.3, 100.0]);
        assert_eq!(c.result["expected_people"], 400);
        assert_eq!(c.result["peak"]["start"], "09:30");
        assert_eq!(c.result["peak"]["customers_per_min"], 8.9);
        assert_eq!(c.result["basis"]["weekday"], "wed");
        let _ = std::fs::remove_dir_all(dir);
    }
}
