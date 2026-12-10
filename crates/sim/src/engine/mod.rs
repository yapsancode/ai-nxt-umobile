//! The simulated floor. Pedestrians use a collision-free speed model (Tordeux et al. 2016, as in
//! JuPedSim): heading = desired direction + neighbour repulsion; speed = min(v0, (gap - l) / T).
//! The checkout is a set of service stations fed by one line (gamma service times, CV 0.5).
//! Everything the dashboard shows is measured from the agents, the way a camera would.

use crate::layout::{Barrier, SimLayout};
use crate::nav::{Mode, Nav};
use crate::rng::Rng;
use proto::{
    Alert, AlertLevel, Forecast, Grade, Los, Person, PersonKind, PersonState, Pt, RecordStatus, WhatIfId, ZoneRecord,
};
use space::{LaneKind, Space, area};
use std::collections::{HashMap, VecDeque};

mod actions;
mod alerts;
mod arrivals;
mod assumptions;
mod behaviour;
mod controls;
mod gate;
mod hours;
mod kiosk;
mod lines;
mod log;
mod measures;
mod movement;
mod moves;
mod query;
mod service;
mod snapshot;
mod space_use;
mod staffing;
mod stats;
mod types;

pub const DT: f64 = 0.1;
const RADIUS: f64 = 0.22;
const L: f64 = 2.0 * RADIUS; // body length used by the speed model
const T_GAP: f64 = 0.8; // time gap (s)
const REP_A: f64 = 1.4;
const REP_D: f64 = 0.12;
const DENSITY_TAU: f64 = 15.0; // smoothing for LOS (s), within the 15-30 s rule
const ABANDON_P: f64 = 0.25;
const START_CLOCK_S: f64 = 12.0 * 3600.0; // the scenario starts at 12:00:00

pub use assumptions::{Assumption, Assumptions, assumptions};
pub use behaviour::{Behaviour, BehaviourPreset, BehaviourPresetInfo, behaviour_presets};
pub use gate::GateView;
pub use hours::Cutoff;
pub use moves::{LowCostMove, MoveInfo, MoveOutcome, action_staff_cost_min, move_catalog};
pub use space_use::{SpaceUse, WalkGrid, ZoneUse};
pub use staffing::{
    BUSY_TAU_S, CheckoutBusy, MIN_OPEN_S, QUIET_HOLD_S, QUIET_MAX_LOAD, StaffingAdvice, quiet_to_close,
};
pub use stats::{LaneServed, RunExtras, RunStats};
pub use types::*;

use hours::EntryGate;
use stats::Ext;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    /// Waiting at a food stall for the order: walk to `spot`, then wait `until` seconds.
    Pickup {
        spot: Pt,
        until: f64,
    },
    Browse {
        spot: Pt,
        until: f64,
        buyer: bool,
    },
    /// Walking to the back of a line across the store (sites where the shop floor is far from the
    /// tills); they join, and the clock on their wait starts, on arrival.
    Heading(usize),
    Queue,
    ToTill(usize),
    Serving(usize),
    Exit(Pt),
    Group {
        spot: Pt,
        until: f64,
    },
    Staff(usize),
    StaffLeave,
}

#[derive(Clone, Debug)]
struct Agent {
    id: u32,
    pos: Pt,
    kind: PersonKind,
    goal: Goal,
    v0: f64,
    speed: f64,
    still_s: f64,
    stuck_s: f64,
    join_t: f64,
    arrived: bool,
    service_end: f64,
    prev_x: f64,
    /// People in the party this buyer leads (1 = alone).
    party: u32,
    /// Items in the basket (0 = not tracked).
    items: u32,
    /// Has already moved to another line once.
    jockeyed: bool,
    /// A line-buster has pre-scanned this person's basket.
    fast: bool,
    /// Booked for this lane (clinic appointment).
    pref: Option<usize>,
}

#[derive(Clone)]
struct ScheduledCheck {
    at: f64,
    action: String,
    passage_before: Los,
    entrance_before: Los,
    task_ids: Vec<u32>,
}

#[derive(Clone, Debug)]
struct Till {
    kind: LaneKind,
    /// Index of the line this till draws from (staffed: its own, or 0 with one shared line).
    line: usize,
    /// Supervisor wants it open.
    wanted: bool,
    /// Staffed and serving.
    open: bool,
    opens_at: Option<f64>,
    /// Staff tasks waiting for this checkout to open; its first check is theirs.
    opening_tasks: Vec<u32>,
    staff: Option<u32>,
    busy: Option<u32>,
    /// The customer who just paid and is still at the till point: the next one is not called until
    /// they have stepped away (sites where customers pass through a lane).
    clearing: Option<u32>,
    break_until: f64,
}

#[derive(Clone, Debug, Default)]
struct Frozen {
    waiting: Option<u32>,
    arrivals: Option<f64>,
    passing: Option<f64>,
}

