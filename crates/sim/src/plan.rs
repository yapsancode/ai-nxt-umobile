//! Owner-facing planning: run the next N minutes under a named situation ("lunch rush, 30% busier")
//! with no action and with each possible response, taken when Flowline would raise it, and return
//! sampled floors so the dashboard can replay them side by side.

use crate::engine::{Controls, DT, ScenarioEvent, Sim, clock_of};
use crate::par::{Instant, par_map};
use crate::score;
use proto::{AlertLevel, Los, WhatIfId};
use serde::{Deserialize, Serialize};
use space::Space;

const RESPONSE_S: f64 = 60.0;
const SAMPLE_S: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    Live,
    Fresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Situation {
    AsNow,
    Normal,
    LunchRush,
    Weekend,
    SaleDay,
    BusGroup,
    StaffBreak,
}

impl Situation {
    pub fn label(self) -> &'static str {
        match self {
            Situation::AsNow => "Today's current demand",
            Situation::Normal => "Normal weekday",
            Situation::LunchRush => "Lunch rush",
            Situation::Weekend => "Weekend",
            Situation::SaleDay => "Sale day",
            Situation::BusGroup => "Tour group arrives",
            Situation::StaffBreak => "Cashier on break",
        }
    }

    /// Customers heading to the till per minute at minute `m`, before scaling.
    fn checkout(self, m: f64, now: f64) -> f64 {
        match self {
            Situation::AsNow => now,
            Situation::Normal => 4.5,
            Situation::LunchRush | Situation::StaffBreak => {
                if m < 5.0 {
                    6.0
                } else if m < 20.0 {
                    12.0
                } else {
                    7.0
                }
            }
            Situation::Weekend => 9.0,
            Situation::SaleDay => {
                if (10.0..14.0).contains(&m) {
                    14.0
                } else {
                    11.0
                }
            }
            Situation::BusGroup => {
                if (8.0..10.0).contains(&m) {
                    25.0
                } else {
                    5.0
                }
            }
        }
    }

    fn passers(self, now: f64) -> f64 {
        match self {
            Situation::AsNow => now,
            Situation::Normal => 15.0,
            Situation::LunchRush | Situation::StaffBreak => 20.0,
            Situation::Weekend => 24.0,
            Situation::SaleDay => 26.0,
            Situation::BusGroup => 18.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanRequest {
    pub from: From,
    pub situation: Situation,
    #[serde(default)]
    pub crowd_pct: f64,
    /// Staffed tills open at the start: 1 to the site's staffed tills (2 on the concourse).
    #[serde(default = "one")]
    pub lanes: u32,
    #[serde(default = "fifteen")]
    pub minutes: f64,
    #[serde(default)]
    pub service_s: Option<f64>,
    /// The owner's own change. When set, it is applied at `action_at_s` (default: straight away)
    /// instead of Flowline choosing the response and its timing.
    #[serde(default)]
    pub action: Option<WhatIfId>,
    #[serde(default)]
    pub action_at_s: Option<f64>,
}

fn one() -> u32 {
    1
}
fn fifteen() -> f64 {
    15.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Clear,
    Busy,
    Crowded,
    Blocked,
}

impl Level {
    pub fn of(l: Los) -> Level {
        match l {
            Los::A | Los::B => Level::Clear,
            Los::C => Level::Busy,
            Los::D => Level::Crowded,
            Los::E | Los::F => Level::Blocked,
        }
    }
    fn word(self) -> &'static str {
        match self {
            Level::Clear => "clear",
            Level::Busy => "busy",
            Level::Crowded => "crowded",
            Level::Blocked => "blocked",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanSample {
    pub t: f64,
    pub clock: String,
    pub queue: u32,
    pub walkway: f64,
    pub walkway_level: Level,
    pub entrance_level: Level,
    pub wait_s: f64,
    pub lanes_open: u32,
    pub people: Vec<[f64; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanSummary {
    pub blocked_min: f64,
    pub first_block_clock: Option<String>,
    pub avg_wait_s: f64,
    pub peak_queue: u32,
    pub worst_entrance: Level,
    pub extra_staff_min: f64,
    pub gave_up: u32,
    /// Seconds from the start after which the walkway stays below crowded until the end of the run
    /// (0 = never crowded; None = still crowded near the end).
    pub walkway_clear_from_s: Option<f64>,
    pub walkway_clear_clock: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanRun {
    pub label: String,
    pub action: WhatIfId,
    pub action_at_s: Option<f64>,
    pub samples: Vec<PlanSample>,
    pub summary: PlanSummary,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OtherOption {
    pub action: WhatIfId,
    pub label: String,
    pub summary: PlanSummary,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanResult {
    pub situation_label: String,
    pub demand_note: String,
    pub baseline: PlanRun,
    pub suggested: PlanRun,
    pub others: Vec<OtherOption>,
    pub verdict: String,
    pub computed_ms: f64,
}

fn mmss(s: f64) -> String {
    let s = s.max(0.0).round() as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn mins(m: f64) -> String {
    if m < 0.05 {
        "0 min".into()
    } else if m < 1.0 {
        format!("{:.0} s", m * 60.0)
    } else {
        format!("{m:.0} min")
    }
}

struct Spec {
    situation: Situation,
    scale: f64,
    minutes: f64,
    base_checkout: f64,
    base_passers: f64,
    /// The situations are written for the concourse; these scale them to the site (1 for "as now").
    site_checkout: f64,
    site_passers: f64,
}

impl Spec {
    fn checkout_at(&self, m: f64) -> f64 {
        self.situation.checkout(m, self.base_checkout) * self.scale * self.site_checkout
    }
    fn passers(&self) -> f64 {
        self.situation.passers(self.base_passers) * self.scale * self.site_passers
    }
}

/// Simulate one future. `action` is applied at `action_at` (seconds from the start), if any.
/// Returns the run and, for the baseline, the moment Flowline would have raised the response.
fn simulate(start: &Sim, spec: &Spec, action: WhatIfId, action_at: Option<f64>) -> (PlanRun, Option<f64>) {
    let mut s = start.clone();
    s.heat_enabled = false;
    let t0 = s.t();
    let ab0 = s.abandoned();
    s.blocked_s = 0.0;
    s.peak_queue = s.queue_len() as u32;
    let horizon = spec.minutes * 60.0;
    let step = DT * 2.0;
    let mut t = 0.0;
    let mut samples = vec![];
    let mut next_sample = 0.0;
    let mut applied = false;
    let mut broke = false;
    let mut first_block: Option<f64> = None;
    let mut trigger: Option<f64> = None;
    let mut worst_e = Level::Clear;
    let mut extra_staff = 0.0;
    let mut last_bad: Option<f64> = None;
    let start_open = s.lanes_open() as f64;
    while t <= horizon + 1e-9 {
        // demand follows the situation
        let m = t / 60.0;
        let want = spec.checkout_at(m);
        let pass = spec.passers();
        let c = s.controls();
        if (c.checkout_per_min - want).abs() > 1e-6 || (c.passers_per_min - pass).abs() > 1e-6 {
            let mut c = c.clone();
            c.checkout_per_min = want.max(0.0);
            c.passers_per_min = pass.max(0.0);
            s.set_controls(c);
        }
        if spec.situation == Situation::StaffBreak && !broke && t >= 6.0 * 60.0 {
            s.trigger(ScenarioEvent::StaffBreak);
            broke = true;
        }
        if let Some(at) = action_at
            && !applied
            && t >= at
        {
            s.apply_action(action);
            applied = true;
        }
        if t >= next_sample - 1e-9 {
            next_sample += SAMPLE_S;
            let snap = s.snapshot();
            samples.push(PlanSample {
                t: (t * 10.0).round() / 10.0,
                clock: snap.clock.clone(),
                queue: snap.queue.length,
                walkway: (snap.passage.density * 100.0).round() / 100.0,
                walkway_level: Level::of(snap.passage.los),
                entrance_level: Level::of(snap.entrance.los),
                wait_s: snap.queue.est_wait_s,
                lanes_open: snap.lanes_open,
                people: s.people_codes(),
            });
        }
        s.step(step);
        t += step;
        let p = s.passage_grade().los;
        if p >= Los::D {
            if first_block.is_none() {
                first_block = Some(s.t());
            }
            last_bad = Some(t);
        }
        worst_e = worst_e.max(Level::of(s.entrance_grade().los));
        extra_staff += step * (s.lanes_open() as f64 - start_open).max(0.0);
        if trigger.is_none()
            && (s.alert_level() >= AlertLevel::Alert || s.forecast().spill_in_s.is_some_and(|x| x < 120.0))
        {
            trigger = Some(t);
        }
        let _ = s.take_history();
    }
    let waits = s.waits_of_joiners_since(t0);
    let avg = if waits.is_empty() {
        0.0
    } else {
        waits.iter().sum::<f64>() / waits.len() as f64
    };
    // clear from the last crowded moment, if the run then stays clear for at least 30 s
    let clear_from = match last_bad {
        None => Some(0.0),
        Some(b) if t - b >= 30.0 => Some(((b + step) * 10.0).round() / 10.0),
        Some(_) => None,
    };
    let label = match (action, action_at) {
        (WhatIfId::DoNothing, _) | (_, None) => "If you do nothing".to_string(),
        (a, Some(at)) => format!("{} at {}", a.label(), &clock_of(t0 + at)[..5]),
    };
    let run = PlanRun {
        label,
        action,
        action_at_s: if action == WhatIfId::DoNothing { None } else { action_at },
        samples,
        summary: PlanSummary {
            blocked_min: (s.blocked_s / 60.0 * 10.0).round() / 10.0,
            first_block_clock: first_block.map(clock_of),
            avg_wait_s: avg.round(),
            peak_queue: s.peak_queue,
            worst_entrance: worst_e,
            extra_staff_min: (extra_staff / 60.0).round(),
            gave_up: s.abandoned() - ab0,
            walkway_clear_from_s: clear_from,
            walkway_clear_clock: clear_from.map(|c| clock_of(t0 + c)),
        },
    };
    (run, trigger)
}

fn clear_words(s: &PlanSummary) -> String {
    match (&s.walkway_clear_from_s, &s.walkway_clear_clock) {
        (Some(x), _) if *x < 0.05 => "walkway stays clear".into(),
        (Some(_), Some(c)) => format!("walkway clear from {}", &c[..5.min(c.len())]),
        _ => "walkway still crowded at the end".into(),
    }
}

/// Plain-words result of the owner's own change against doing nothing.
fn your_verdict(b: &PlanSummary, run: &PlanRun) -> String {
    let s = &run.summary;
    let mut parts = vec![format!("{} (without it: {})", clear_words(s), clear_words(b))];
    if (b.blocked_min - s.blocked_min).abs() >= 0.5 {
        parts.push(format!(
            "walkway blocked {} instead of {}",
            mins(s.blocked_min),
            mins(b.blocked_min)
        ));
    }
    if (b.avg_wait_s - s.avg_wait_s).abs() >= 15.0 {
        parts.push(format!(
            "average wait {} instead of {}",
            mmss(s.avg_wait_s),
            mmss(b.avg_wait_s)
        ));
    }
    if b.gave_up >= s.gave_up + 3 {
        parts.push(format!("{} fewer customers give up", b.gave_up - s.gave_up));
    } else if s.gave_up >= b.gave_up + 3 {
        parts.push(format!("{} more customers give up", s.gave_up - b.gave_up));
    }
    let mut v = format!("{}: {}.", run.label, parts.join("; "));
    if s.worst_entrance >= Level::Crowded {
        v.push_str(&format!(" Watch the entrance: it gets {}.", s.worst_entrance.word()));
    }
    v
}

/// Lower is better (see `crate::score`, shared with the live what-if).
fn plan_score(s: &PlanSummary) -> f64 {
    score::score(
        s.blocked_min * 60.0,
        s.avg_wait_s,
        s.gave_up as f64,
        s.extra_staff_min,
        s.worst_entrance >= Level::Crowded,
    )
}

/// Run a plan. `live` is the current floor (needed for `From::Live` and `Situation::AsNow`).
pub fn plan(space: &Space, live: Option<&Sim>, req: &PlanRequest) -> PlanResult {
    let started = Instant::now();
    let minutes = req.minutes.clamp(5.0, 30.0);
    let scale = (1.0 + req.crowd_pct.clamp(-50.0, 100.0) / 100.0).max(0.1);
    let site = Controls::for_space(space);
    let (base_checkout, base_passers) = live
        .map(|l| (l.controls().checkout_per_min, l.controls().passers_per_min))
        .unwrap_or((site.checkout_per_min, site.passers_per_min));
    let situation = if req.situation == Situation::AsNow && live.is_none() {
        Situation::Normal
    } else {
        req.situation
    };
    let site_layout = crate::layout::SimLayout::for_space(space);
    let max_tills = site_layout.n_staffed.max(1) as u32;
    let lanes = req.lanes.clamp(1, max_tills);
    let mut start = match (req.from, live) {
        (From::Live, Some(l)) => l.clone(),
        _ => {
            let c = Controls {
                seed: 42,
                tills: lanes.min(site.tills),
                ..site.clone()
            };
            let mut s = Sim::new(space.clone(), c);
            s.heat_enabled = false;
            s
        }
    };
    if let Some(sv) = req.service_s {
        let mut c = start.controls().clone();
        c.service_s = sv.clamp(3.0, 90.0);
        start.set_controls(c);
    }
    for i in 1..lanes as usize {
        start.open_lane_now(i);
    }
    let _ = start.take_history();
    let as_now = situation == Situation::AsNow;
    let spec = Spec {
        situation,
        scale,
        minutes,
        base_checkout,
        base_passers,
        site_checkout: if as_now { 1.0 } else { site_layout.demand_scale },
        site_passers: if as_now { 1.0 } else { site.passers_per_min / 18.0 },
    };

    let (baseline, trigger) = simulate(&start, &spec, WhatIfId::DoNothing, None);
    let mut candidates = vec![WhatIfId::FoldLine, WhatIfId::Reroute];
    if start.actions().contains(&WhatIfId::SingleLine) && !start.single_line() {
        candidates.push(WhatIfId::SingleLine);
    }
    if start.lanes_open() < start.max_tills() {
        candidates.insert(0, WhatIfId::OpenLane2);
    }
    let mine = req.action.filter(|&a| a != WhatIfId::DoNothing);
    if let Some(a) = mine
        && !candidates.contains(&a)
    {
        candidates.push(a);
    }
    let action_at = match req.action {
        Some(_) => Some(req.action_at_s.unwrap_or(0.0).clamp(0.0, minutes * 60.0)),
        None => trigger.map(|t| t + RESPONSE_S),
    };
    let runs: Vec<PlanRun> = match action_at {
        Some(at) if at < minutes * 60.0 => par_map(&candidates, |&a| simulate(&start, &spec, a, Some(at)).0),
        _ => vec![],
    };
    let best = runs
        .iter()
        .enumerate()
        .min_by(|a, b| {
            plan_score(&a.1.summary)
                .partial_cmp(&plan_score(&b.1.summary))
                .expect("finite")
        })
        .map(|(i, _)| i);
    let base_score = plan_score(&baseline.summary);
    // the owner's own change is always the one shown, however it scores
    let chosen = match (req.action, mine) {
        (Some(WhatIfId::DoNothing), _) => None,
        (_, Some(a)) => runs.iter().position(|r| r.action == a),
        _ => best.filter(|&i| plan_score(&runs[i].summary) < base_score - 30.0),
    };
    let (suggested, others) = match chosen {
        Some(i) => {
            let mut runs = runs;
            let s = runs.remove(i);
            let others = runs
                .into_iter()
                .map(|r| OtherOption {
                    action: r.action,
                    label: r.action.label().to_string(),
                    summary: r.summary,
                })
                .collect();
            (s, others)
        }
        _ => {
            let others = runs
                .into_iter()
                .map(|r| OtherOption {
                    action: r.action,
                    label: r.action.label().to_string(),
                    summary: r.summary,
                })
                .collect();
            (baseline.clone(), others)
        }
    };

    let n_open = start.lanes_open().max(1);
    let lanes_txt = {
        let tills = format!("{n_open} till{}", if n_open == 1 { "" } else { "s" });
        match site_layout.kinds.len() - site_layout.n_staffed {
            0 => tills,
            n => format!("{tills} + {n} self-checkouts"),
        }
    };
    let busy = if req.crowd_pct.abs() < 1.0 {
        String::new()
    } else if req.crowd_pct > 0.0 {
        format!(", {:.0}% busier", req.crowd_pct)
    } else {
        format!(", {:.0}% quieter", -req.crowd_pct)
    };
    let (lo, hi) = (0..=(minutes as i64))
        .map(|m| spec.checkout_at(m as f64))
        .fold((f64::MAX, 0.0_f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let cap = start.nominal_capacity_per_min();
    let demand_note = if (hi - lo).abs() < 0.5 {
        format!("About {hi:.0} customers a minute head to the till; {lanes_txt} can serve about {cap:.0} a minute.")
    } else {
        format!(
            "Customers heading to the till: {lo:.0} to {hi:.0} a minute; {lanes_txt} can serve about {cap:.0} a minute."
        )
    };
    let b = &baseline.summary;
    let verdict = if mine.is_some() {
        your_verdict(b, &suggested)
    } else if req.action == Some(WhatIfId::DoNothing) {
        format!(
            "If you do nothing: {}; walkway blocked {}; average wait {}; {} customers give up.",
            clear_words(b),
            mins(b.blocked_min),
            mmss(b.avg_wait_s),
            b.gave_up
        )
    } else if suggested.action == WhatIfId::DoNothing {
        if b.blocked_min < 0.1 && hi > cap + 0.5 && b.avg_wait_s >= 45.0 {
            // nothing drains above utilisation 1: say so instead of calling it fine
            format!(
                "The walkway stays clear for these {minutes:.0} minutes, but up to {hi:.0} customers a minute arrive against about {cap:.0} the tills can serve, so the line keeps growing (average wait {}). Staff another till before the rush.",
                mmss(b.avg_wait_s)
            )
        } else if b.blocked_min < 0.1 {
            format!(
                "No action needed: the walkway stays clear and the average wait is {}.",
                mmss(b.avg_wait_s)
            )
        } else {
            if hi > cap + 0.5 {
                format!(
                    "More customers than the tills can serve: up to {hi:.0} a minute against about {cap:.0}. The walkway is crowded or blocked for {} whatever the line does. Staff another till before the rush or speed up checkout.",
                    mins(b.blocked_min)
                )
            } else {
                format!(
                    "None of the responses helps much here: the walkway is crowded or blocked for {} either way.",
                    mins(b.blocked_min)
                )
            }
        }
    } else {
        let s = &suggested.summary;
        // only mention what really changes
        let mut gains = vec![];
        if b.blocked_min - s.blocked_min >= 0.5 {
            gains.push(format!(
                "walkway blocked {} instead of {}",
                mins(s.blocked_min),
                mins(b.blocked_min)
            ));
        }
        if b.avg_wait_s - s.avg_wait_s >= 15.0 {
            gains.push(format!(
                "average wait {} instead of {}",
                mmss(s.avg_wait_s),
                mmss(b.avg_wait_s)
            ));
        }
        if b.gave_up >= s.gave_up + 3 {
            gains.push(format!("{} fewer customers give up and leave", b.gave_up - s.gave_up));
        }
        if gains.is_empty() {
            gains.push("a small improvement overall".into());
        }
        let mut v = format!("{}: {}.", suggested.label, gains.join("; "));
        if s.blocked_min >= 1.0 {
            v.push_str(&format!(
                " The walkway is still crowded for about {} at the peak.",
                mins(s.blocked_min)
            ));
        }
        if s.worst_entrance >= Level::Crowded {
            v.push_str(&format!(
                " Watch the entrance: it gets {} for a while.",
                s.worst_entrance.word()
            ));
        }
        if suggested.action == WhatIfId::OpenLane2 {
            v.push_str(&format!(" Costs about {} staff-minutes.", s.extra_staff_min));
        }
        v
    };
    PlanResult {
        situation_label: format!("{}{busy}, {lanes_txt}", situation.label()),
        demand_note,
        baseline,
        suggested,
        others,
        verdict,
        computed_ms: (started.elapsed().as_secs_f64() * 1000.0).round(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(situation: Situation, crowd_pct: f64, lanes: u32) -> PlanRequest {
        PlanRequest {
            from: From::Fresh,
            situation,
            crowd_pct,
            lanes,
            minutes: 20.0,
            service_s: None,
            action: None,
            action_at_s: None,
        }
    }

    #[test]
    fn owners_own_change_is_run_straight_away() {
        let mut r = req(Situation::LunchRush, 30.0, 1);
        r.action = Some(WhatIfId::FoldLine);
        let p = plan(&Space::demo_concourse(), None, &r);
        assert_eq!(p.suggested.action, WhatIfId::FoldLine);
        assert_eq!(p.suggested.action_at_s, Some(0.0));
        assert!(p.verdict.contains("without it"), "{}", p.verdict);
        assert!(!p.others.is_empty());
        r.action = Some(WhatIfId::DoNothing);
        let p = plan(&Space::demo_concourse(), None, &r);
        assert_eq!(p.suggested.action, WhatIfId::DoNothing);
        assert!(p.verdict.starts_with("If you do nothing"), "{}", p.verdict);
        // a never-crowded run reports clear from the start
        let quiet = plan(&Space::demo_concourse(), None, &req(Situation::Normal, -40.0, 2));
        assert_eq!(quiet.baseline.summary.walkway_clear_from_s, Some(0.0));
    }

    #[test]
    #[ignore]
    fn debug_lane2_in_a_plan() {
        let mut s = Sim::new(
            Space::demo_concourse(),
            Controls {
                seed: 42,
                ..Controls::default()
            },
        );
        s.heat_enabled = false;
        let mut c = s.controls().clone();
        c.checkout_per_min = 12.0;
        c.passers_per_min = 20.0;
        s.set_controls(c);
        for k in 0..2400 {
            if k == 900 {
                s.apply_action(WhatIfId::OpenLane2);
            }
            s.step(DT * 2.0);
            if k % 150 == 0 {
                eprintln!("{} {}", s.clock(), s.debug_tills().replace('\n', " | "));
                let staff: Vec<_> = s.people_codes().into_iter().filter(|p| p[2] == 2.0).collect();
                eprintln!("   staff {staff:?}");
            }
        }
        for h in s.take_history() {
            if h.kind == "dispatch" {
                eprintln!("{} {}", h.clock, h.text);
            }
        }
    }

    #[test]
    fn quiet_day_needs_nothing() {
        let r = plan(&Space::demo_concourse(), None, &req(Situation::Normal, -30.0, 1));
        assert_eq!(r.suggested.action, WhatIfId::DoNothing, "{}", r.verdict);
        assert!(r.verdict.starts_with("No action needed"), "{}", r.verdict);
        assert_eq!(r.baseline.samples.len(), 601);
    }

    #[test]
    fn busier_lunch_rush_suggests_a_response_that_helps() {
        let r = plan(&Space::demo_concourse(), None, &req(Situation::LunchRush, 30.0, 1));
        assert_ne!(r.suggested.action, WhatIfId::DoNothing, "{}", r.verdict);
        assert!(
            r.suggested.summary.blocked_min < r.baseline.summary.blocked_min,
            "{}",
            r.verdict
        );
        assert!(r.suggested.action_at_s.is_some());
        assert!(!r.others.is_empty());
    }

    #[test]
    fn two_tills_from_the_start_handle_a_normal_rush() {
        let one = plan(&Space::demo_concourse(), None, &req(Situation::LunchRush, 0.0, 1));
        let two = plan(&Space::demo_concourse(), None, &req(Situation::LunchRush, 0.0, 2));
        assert!(two.baseline.summary.blocked_min < one.baseline.summary.blocked_min);
        assert!(two.situation_label.contains("2 tills"));
    }
    fn market_req(situation: Situation, lanes: u32) -> PlanRequest {
        PlanRequest {
            from: From::Fresh,
            situation,
            crowd_pct: 0.0,
            lanes,
            minutes: 15.0,
            service_s: None,
            action: None,
            action_at_s: None,
        }
    }

    #[test]
    fn supermarket_lunch_rush_overloads_three_tills_and_opening_one_helps() {
        let space = Space::demo_supermarket();
        let r = plan(&space, None, &market_req(Situation::LunchRush, 3));
        assert!(
            r.situation_label.contains("3 tills + 4 self-checkouts"),
            "{}",
            r.situation_label
        );
        assert!(r.baseline.summary.blocked_min >= 0.5, "{:?}", r.baseline.summary);
        assert_ne!(r.suggested.action, WhatIfId::DoNothing, "{}", r.verdict);
        assert!(r.suggested.summary.blocked_min < r.baseline.summary.blocked_min);
        let actions: Vec<WhatIfId> = r.others.iter().map(|o| o.action).collect();
        assert!(
            [r.suggested.action]
                .iter()
                .chain(&actions)
                .any(|a| *a == WhatIfId::OpenLane2),
            "open another till is always weighed"
        );
        assert!(
            [r.suggested.action]
                .iter()
                .chain(&actions)
                .any(|a| *a == WhatIfId::SingleLine),
            "one shared line is weighed at the supermarket"
        );
        // the owner's own change: one more till straight away
        let mut mine = market_req(Situation::LunchRush, 3);
        mine.action = Some(WhatIfId::OpenLane2);
        let m = plan(&space, None, &mine);
        assert_eq!(m.suggested.action, WhatIfId::OpenLane2);
        assert!(
            m.suggested.summary.avg_wait_s < m.baseline.summary.avg_wait_s - 15.0,
            "{}",
            m.verdict
        );
        // more tills at the start clear the walkway: the whole point of staffing up
        let five = plan(&space, None, &market_req(Situation::LunchRush, 5));
        assert!(five.baseline.summary.blocked_min < r.baseline.summary.blocked_min + 1e-9);
        assert!(five.baseline.summary.avg_wait_s < r.baseline.summary.avg_wait_s - 30.0);
        // more tills than the store has are capped, and a quiet day needs nothing
        let capped = plan(&space, None, &market_req(Situation::Normal, 99));
        assert!(capped.situation_label.contains("6 tills"), "{}", capped.situation_label);
        assert_eq!(capped.suggested.action, WhatIfId::DoNothing);
    }

    #[test]
    fn overload_without_a_blocked_walkway_is_still_called_out() {
        let r = plan(&Space::demo_supermarket(), None, &market_req(Situation::Weekend, 4));
        assert!(r.baseline.summary.avg_wait_s >= 45.0, "{:?}", r.baseline.summary);
        assert!(r.verdict.contains("Staff another till"), "{}", r.verdict);
    }
}
