//! Owner-facing planning: run the next N minutes under a named situation ("lunch rush, 30% busier")
//! with no action and with each possible response, taken when Flowline would raise it, and return
//! sampled floors so the dashboard can replay them side by side.

use crate::engine::{CheckoutPatch, CheckoutState, Controls, DT, LineMode, ScenarioEvent, Sim, clock_of};
use crate::par::{Instant, par_map};
use crate::score;
use proto::{AlertLevel, Los, WhatIfId};
use serde::{Deserialize, Serialize};
use space::LaneKind;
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

fn live() -> From {
    From::Live
}
fn normal() -> Situation {
    Situation::Normal
}

/// Things that happen during a panel-mode run (contract `PlanEventKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanEventKind {
    /// ~25 extra customers over 2 min.
    TourGroup,
    /// Arrivals ramp to double over 5 min and stay.
    LunchRush,
    /// The first open staffed checkout closes for 2 min.
    CashierBreak,
    /// 6 people stand in the walkway for 90 s.
    GroupInWalkway,
}

impl PlanEventKind {
    fn words(self) -> &'static str {
        match self {
            PlanEventKind::TourGroup => "tour group",
            PlanEventKind::LunchRush => "lunch rush",
            PlanEventKind::CashierBreak => "cashier break",
            PlanEventKind::GroupInWalkway => "group stops in the walkway",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanEvent {
    pub kind: PlanEventKind,
    pub at_s: f64,
}

/// The owner's wanted state of one checkout from `at_s` (contract `CheckoutPlan`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckoutPlan {
    pub id: String,
    pub open: bool,
    #[serde(default)]
    pub service_s: Option<f64>,
    #[serde(default)]
    pub at_s: Option<f64>,
}

/// The state a plan started from (contract `PlanStart`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanStart {
    pub clock: String,
    pub customers_per_min: f64,
    pub passers_per_min: f64,
    pub checkouts: Vec<CheckoutState>,
    pub line: LineMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanRequest {
    #[serde(default = "live")]
    pub from: From,
    #[serde(default = "normal")]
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
    // ---- control panel mode: present `checkouts` or `line` and the request is a panel request ----
    /// Customers heading to the checkouts per minute (absolute). Default: as copied or the site default.
    #[serde(default)]
    pub customers_per_min: Option<f64>,
    /// People walking through the walkway per minute. Default: as copied or the site default.
    #[serde(default)]
    pub passers_per_min: Option<f64>,
    #[serde(default)]
    pub events: Vec<PlanEvent>,
    #[serde(default)]
    pub checkouts: Option<Vec<CheckoutPlan>>,
    #[serde(default)]
    pub line: Option<LineMode>,
    #[serde(default)]
    pub line_at_s: Option<f64>,
}

impl Default for PlanRequest {
    fn default() -> Self {
        PlanRequest {
            from: From::Fresh,
            situation: Situation::Normal,
            crowd_pct: 0.0,
            lanes: 1,
            minutes: 15.0,
            service_s: None,
            action: None,
            action_at_s: None,
            customers_per_min: None,
            passers_per_min: None,
            events: vec![],
            checkouts: None,
            line: None,
            line_at_s: None,
        }
    }
}

impl PlanRequest {
    /// Panel mode: the owner changes checkouts and/or the line instead of picking a stock response.
    pub fn is_panel(&self) -> bool {
        self.checkouts.is_some() || self.line.is_some()
    }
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
    /// Always present: the state the plan started from.
    pub start: PlanStart,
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
    panel: Option<Panel>,
}

/// Panel mode: absolute demand plus events, the same in both futures.
struct Panel {
    customers: f64,
    passers: f64,
    events: Vec<PlanEvent>,
}

impl Panel {
    /// Customers per minute to the checkouts at time `t` (events add to the base demand).
    fn customers_at(&self, t: f64) -> f64 {
        let mut v = self.customers;
        for e in &self.events {
            match e.kind {
                PlanEventKind::TourGroup if t >= e.at_s && t < e.at_s + 120.0 => v += 12.5,
                PlanEventKind::LunchRush if t >= e.at_s => {
                    // ramps to double over 5 min, in steps of 25 s so the arrival clock is not reset every tick
                    let ramp = (((t - e.at_s) / 300.0).clamp(0.0, 1.0) * 12.0).floor() / 12.0;
                    v += self.customers * ramp;
                }
                _ => {}
            }
        }
        v
    }
}

/// A change the owner makes at a time in "Your change".
#[derive(Clone, Debug)]
struct Timed {
    at_s: f64,
    patches: Vec<CheckoutPatch>,
    line: Option<LineMode>,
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
    simulate_with(start, spec, action, action_at, &[], None)
}

/// `simulate`, plus the owner's timed panel changes and an explicit label for the run.
fn simulate_with(
    start: &Sim,
    spec: &Spec,
    action: WhatIfId,
    action_at: Option<f64>,
    timed: &[Timed],
    label: Option<String>,
) -> (PlanRun, Option<f64>) {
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
    let mut next_event = 0;
    let mut next_timed = 0;
    while t <= horizon + 1e-9 {
        // demand follows the situation (or the panel's numbers and events)
        let m = t / 60.0;
        let (want, pass) = match &spec.panel {
            Some(p) => (p.customers_at(t), p.passers),
            None => (spec.checkout_at(m), spec.passers()),
        };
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
            // Panel mode compares every future on the same customers (common random numbers);
            // the older planner keeps its original behaviour so its published numbers don't move.
            if spec.panel.is_some() {
                s.apply_action_keep_arrivals(action);
            } else {
                s.apply_action(action);
            }
            applied = true;
        }
        if let Some(p) = &spec.panel {
            while next_event < p.events.len() && t >= p.events[next_event].at_s {
                match p.events[next_event].kind {
                    PlanEventKind::CashierBreak => s.break_first_open(120.0),
                    PlanEventKind::GroupInWalkway => s.group_in_walkway(6, 90.0),
                    // demand events are part of `customers_at`
                    PlanEventKind::TourGroup | PlanEventKind::LunchRush => {}
                }
                next_event += 1;
            }
        }
        while next_timed < timed.len() && t >= timed[next_timed].at_s {
            let ch = &timed[next_timed];
            if !ch.patches.is_empty()
                && let Ok(c) = s.controls_with_patches(&ch.patches)
                && c != *s.controls()
            {
                s.set_controls_keep_arrivals(c);
            }
            if let Some(mode) = ch.line
                && let Ok(c) = s.controls_with_line(mode)
                && c != *s.controls()
            {
                s.set_controls_keep_arrivals(c);
            }
            next_timed += 1;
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
    let label = label.unwrap_or_else(|| match (action, action_at) {
        (WhatIfId::DoNothing, _) | (_, None) => "If you do nothing".to_string(),
        (a, Some(at)) => format!("{} at {}", a.label(), &clock_of(t0 + at)[..5]),
    });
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
    if (b.blocked_min - s.blocked_min).abs() >= 0.5 && mins(s.blocked_min) != mins(b.blocked_min) {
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

/// Check a panel-mode request against the floor it starts from. Messages are plain owner words.
pub fn validate_panel(start: &Sim, req: &PlanRequest) -> Result<(), String> {
    let num = |v: Option<f64>, what: &str| match v {
        Some(x) if !x.is_finite() || !(0.0..=500.0).contains(&x) => {
            Err(format!("{what} must be a number between 0 and 500 a minute."))
        }
        _ => Ok(()),
    };
    num(req.customers_per_min, "Customers to checkout")?;
    num(req.passers_per_min, "People walking past")?;
    let secs = |v: f64, what: &str| {
        if v.is_finite() && v >= 0.0 {
            Ok(())
        } else {
            Err(format!("{what} must be 0 or more seconds from the start."))
        }
    };
    for e in &req.events {
        secs(e.at_s, "An event time")?;
    }
    if let Some(v) = req.line_at_s {
        secs(v, "The time of the line change")?;
    }
    if let Some(LineMode::Shared) = req.line {
        start.controls_with_line(LineMode::Shared)?;
    }
    for ch in req.checkouts.iter().flatten() {
        if let Some(v) = ch.at_s {
            secs(v, "The time of a checkout change")?;
        }
        if let Some(v) = ch.service_s
            && (!v.is_finite() || v <= 0.0)
        {
            return Err("Seconds per customer must be above 0.".into());
        }
    }
    // walk through the open/close changes in time order: every id exists and at least one staffed
    // checkout stays open at all times
    let mut probe = start.clone();
    probe.heat_enabled = false;
    let c = probe.controls_with_patches(&service_patches(req))?;
    probe.set_controls(c);
    for ch in timed_changes(req) {
        let c = probe.controls_with_patches(&ch.patches)?;
        probe.set_controls(c);
    }
    Ok(())
}

/// Seconds per customer set in the request (a condition of both futures).
fn service_patches(req: &PlanRequest) -> Vec<CheckoutPatch> {
    req.checkouts
        .iter()
        .flatten()
        .filter(|c| c.service_s.is_some())
        .map(|c| CheckoutPatch {
            id: c.id.clone(),
            open: None,
            service_s: c.service_s,
        })
        .collect()
}

/// The owner's open/close changes and line change, grouped by time.
fn timed_changes(req: &PlanRequest) -> Vec<Timed> {
    fn slot(out: &mut Vec<Timed>, t: f64) -> usize {
        let t = if t.is_finite() { t.max(0.0) } else { 0.0 };
        match out.iter().position(|x| (x.at_s - t).abs() < 1e-9) {
            Some(i) => i,
            None => {
                out.push(Timed {
                    at_s: t,
                    patches: vec![],
                    line: None,
                });
                out.len() - 1
            }
        }
    }
    let mut out: Vec<Timed> = vec![];
    for c in req.checkouts.iter().flatten() {
        let i = slot(&mut out, c.at_s.unwrap_or(0.0));
        out[i].patches.push(CheckoutPatch {
            id: c.id.clone(),
            open: Some(c.open),
            service_s: None,
        });
    }
    if let Some(mode) = req.line {
        let i = slot(&mut out, req.line_at_s.unwrap_or(0.0));
        out[i].line = Some(mode);
    }
    out.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    out
}

/// The label of the owner's change: "Open Checkout 2 at 12:36 · fold the line".
fn change_label(start: &Sim, t0: f64, timed: &[Timed]) -> Option<String> {
    let state = start.checkout_states();
    let mut open: Vec<bool> = state.iter().map(|c| c.open).collect();
    let mut pieces: Vec<(f64, String)> = vec![];
    for ch in timed {
        let mut opens: Vec<String> = vec![];
        let mut closes: Vec<String> = vec![];
        for p in &ch.patches {
            if let (Some(want), Some(i)) = (p.open, state.iter().position(|c| c.id == p.id))
                && state[i].kind == LaneKind::Staffed
                && open[i] != want
            {
                open[i] = want;
                if want {
                    opens.push(state[i].label.clone());
                } else {
                    closes.push(state[i].label.clone());
                }
            }
        }
        if !opens.is_empty() {
            pieces.push((ch.at_s, format!("Open {}", opens.join(" and "))));
        }
        if !closes.is_empty() {
            pieces.push((ch.at_s, format!("Close {}", closes.join(" and "))));
        }
        if let Some(mode) = ch.line
            && mode != start.line_mode()
        {
            pieces.push((ch.at_s, mode.label().to_string()));
        }
    }
    if pieces.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut last: Option<f64> = None;
    for (k, (at, text)) in pieces.iter().enumerate() {
        if k > 0 {
            out.push_str(" · ");
        }
        // the first piece starts with a capital; later ones read on from it in lower case
        let mut chars = text.chars();
        let text = match chars.next() {
            Some(c) if k == 0 => c.to_uppercase().collect::<String>() + chars.as_str(),
            Some(c) => c.to_lowercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        };
        out.push_str(&text);
        if last != Some(*at) {
            out.push_str(&format!(" at {}", &clock_of(t0 + at)[..5]));
        }
        last = Some(*at);
    }
    Some(out)
}

/// The stock response that best matches what the owner changed (what "Send to floor team" dispatches).
fn mapped_action(start: &Sim, timed: &[Timed]) -> WhatIfId {
    let state = start.checkout_states();
    let opens_one = timed.iter().flat_map(|t| &t.patches).any(|p| {
        p.open == Some(true)
            && state
                .iter()
                .any(|c| c.id == p.id && c.kind == LaneKind::Staffed && !c.open)
    });
    if opens_one {
        return WhatIfId::OpenLane2;
    }
    match timed.iter().find_map(|t| t.line) {
        Some(LineMode::Folded) => WhatIfId::FoldLine,
        Some(LineMode::IntoAisle) => WhatIfId::Reroute,
        Some(LineMode::Shared) => WhatIfId::SingleLine,
        _ => WhatIfId::DoNothing,
    }
}

fn differs(a: &str, b: &str) -> bool {
    a != b
}

/// Plain-words result of the owner's panel change against doing nothing. Only real differences are
/// printed, and nothing claims the walkway clears when demand is at or above what the checkouts serve.
fn panel_verdict(
    b: &PlanSummary,
    run: &PlanRun,
    changed: bool,
    minutes: f64,
    peak_demand: f64,
    cap_end: f64,
) -> String {
    let s = &run.summary;
    let mut gains = vec![];
    let (sb, bb) = (mins(s.blocked_min), mins(b.blocked_min));
    if (b.blocked_min - s.blocked_min).abs() >= 0.5 && differs(&sb, &bb) {
        gains.push(format!("walkway blocked {sb} instead of {bb}"));
    }
    let (sw, bw) = (mmss(s.avg_wait_s), mmss(b.avg_wait_s));
    if (b.avg_wait_s - s.avg_wait_s).abs() >= 15.0 && differs(&sw, &bw) {
        gains.push(format!("average wait {sw} instead of {bw}"));
    }
    if b.gave_up >= s.gave_up + 3 {
        gains.push(format!("{} fewer customers give up", b.gave_up - s.gave_up));
    } else if s.gave_up >= b.gave_up + 3 {
        gains.push(format!("{} more customers give up", s.gave_up - b.gave_up));
    }
    let overloaded = peak_demand > cap_end - 0.2 && peak_demand > 0.5;
    let mut v = if !changed {
        "Nothing changes on the floor in this plan, so the result is the same as doing nothing.".to_string()
    } else if gains.is_empty() {
        format!(
            "{} makes no real difference over these {minutes:.0} minutes: the walkway and the waits come out about the same as doing nothing.",
            run.label
        )
    } else {
        format!("{}: {}.", run.label, gains.join("; "))
    };
    if overloaded {
        v.push_str(&format!(
            " Up to {peak_demand:.0} customers a minute arrive against about {cap_end:.0} the open checkouts can serve, so the line keeps growing: staff another checkout or speed one up."
        ));
    }
    if s.blocked_min >= 1.0 && changed && !overloaded {
        v.push_str(&format!(
            " The walkway is still crowded for about {} at the peak.",
            mins(s.blocked_min)
        ));
    }
    if s.worst_entrance >= Level::Crowded && s.worst_entrance > b.worst_entrance {
        v.push_str(&format!(" Watch the entrance: it gets {}.", s.worst_entrance.word()));
    }
    v
}

fn start_of(sim: &Sim, customers: f64, passers: f64) -> PlanStart {
    PlanStart {
        clock: sim.clock(),
        customers_per_min: customers,
        passers_per_min: passers,
        checkouts: sim.checkout_states(),
        line: sim.line_mode(),
    }
}

/// Run a plan. `live` is the current floor (needed for `From::Live` and `Situation::AsNow`). A panel
/// request that does not fit the floor (unknown checkout id, nothing left open) is refused with a
/// plain sentence; other requests always succeed.
pub fn try_plan(space: &Space, live: Option<&Sim>, req: &PlanRequest) -> Result<PlanResult, String> {
    let started = Instant::now();
    let minutes = req.minutes.clamp(5.0, 30.0);
    let scale = (1.0 + req.crowd_pct.clamp(-50.0, 100.0) / 100.0).max(0.1);
    let site = Controls::for_space(space);
    let (base_checkout, base_passers) = live
        .map(|l| (l.controls().checkout_per_min, l.controls().passers_per_min))
        .unwrap_or((site.checkout_per_min, site.passers_per_min));
    let panel_mode = req.is_panel();
    let situation = if req.situation == Situation::AsNow && live.is_none() {
        Situation::Normal
    } else {
        req.situation
    };
    let site_layout = crate::layout::SimLayout::try_for_space(space)?;
    let max_tills = site_layout.n_staffed.max(1) as u32;
    let lanes = req.lanes.clamp(1, max_tills);
    let mut start = match (req.from, live) {
        (From::Live, Some(l)) => l.clone(),
        _ => {
            let c = Controls {
                seed: 42,
                tills: if panel_mode { site.tills } else { lanes.min(site.tills) },
                ..site.clone()
            };
            let mut s = Sim::new(space.clone(), c);
            s.heat_enabled = false;
            s
        }
    };
    if panel_mode {
        validate_panel(&start, req)?;
        return plan_panel(start, req, minutes, base_checkout, base_passers, started);
    }
    if let Some(sv) = req.service_s {
        let mut c = start.controls().clone();
        c.service_s = sv.clamp(3.0, 90.0);
        c.service_each = vec![];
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
        panel: None,
    };
    let start_state = start_of(&start, base_checkout, base_passers);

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
        .min_by(|a, b| plan_score(&a.1.summary).total_cmp(&plan_score(&b.1.summary)))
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
        let checkouts = format!("{n_open} checkout{}", if n_open == 1 { "" } else { "s" });
        match site_layout.kinds.len() - site_layout.n_staffed {
            0 => checkouts,
            n => format!("{checkouts} + {n} self-checkouts"),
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
        format!(
            "About {hi:.0} customers a minute head to the checkouts; {lanes_txt} can serve about {cap:.0} a minute."
        )
    } else {
        format!(
            "Customers heading to the checkouts: {lo:.0} to {hi:.0} a minute; {lanes_txt} can serve about {cap:.0} a minute."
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
                "The walkway stays clear for these {minutes:.0} minutes, but up to {hi:.0} customers a minute arrive against about {cap:.0} the checkouts can serve, so the line keeps growing (average wait {}). Staff another checkout before the rush.",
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
                    "More customers than the checkouts can serve: up to {hi:.0} a minute against about {cap:.0}. The walkway is crowded or blocked for {} whatever the line does. Staff another checkout before the rush or speed up checkout.",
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
        let (sb, bb) = (mins(s.blocked_min), mins(b.blocked_min));
        if b.blocked_min - s.blocked_min >= 0.5 && differs(&sb, &bb) {
            gains.push(format!("walkway blocked {sb} instead of {bb}"));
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
    Ok(PlanResult {
        situation_label: format!("{}{busy}, {lanes_txt}", situation.label()),
        demand_note,
        baseline,
        suggested,
        others,
        verdict,
        computed_ms: (started.elapsed().as_secs_f64() * 1000.0).round(),
        start: start_state,
    })
}

/// Panel mode: "Do nothing" against "Your change" with the same customers and the same random numbers.
fn plan_panel(
    mut start: Sim,
    req: &PlanRequest,
    minutes: f64,
    base_checkout: f64,
    base_passers: f64,
    started: Instant,
) -> Result<PlanResult, String> {
    let customers = req.customers_per_min.unwrap_or(base_checkout);
    let passers = req.passers_per_min.unwrap_or(base_passers);
    let start_state = start_of(&start, base_checkout, base_passers);
    // seconds per customer is a condition of both futures
    let cond = service_patches(req);
    if !cond.is_empty() {
        let c = start.controls_with_patches(&cond)?;
        start.set_controls_keep_arrivals(c);
    }
    let _ = start.take_history();
    let t0 = start.t();
    let timed = timed_changes(req);
    let label = change_label(&start, t0, &timed);
    let changed = label.is_some();
    let mut events = req.events.clone();
    events.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    let spec = Spec {
        situation: Situation::Normal,
        scale: 1.0,
        minutes,
        base_checkout: customers,
        base_passers: passers,
        site_checkout: 1.0,
        site_passers: 1.0,
        panel: Some(Panel {
            customers,
            passers,
            events: events.clone(),
        }),
    };
    let first_at = timed.first().map(|t| t.at_s).unwrap_or(0.0).min(minutes * 60.0);
    let mapped = mapped_action(&start, &timed);
    let (baseline, _) = simulate_with(&start, &spec, WhatIfId::DoNothing, None, &[], None);
    let me = |timed: &[Timed], lbl: Option<String>, action: WhatIfId| {
        let (mut run, _) = simulate_with(&start, &spec, WhatIfId::DoNothing, None, timed, lbl);
        run.action = action;
        run.action_at_s = (action != WhatIfId::DoNothing).then_some(first_at);
        run
    };
    // the stock responses, from the same start and the same demand, for comparison
    let mut candidates = vec![WhatIfId::FoldLine, WhatIfId::Reroute];
    if start.actions().contains(&WhatIfId::SingleLine) && !start.single_line() {
        candidates.push(WhatIfId::SingleLine);
    }
    if start.lanes_open() < start.max_tills() {
        candidates.insert(0, WhatIfId::OpenLane2);
    }
    // Count only settings that differ from the start: the panel sends every checkout and the line
    // mode on each request, and an unchanged "line: normal" must not count as a second change.
    let single_kind = {
        let changes_checkouts = timed.iter().flat_map(|t| &t.patches).any(|p| {
            p.open
                .is_some_and(|o| start_state.checkouts.iter().any(|c| c.id == p.id && c.open != o))
        });
        let changes_line = timed.iter().any(|t| t.line.is_some_and(|m| m != start_state.line));
        changes_checkouts != changes_line
    };
    if single_kind && mapped != WhatIfId::DoNothing {
        candidates.retain(|&a| a != mapped);
    }
    let jobs: Vec<Option<WhatIfId>> = std::iter::once(None)
        .chain(candidates.iter().map(|&a| Some(a)))
        .collect();
    let mut runs = par_map(&jobs, |job| match job {
        None => me(
            &timed,
            Some(label.clone().unwrap_or_else(|| "Your change".into())),
            mapped,
        ),
        Some(a) => simulate(&start, &spec, *a, Some(first_at)).0,
    });
    let mine = runs.remove(0);
    let others = runs;
    let others: Vec<OtherOption> = others
        .into_iter()
        .map(|r| OtherOption {
            action: r.action,
            label: r.action.label().to_string(),
            summary: r.summary,
        })
        .collect();

    // what the checkouts can serve after the owner's changes, against the demand at its peak
    let mut after = start.clone();
    for ch in &timed {
        if let Ok(c) = after.controls_with_patches(&ch.patches) {
            after.set_controls(c);
        }
        if let Some(m) = ch.line
            && let Ok(c) = after.controls_with_line(m)
        {
            after.set_controls(c);
        }
    }
    let cap_end = after.planned_capacity_per_min();
    let cap_now = start.nominal_capacity_per_min();
    let (lo, hi) = (0..=(minutes * 6.0) as i64)
        .map(|k| spec.panel.as_ref().map_or(0.0, |p| p.customers_at(k as f64 * 10.0)))
        .fold((f64::MAX, 0.0_f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    // steady demand at the end of the run decides whether anything can drain (a short tour group does not)
    let end_demand = spec.panel.as_ref().map_or(0.0, |p| p.customers_at(minutes * 60.0));
    let verdict = panel_verdict(&baseline.summary, &mine, changed, minutes, end_demand, cap_end);
    let n_open = start.lanes_open().max(1);
    let n_self = start.layout.kinds.len() - start.layout.n_staffed;
    let lanes_txt = {
        let c = format!("{n_open} checkout{}", if n_open == 1 { "" } else { "s" });
        if n_self == 0 {
            c
        } else {
            format!("{c} + {n_self} self-checkouts")
        }
    };
    let demand_note = if (hi - lo).abs() < 0.5 {
        format!(
            "About {hi:.0} customers a minute head to the checkouts; {lanes_txt} can serve about {cap_now:.0} a minute."
        )
    } else {
        format!(
            "Customers heading to the checkouts: {lo:.0} to {hi:.0} a minute; {lanes_txt} can serve about {cap_now:.0} a minute."
        )
    };
    let extra = events
        .iter()
        .map(|e| format!(", {} at {}", e.kind.words(), &clock_of(t0 + e.at_s)[..5]))
        .collect::<String>();
    let situation_label = format!("{customers:.0} customers a minute, {lanes_txt}{extra}");
    Ok(PlanResult {
        situation_label,
        demand_note,
        baseline,
        suggested: mine,
        others,
        verdict,
        computed_ms: (started.elapsed().as_secs_f64() * 1000.0).round(),
        start: start_state,
    })
}

/// `try_plan` for requests that cannot be refused (the stock situations); panics are for tests only.
pub fn plan(space: &Space, live: Option<&Sim>, req: &PlanRequest) -> PlanResult {
    try_plan(space, live, req).unwrap_or_else(|e| panic!("plan request refused: {e}"))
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
            ..PlanRequest::default()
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
        assert!(two.situation_label.contains("2 checkouts"));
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
            ..PlanRequest::default()
        }
    }

    #[test]
    fn supermarket_lunch_rush_overloads_three_tills_and_opening_one_helps() {
        let space = Space::demo_supermarket();
        let r = plan(&space, None, &market_req(Situation::LunchRush, 3));
        assert!(
            r.situation_label.contains("3 checkouts + 4 self-checkouts"),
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
            "open another checkout is always weighed"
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
        assert!(
            capped.situation_label.contains("6 checkouts"),
            "{}",
            capped.situation_label
        );
        assert_eq!(capped.suggested.action, WhatIfId::DoNothing);
    }

    #[test]
    fn overload_without_a_blocked_walkway_is_still_called_out() {
        let r = plan(&Space::demo_supermarket(), None, &market_req(Situation::Weekend, 4));
        assert!(r.baseline.summary.avg_wait_s >= 45.0, "{:?}", r.baseline.summary);
        assert!(r.verdict.contains("Staff another checkout"), "{}", r.verdict);
    }

    // ---- control panel mode ----------------------------------------------------------------

    fn panel(minutes: f64) -> PlanRequest {
        PlanRequest {
            minutes,
            ..PlanRequest::default()
        }
    }

    fn open_at(id: &str, open: bool, at_s: f64) -> CheckoutPlan {
        CheckoutPlan {
            id: id.into(),
            open,
            service_s: None,
            at_s: Some(at_s),
        }
    }

    #[test]
    fn panel_mode_returns_the_start_and_names_the_owners_change() {
        let mut r = panel(10.0);
        r.customers_per_min = Some(10.0);
        r.checkouts = Some(vec![open_at("A2", true, 0.0)]);
        let p = try_plan(&Space::demo_concourse(), None, &r).unwrap();
        assert_eq!(p.start.checkouts.len(), 2);
        assert_eq!((p.start.checkouts[0].open, p.start.checkouts[1].open), (true, false));
        assert_eq!(p.start.checkouts[1].label, "Checkout 2");
        assert_eq!(p.start.line, LineMode::Normal);
        assert_eq!(p.start.customers_per_min, 6.0, "the site default, as the start");
        assert_eq!(p.baseline.label, "If you do nothing");
        assert_eq!(p.baseline.action, WhatIfId::DoNothing);
        assert_eq!(p.suggested.label, "Open Checkout 2 at 12:00");
        assert_eq!(p.suggested.action, WhatIfId::OpenLane2);
        assert_eq!(p.baseline.samples.last().unwrap().lanes_open, 1);
        assert_eq!(p.suggested.samples.last().unwrap().lanes_open, 2);
        assert!(p.verdict.contains("Open Checkout 2"), "{}", p.verdict);
        assert!(
            !p.verdict.contains("keeps growing"),
            "two checkouts serve 12 a minute against 10: {}",
            p.verdict
        );
        assert!(
            p.suggested.summary.avg_wait_s < p.baseline.summary.avg_wait_s,
            "10/min against one 10 s checkout: a second one must help ({})",
            p.verdict
        );
        // the stock responses are still compared, without repeating the owner's own
        assert!(p.others.iter().all(|o| o.action != WhatIfId::OpenLane2));
        assert!(!p.others.is_empty());
        // the stock requests carry the start too
        let stock = plan(&Space::demo_concourse(), None, &req(Situation::Normal, 0.0, 1));
        assert_eq!(stock.start.checkouts.len(), 2);
    }

    #[test]
    fn panel_change_and_the_same_stock_response_give_the_same_result() {
        // The panel sends every checkout and the (unchanged) line on each request. Opening
        // Checkout 2 that way must not leave "Open another checkout" in the list as a different
        // result: before, the stock run re-drew arrivals and showed 0.2 min against 8.7 min.
        let mut r = panel(15.0);
        r.customers_per_min = Some(12.0);
        r.checkouts = Some(vec![open_at("A1", true, 0.0), open_at("A2", true, 0.0)]);
        r.line = Some(LineMode::Normal);
        let p = try_plan(&Space::demo_concourse(), None, &r).unwrap();
        assert!(
            p.others.iter().all(|o| o.action != WhatIfId::OpenLane2),
            "an unchanged line is not a second change"
        );
        // and the stock response itself runs on the same customers: compare with a fold-only panel
        // request, whose list then holds the stock "open another checkout"
        let mut f = panel(15.0);
        f.customers_per_min = Some(12.0);
        f.line = Some(LineMode::Folded);
        let q = try_plan(&Space::demo_concourse(), None, &f).unwrap();
        let stock_open = q
            .others
            .iter()
            .find(|o| o.action == WhatIfId::OpenLane2)
            .expect("offered");
        assert_eq!(
            stock_open.summary.blocked_min, p.suggested.summary.blocked_min,
            "same move, same customers, same result"
        );
        assert_eq!(stock_open.summary.avg_wait_s, p.suggested.summary.avg_wait_s);
    }

    #[test]
    fn a_plan_that_changes_nothing_is_the_same_as_doing_nothing() {
        let mut r = panel(8.0);
        r.checkouts = Some(vec![open_at("A1", true, 0.0)]);
        r.line = Some(LineMode::Normal);
        let p = try_plan(&Space::demo_concourse(), None, &r).unwrap();
        assert_eq!(p.suggested.label, "Your change");
        assert_eq!(
            serde_json::to_string(&p.suggested.summary).unwrap(),
            serde_json::to_string(&p.baseline.summary).unwrap(),
            "same customers, same random numbers, same floor"
        );
        assert!(p.verdict.starts_with("Nothing changes"), "{}", p.verdict);
    }

    #[test]
    fn panel_requests_the_floor_cannot_do_are_refused_in_plain_words() {
        let space = Space::demo_concourse();
        let mut r = panel(5.0);
        r.checkouts = Some(vec![open_at("Z9", true, 0.0)]);
        assert!(try_plan(&space, None, &r).unwrap_err().contains("no checkout with id"));
        r.checkouts = Some(vec![open_at("A1", false, 0.0)]);
        assert!(
            try_plan(&space, None, &r)
                .unwrap_err()
                .contains("At least one staffed checkout")
        );
        r.checkouts = None;
        r.line = Some(LineMode::Shared);
        assert!(try_plan(&space, None, &r).unwrap_err().contains("3 or more checkouts"));
        r.line = Some(LineMode::Folded);
        r.events = vec![PlanEvent {
            kind: PlanEventKind::TourGroup,
            at_s: f64::NAN,
        }];
        assert!(try_plan(&space, None, &r).is_err());
        r.events.clear();
        r.customers_per_min = Some(-3.0);
        assert!(
            try_plan(&space, None, &r)
                .unwrap_err()
                .contains("Customers to checkout")
        );
    }

    #[test]
    fn panel_mode_is_deterministic_and_supports_events_and_timed_changes() {
        let space = Space::demo_supermarket();
        let mut r = panel(12.0);
        r.customers_per_min = Some(9.0);
        r.passers_per_min = Some(30.0);
        r.events = vec![
            PlanEvent {
                kind: PlanEventKind::TourGroup,
                at_s: 120.0,
            },
            PlanEvent {
                kind: PlanEventKind::GroupInWalkway,
                at_s: 200.0,
            },
            PlanEvent {
                kind: PlanEventKind::CashierBreak,
                at_s: 300.0,
            },
        ];
        r.checkouts = Some(vec![
            open_at("T4", true, 60.0),
            open_at("T5", true, 60.0),
            open_at("T1", false, 400.0),
        ]);
        r.line = Some(LineMode::Shared);
        r.line_at_s = Some(60.0);
        let a = try_plan(&space, None, &r).unwrap();
        let b = try_plan(&space, None, &r).unwrap();
        assert_eq!(
            serde_json::to_string(&a.suggested.summary).unwrap(),
            serde_json::to_string(&b.suggested.summary).unwrap()
        );
        assert_eq!(
            a.suggested.label,
            "Open Checkout 4 and Checkout 5 at 12:01 · one shared line · close Checkout 1 at 12:06"
        );
        assert_eq!(a.start.checkouts.len(), 10);
        assert_eq!(
            a.start.checkouts.iter().filter(|c| c.open).count(),
            7,
            "3 staffed + 4 self-checkouts always open"
        );
        let last = a.suggested.samples.last().unwrap();
        assert_eq!(last.lanes_open, 4, "5 opened, then Checkout 1 closed: T2 T3 T4 T5");
        assert!(
            a.situation_label.contains("tour group at 12:02"),
            "{}",
            a.situation_label
        );
        // the tour group really adds customers: a busier floor than the same plan without it
        let mut quiet = r.clone();
        quiet.events.clear();
        let q = try_plan(&space, None, &quiet).unwrap();
        assert!(a.baseline.summary.peak_queue >= q.baseline.summary.peak_queue);
    }

    #[test]
    fn the_verdict_never_says_x_instead_of_x_and_admits_when_nothing_drains() {
        let s = |blocked: f64, wait: f64| PlanSummary {
            blocked_min: blocked,
            first_block_clock: None,
            avg_wait_s: wait,
            peak_queue: 4,
            worst_entrance: Level::Clear,
            extra_staff_min: 0.0,
            gave_up: 0,
            walkway_clear_from_s: None,
            walkway_clear_clock: None,
        };
        let run = |sum: PlanSummary| PlanRun {
            label: "Open Checkout 2 at 12:00".into(),
            action: WhatIfId::OpenLane2,
            action_at_s: Some(0.0),
            samples: vec![],
            summary: sum,
        };
        // 8.4 and 7.9 min both print as "8 min": that is not a difference worth a sentence
        let v = panel_verdict(&s(8.4, 100.0), &run(s(7.9, 100.0)), true, 15.0, 3.0, 12.0);
        assert!(!v.contains("instead of"), "{v}");
        assert!(v.contains("no real difference"), "{v}");
        let v = panel_verdict(&s(9.0, 250.0), &run(s(1.0, 80.0)), true, 15.0, 3.0, 12.0);
        assert!(
            v.contains("walkway blocked 1 min instead of 9 min") && v.contains("average wait 1:20 instead of 4:10"),
            "{v}"
        );
        // utilisation at or above 1: nothing drains, so say so
        let v = panel_verdict(&s(9.0, 250.0), &run(s(1.0, 80.0)), true, 15.0, 14.0, 12.0);
        assert!(v.contains("the line keeps growing"), "{v}");
        let v = panel_verdict(&s(0.0, 20.0), &run(s(0.0, 20.0)), false, 15.0, 3.0, 12.0);
        assert!(v.starts_with("Nothing changes"), "{v}");
    }

    #[test]
    fn a_one_checkout_floor_that_is_overloaded_says_so_in_panel_mode() {
        let mut r = panel(10.0);
        r.customers_per_min = Some(20.0);
        r.line = Some(LineMode::Folded);
        let p = try_plan(&Space::demo_concourse(), None, &r).unwrap();
        assert!(p.verdict.contains("keeps growing"), "{}", p.verdict);
        assert_eq!(p.suggested.action, WhatIfId::FoldLine);
        assert!(
            p.suggested.label.starts_with("Fold the line at 12:00"),
            "{}",
            p.suggested.label
        );
    }
}