#[derive(Clone)]
pub struct Sim {
    pub space: Space,
    pub layout: SimLayout,
    nav: Nav,
    rng: Rng,
    controls: Controls,
    t: f64,
    next_id: u32,
    agents: Vec<Agent>,
    lines: Vec<VecDeque<u32>>,
    slots: Vec<Vec<Pt>>,
    /// Overflow route the staffed lines share once their lanes are full.
    spill: Vec<Pt>,
    tills: Vec<Till>,
    next_shopper: f64,
    next_passer: f64,
    next_browser: f64,
    rush_until: f64,
    camera_down: Option<(f64, f64)>, // (since, until)
    frozen: Frozen,
    // measurements
    joins: VecDeque<f64>,
    passes: VecDeque<f64>,
    entries: VecDeque<f64>,
    waits: Vec<f64>,
    wait_log: Vec<(f64, f64)>, // (joined at, waited)
    abandoned: u32,
    win_x: Vec<f64>,
    win_ema: Vec<f64>,
    entrance_ema: f64,
    overlap_since: Option<f64>,
    overlap_window: (i64, f64), // (minute index, seconds of overlap in that minute)
    busy_s: f64,
    pub blocked_s: f64,
    pub peak_queue: u32,
    worst_passage: Los,
    worst_entrance: Los,
    // alerting
    level: AlertLevel,
    level_since: Option<f64>,
    lower_since: Option<f64>,
    alert: Alert,
    forecast: Forecast,
    last_eval: f64,
    /// How long a stationary group stands once it has arrived (s).
    group_hold_s: f64,
    // outputs
    trend: VecDeque<TrendPoint>,
    last_trend: f64,
    pub heat_enabled: bool,
    heat: Vec<f64>,
    heat_cols: usize,
    heat_rows: usize,
    last_heat: f64,
    history: Vec<HistoryEvent>,
    checks: Vec<ScheduledCheck>,
    /// Counters and state of the optional features (behaviour, hours, moves, space use).
    ext: Ext,
    /// How busy each checkout is, and the quiet-time advice (watch only).
    staff: staffing::StaffWatch,
}

fn dist(a: Pt, b: Pt) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

pub fn clock_of(t: f64) -> String {
    let s = START_CLOCK_S + t;
    format!(
        "{:02}:{:02}:{:02}",
        (s / 3600.0) as u32 % 24,
        (s / 60.0) as u32 % 60,
        s as u32 % 60
    )
}

fn clock_hm(t: f64) -> String {
    let s = START_CLOCK_S + t;
    format!("{:02}:{:02}", (s / 3600.0) as u32 % 24, (s / 60.0) as u32 % 60)
}

