//! Owner-facing planning: run the next N minutes under a named situation ("lunch rush, 30% busier")
//! with no action and with each possible response, taken when Flowline would raise it, and return
//! sampled floors so the dashboard can replay them side by side.

use crate::engine::{
    CheckoutPatch, CheckoutState, Controls, DT, LineMode, LowCostMove, RunExtras, ScenarioEvent, Sim, clock_of, mmss,
};
use crate::par::{Instant, par_map};
use crate::score;
use proto::{AlertLevel, Los, WhatIfId};
use serde::{Deserialize, Serialize};
use space::Space;

const RESPONSE_S: f64 = 60.0;
const SAMPLE_S: f64 = 2.0;

mod advise;
mod capacity;
mod panel;
mod request;
mod run;
mod situation;
mod verdict;

pub use advise::{Advice, AdvisedPlan, ClosingNote, LaneChange, NextKind, NextStep, advise, clears};
pub use capacity::{CAPACITY_MINUTES, Capacity, OneMore, capacity, capacity_run};
pub use request::*;
pub use run::try_plan;
pub use situation::*;

use panel::*;
use run::*;
use verdict::*;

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
    /// Counters of the optional features (balked, reneged, jockeyed, turned_away, served,
    /// overtime_s, staff_cost_min, space_use); flattened into the summary.
    #[serde(flatten)]
    pub extra: RunExtras,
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

fn mins(m: f64) -> String {
    if m < 0.05 {
        "0 min".into()
    } else if m < 1.0 {
        format!("{:.0} s", m * 60.0)
    } else {
        format!("{m:.0} min")
    }
}

/// `try_plan` for requests that cannot be refused (the stock situations); panics are for tests only.
pub fn plan(space: &Space, live: Option<&Sim>, req: &PlanRequest) -> PlanResult {
    try_plan(space, live, req).unwrap_or_else(|e| panic!("plan request refused: {e}"))
}

#[cfg(test)]
mod tests;
