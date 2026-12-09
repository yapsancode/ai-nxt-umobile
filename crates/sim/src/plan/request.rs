//! The plan request (stock situations and the owner's own panel changes) and its validation.

use super::*;
use crate::engine::{Behaviour, BehaviourPreset};

pub(super) fn live() -> From {
    From::Live
}
pub(super) fn normal() -> Situation {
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
    pub(super) fn words(self) -> &'static str {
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
    // ---- optional features (all off by default) ----
    /// A named behaviour bundle (weekday_lunch ...), applied first.
    #[serde(default)]
    pub behaviour_preset: Option<BehaviourPreset>,
    /// Behaviour settings; they win over the preset.
    #[serde(default)]
    pub behaviour: Option<Behaviour>,
    /// Opening hours for this run (else the space's own).
    #[serde(default)]
    pub hours: Option<space::Hours>,
    /// Nobody joins a line after this many seconds from the start (e.g. from `Sim::cutoff`).
    #[serde(default)]
    pub entry_cutoff_s: Option<f64>,
    /// Low-cost moves the owner makes (bagging helper, line-buster ...), each at a time.
    #[serde(default)]
    pub moves: Vec<TimedMove>,
    /// Kiosk faults: a condition of both futures.
    #[serde(default)]
    pub kiosk_faults: Vec<KioskFault>,
    /// Add the space-use metrics (occupancy, dwell, clashes, walking map) to every summary.
    #[serde(default)]
    pub space_use: bool,
    /// Hold the line or cut it off from `line_rule_at_s` (the owner's change; the do-nothing future
    /// never has it).
    #[serde(default)]
    pub line_rule: Option<LineRule>,
    #[serde(default)]
    pub line_rule_at_s: Option<f64>,
    /// Random seed of a fresh start (default 42).
    #[serde(default)]
    pub seed: Option<u64>,
}

/// What the owner asks of the line itself (all off by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRule {
    /// Hold the line: a customer who sees more than this many people in the shortest line does not
    /// join and is asked to come back later (the engine's `balk_at`).
    #[serde(default)]
    pub hold: Option<u32>,
    /// Cut the line off: nobody joins at all until the line is down to this many people in all; then
    /// the line opens again (with the hold, if there is one).
    #[serde(default)]
    pub cutoff_until: Option<u32>,
}

/// A low-cost move at a time (seconds from the start).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimedMove {
    #[serde(default)]
    pub at_s: f64,
    #[serde(flatten)]
    pub mv: LowCostMove,
}

/// A kiosk out of service from `at_s` for `minutes`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KioskFault {
    pub lane_id: String,
    #[serde(default)]
    pub at_s: f64,
    pub minutes: f64,
}

impl PlanRequest {
    /// Put the optional conditions of the request (behaviour, hours, cut-off) into a floor.
    pub(super) fn apply_conditions(&self, s: &mut Sim) {
        if self.behaviour_preset.is_some() || self.behaviour.is_some() || self.hours.is_some() {
            let mut c = s.controls().clone();
            if let Some(p) = self.behaviour_preset {
                p.apply(&mut c);
            }
            if let Some(b) = &self.behaviour {
                c.behaviour = b.clone();
            }
            if let Some(h) = &self.hours {
                c.hours = Some(h.clone());
            }
            s.set_controls(c);
        }
        if let Some(at) = self.entry_cutoff_s {
            s.set_entry_cutoff(Some(at));
        }
    }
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
            behaviour_preset: None,
            behaviour: None,
            hours: None,
            entry_cutoff_s: None,
            moves: vec![],
            kiosk_faults: vec![],
            space_use: false,
            line_rule: None,
            line_rule_at_s: None,
            seed: None,
        }
    }
}

impl PlanRequest {
    /// Panel mode: the owner changes checkouts and/or the line (or makes low-cost moves) instead of
    /// picking a stock response.
    pub fn is_panel(&self) -> bool {
        self.checkouts.is_some() || self.line.is_some() || !self.moves.is_empty() || self.line_rule.is_some()
    }
}

pub(super) fn one() -> u32 {
    1
}
pub(super) fn fifteen() -> f64 {
    15.0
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
    if let Some(v) = req.line_rule_at_s {
        secs(v, "The time of the line hold")?;
    }
    if let Some(r) = &req.line_rule {
        if r.hold.is_some_and(|h| !(1..=200).contains(&h)) {
            return Err("A line hold must be between 1 and 200 people.".into());
        }
        if r.cutoff_until.is_some_and(|n| n > 200) {
            return Err("A line cut-off must reopen at 200 people or fewer.".into());
        }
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
        for m in &ch.moves {
            probe.apply_move(m)?;
        }
    }
    for f in &req.kiosk_faults {
        probe.kiosk_fault(&f.lane_id, f.minutes)?;
    }
    Ok(())
}

/// The kiosk faults of the request in time order.
pub(super) fn sorted_faults(req: &PlanRequest) -> Vec<KioskFault> {
    let mut v = req.kiosk_faults.clone();
    v.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    v
}

/// Seconds per customer set in the request (a condition of both futures).
pub(super) fn service_patches(req: &PlanRequest) -> Vec<CheckoutPatch> {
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
pub(super) fn timed_changes(req: &PlanRequest) -> Vec<Timed> {
    fn slot(out: &mut Vec<Timed>, t: f64) -> usize {
        let t = if t.is_finite() { t.max(0.0) } else { 0.0 };
        match out.iter().position(|x| (x.at_s - t).abs() < 1e-9) {
            Some(i) => i,
            None => {
                out.push(Timed {
                    at_s: t,
                    patches: vec![],
                    line: None,
                    moves: vec![],
                    rule: None,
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
    if let Some(r) = req.line_rule.filter(|r| r.hold.is_some() || r.cutoff_until.is_some()) {
        let i = slot(&mut out, req.line_rule_at_s.unwrap_or(0.0));
        out[i].rule = Some(r);
    }
    for m in &req.moves {
        let i = slot(&mut out, m.at_s);
        out[i].moves.push(m.mv.clone());
    }
    out.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    out
}