pub(crate) fn mmss(s: f64) -> String {
    let s = s.max(0.0).round() as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn count_since(q: &VecDeque<f64>, t: f64, window: f64) -> f64 {
    q.iter().rev().take_while(|&&x| x > t - window).count() as f64
}

impl Sim {
    pub fn new(space: Space, controls: Controls) -> Sim {
        let layout = SimLayout::for_space(&space);
        Sim::with_layout(space, controls, layout)
    }

    /// Like `new`, with the site's layout hints changed first (the queueing-theory check turns the
    /// browsing crowd and the self-checkouts off so only the tills are measured).
    pub fn with_layout(space: Space, controls: Controls, layout: SimLayout) -> Sim {
        let nav = Nav::new(&space);
        let mut controls = controls;
        let max = layout.n_staffed.max(1) as u32;
        if controls.lane2 && controls.tills < 2 {
            controls.tills = 2;
        }
        controls.tills = controls.tills.clamp(1, max);
        controls.lane2 = controls.tills >= 2;
        controls.single_line &= layout.single_line;
        if controls.staffed_open.len() != layout.n_staffed {
            controls.staffed_open = (0..layout.n_staffed).map(|i| (i as u32) < controls.tills).collect();
        }
        Sim::normalise_open(&mut controls);
        controls.service_each.resize(layout.kinds.len(), None);
        let (px0, px1) = layout.passage_along();
        let win_x: Vec<f64> = {
            let mut v = vec![];
            let mut x = px0;
            while x + 2.0 <= px1 + 1e-9 {
                v.push(x);
                x += 0.5;
            }
            v
        };
        let heat_cols = (space.width_m / 0.5).round() as usize;
        let heat_rows = (space.depth_m / 0.5).round() as usize;
        let tills = (0..layout.lanes.len())
            .map(|i| {
                let selfs = layout.kinds[i].is_self_service();
                let on = selfs || controls.staffed_open.get(i).copied().unwrap_or(false);
                Till {
                    kind: layout.kinds[i],
                    line: if selfs {
                        layout.n_staffed
                    } else if controls.single_line {
                        0
                    } else {
                        i
                    },
                    wanted: on,
                    open: on,
                    opens_at: None,
                    opening_tasks: Vec::new(),
                    staff: None,
                    busy: None,
                    clearing: None,
                    break_until: 0.0,
                }
            })
            .collect();
        let slots: Vec<Vec<Pt>> = (0..layout.n_lines())
            .map(|l| layout.lane_slots(l, controls.barrier, controls.reroute, controls.single_line))
            .collect();
        let spill = layout.spill_slots(controls.reroute);
        let layout_queue_zone = layout.queue_zone_id.clone();
        let ext = Ext::new(&layout, &space);
        let mut sim = Sim {
            ext,
            staff: Default::default(),
            rng: Rng::new(controls.seed),
            win_ema: vec![0.0; win_x.len()],
            win_x,
            space,
            layout,
            nav,
            controls: controls.clone(),
            t: 0.0,
            next_id: 1,
            agents: vec![],
            lines: (0..slots.len()).map(|_| VecDeque::new()).collect(),
            slots,
            spill,
            tills,
            next_shopper: 0.0,
            next_passer: 0.0,
            next_browser: 0.0,
            rush_until: -1.0,
            camera_down: None,
            frozen: Frozen::default(),
            joins: VecDeque::new(),
            passes: VecDeque::new(),
            entries: VecDeque::new(),
            waits: vec![],
            wait_log: vec![],
            abandoned: 0,
            entrance_ema: 0.0,
            overlap_since: None,
            overlap_window: (0, 0.0),
            busy_s: 0.0,
            blocked_s: 0.0,
            peak_queue: 0,
            worst_passage: Los::A,
            worst_entrance: Los::A,
            level: AlertLevel::Ok,
            level_since: None,
            lower_since: None,
            alert: Alert {
                level: AlertLevel::Ok,
                title: "Flow normal".into(),
                reason: "Queue inside its zone; passage clear.".into(),
                zone: layout_queue_zone.clone(),
                since: None,
                overlap_s: 0.0,
                confidence: 0.92,
                frame_age_s: 0.3,
                ai_text: None,
            },
            forecast: Forecast {
                arrivals_per_min: 0.0,
                capacity_per_min: 6.0,
                queue_now: 0,
                queue_in_3min: 0.0,
                spill_in_s: None,
                passage_los_in_3min: Los::A,
            },
            last_eval: -1.0,
            group_hold_s: 75.0,
            trend: VecDeque::new(),
            last_trend: -10.0,
            heat_enabled: true,
            heat: vec![0.0; heat_cols * heat_rows],
            heat_cols,
            heat_rows,
            last_heat: -1.0,
            history: vec![],
            checks: vec![],
        };
        // the cashiers of the checkouts that start open stand at their checkouts
        for i in 0..sim.layout.n_staffed {
            if sim.tills[i].open {
                let post = sim.layout.staff_posts[i];
                let id = sim.spawn(post, PersonKind::Staff, Goal::Staff(i), 1.0);
                sim.tills[i].staff = Some(id);
            }
        }
        sim.populate();
        sim.schedule_arrivals();
        sim.log("scenario", "Scenario started (simulated floor)".to_string());
        sim
    }

    // ----- public API -------------------------------------------------------------------------

    pub fn t(&self) -> f64 {
        self.t
    }

    pub fn clock(&self) -> String {
        clock_of(self.t)
    }

    pub fn step(&mut self, dt: f64) {
        self.t += dt;
        self.spawn_arrivals();
        self.update_tills();
        self.behaviour_tick();
        self.moves_tick();
        self.assign_tills();
        self.move_agents(dt);
        self.measure(dt);
        self.sample_space_use();
        self.staffing_tick(dt);
        if self.t - self.last_eval >= 0.5 {
            self.last_eval = self.t;
            self.update_forecast();
            self.update_alert();
            self.update_staffing();
            self.run_checks();
        }
        if self.t - self.last_trend >= 10.0 {
            self.last_trend = self.t;
            self.trend.push_back(TrendPoint {
                clock: clock_hm(self.t) + &format!(":{:02}", (START_CLOCK_S + self.t) as u32 % 60),
                queue: self.queue_len() as u32,
                passage_density: (self.passage_grade().density * 100.0).round() / 100.0,
            });
            while self.trend.len() > 60 {
                self.trend.pop_front();
            }
        }
        if self.heat_enabled && self.t - self.last_heat >= 0.5 {
            self.last_heat = self.t;
            self.update_heat(0.5);
        }
    }

    /// Start again from an empty floor with the current controls.
    pub fn reset(&mut self) {
        let c = self.controls.clone();
        *self = Sim::new(self.space.clone(), c);
    }
}

#[cfg(test)]
mod crowd_cap_tests {
    use super::*;

    /// Far more people arriving than one checkout and a 2 m walkway can carry: the floor must fill
    /// up and then stay bounded (people turn away), never grow without limit.
    #[test]
    fn overloaded_floor_stays_bounded() {
        let space = Space::demo_concourse();
        let c = Controls {
            checkout_per_min: 30.0,
            passers_per_min: 90.0,
            seed: 42,
            ..Controls::default()
        };
        let cap = (space.width_m * space.depth_m * 1.5) as usize;
        let mut s = Sim::new(space, c);
        let mut peak = 0;
        for _ in 0..(30 * 60 * 10) {
            s.step(0.1);
            peak = peak.max(s.agents.len());
        }
        assert!(peak <= cap, "peak {peak} people > cap {cap}");
        assert!(peak > 60, "the floor should still get crowded (peak {peak})");
    }
}
