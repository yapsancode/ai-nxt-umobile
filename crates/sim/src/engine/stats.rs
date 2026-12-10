//! Counters and extra state of the optional features, kept apart from the core floor state.

use super::moves::ActiveMove;
use super::space_use::SpaceUseCollector;
use super::*;
use serde::{Deserialize, Serialize};

/// State the optional features add to a run (all zero or empty by default).
#[derive(Clone, Debug, Default)]
pub(super) struct Ext {
    pub balked: u32,
    pub reneged: u32,
    pub jockeyed: u32,
    pub turned_away: u32,
    pub served: u32,
    pub assisted: u32,
    pub buyers: u32,
    pub party_people: u32,
    pub staff_cost_min: f64,
    pub last_service_end: Option<f64>,
    pub next_behaviour: f64,
    pub next_moves: f64,
    pub entry_cutoff: Option<f64>,
    /// Nobody joins a line while this is set (a timed cut-off in a plan run; off by default).
    pub queue_closed: bool,
    /// The automated line barrier: nobody joins while the line holds this many (0 = shut). `None` = off.
    pub gate_hold: Option<u32>,
    /// People the barrier held back (also counted in `balked`).
    pub gate_held: u32,
    /// Booked arrivals (sim seconds, till index), sorted.
    pub appointments: Vec<(f64, usize)>,
    pub next_appointment: usize,
    /// Buyer arrival times fed in from outside (same customers in two layouts), and the next one.
    pub script: Option<Vec<f64>>,
    pub script_idx: usize,
    pub moves: Vec<ActiveMove>,
    pub helper_free: Vec<f64>,
    pub served_by_lane: Vec<u32>,
    pub express_max_items_served: u32,
    pub use_: Option<SpaceUseCollector>,
}

impl Ext {
    pub(super) fn new(layout: &SimLayout, space: &Space) -> Ext {
        let mut appointments: Vec<(f64, usize)> = vec![];
        for (i, o) in layout.lane_opts.iter().enumerate() {
            appointments.extend(o.appointments.iter().filter(|m| m.is_finite()).map(|m| (m * 60.0, i)));
        }
        appointments.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        Ext {
            appointments,
            served_by_lane: vec![0; layout.lanes.len()],
            use_: Some(SpaceUseCollector::new(space)),
            ..Ext::default()
        }
    }
}

/// How many people one lane has served.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaneServed {
    pub id: String,
    pub label: String,
    pub served: u32,
}

/// Counters of a run, for any caller (`Sim::run_stats`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunStats {
    /// Buyers who came to pay (parties count once).
    pub buyers: u32,
    /// People in those parties, buyer included.
    pub party_people: u32,
    pub served: u32,
    /// Left because the shortest line was longer than `balk_at`.
    pub balked: u32,
    /// Left the line after `patience_min`.
    pub reneged: u32,
    /// Moved to a shorter line.
    pub jockeyed: u32,
    /// Refused after the last entry time (or the cut-off).
    pub turned_away: u32,
    /// Kiosk customers who needed help.
    pub assisted: u32,
    /// Seconds service ran after closing time.
    pub overtime_s: f64,
    /// Staff-minutes spent by low-cost moves.
    pub staff_cost_min: f64,
    pub by_lane: Vec<LaneServed>,
    /// The most items anyone served at an express lane had (0 when there is none).
    pub express_max_items_served: u32,
}

/// The counters a plan summary carries (flattened into it; absent in older servers' output).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunExtras {
    pub served: u32,
    pub balked: u32,
    pub reneged: u32,
    pub jockeyed: u32,
    pub turned_away: u32,
    pub overtime_s: f64,
    /// Plan runs with a cut-off: seconds the line stayed closed to new joiners, and when it reopened
    /// (seconds from the start of the run; `None` = still closed at the end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_closed_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_reopened_at_s: Option<f64>,
    /// Staff-minutes of the low-cost moves in this run.
    pub staff_cost_min: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_use: Option<SpaceUse>,
    /// How busy each checkout that was open during the run was (resource utilisation).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checkout_busy: Vec<super::CheckoutBusy>,
}

impl Sim {
    pub fn run_stats(&self) -> RunStats {
        let e = &self.ext;
        RunStats {
            buyers: e.buyers,
            party_people: e.party_people,
            served: e.served,
            balked: e.balked,
            reneged: e.reneged,
            jockeyed: e.jockeyed,
            turned_away: e.turned_away,
            assisted: e.assisted,
            overtime_s: self.overtime_s(),
            staff_cost_min: e.staff_cost_min,
            by_lane: e
                .served_by_lane
                .iter()
                .enumerate()
                .map(|(i, &n)| LaneServed {
                    id: self.layout.lane_ids[i].clone(),
                    label: self.layout.lane_label(i),
                    served: n,
                })
                .collect(),
            express_max_items_served: e.express_max_items_served,
        }
    }

    /// The counters as a plan summary carries them, with the space-use metrics when asked for.
    pub fn run_extras(&self, with_space_use: bool) -> RunExtras {
        let s = self.run_stats();
        RunExtras {
            served: s.served,
            balked: s.balked,
            reneged: s.reneged,
            jockeyed: s.jockeyed,
            turned_away: s.turned_away,
            overtime_s: (s.overtime_s * 10.0).round() / 10.0,
            line_closed_s: None,
            line_reopened_at_s: None,
            staff_cost_min: (s.staff_cost_min * 10.0).round() / 10.0,
            space_use: if with_space_use { self.space_use() } else { None },
            checkout_busy: self.checkout_busy(),
        }
    }

    /// A person has been served at till `k` (the person is `self.agents[i]`).
    pub(super) fn record_service(&mut self, i: usize, k: usize) {
        self.ext.served += 1;
        self.ext.last_service_end = Some(self.t);
        if let Some(n) = self.ext.served_by_lane.get_mut(k) {
            *n += 1;
        }
        let b = &self.controls.behaviour;
        if b.express_on()
            && self
                .layout
                .lane_ids
                .get(k)
                .is_some_and(|id| b.express_lanes.contains(id))
        {
            self.ext.express_max_items_served = self.ext.express_max_items_served.max(self.agents[i].items);
        }
    }
}
