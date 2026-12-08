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
use serde::{Deserialize, Serialize};
use space::{LaneKind, Space, area, contains};
use std::collections::{HashMap, VecDeque};

pub const DT: f64 = 0.1;
const RADIUS: f64 = 0.22;
const L: f64 = 2.0 * RADIUS; // body length used by the speed model
const T_GAP: f64 = 0.8; // time gap (s)
const REP_A: f64 = 1.4;
const REP_D: f64 = 0.12;
const DENSITY_TAU: f64 = 15.0; // smoothing for LOS (s), within the 15-30 s rule
const ABANDON_P: f64 = 0.25;
const START_CLOCK_S: f64 = 12.0 * 3600.0; // the scenario starts at 12:00:00

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    #[serde(rename = "5g")]
    FiveG,
    #[serde(rename = "wifi")]
    Wifi,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Controls {
    pub checkout_per_min: f64,
    pub passers_per_min: f64,
    pub service_s: f64,
    pub walk_speed: f64,
    pub lane2: bool,
    /// Staffed checkouts the supervisor wants open (1 to the site's staffed checkouts); `lane2` mirrors
    /// `tills >= 2`. It is the count of `staffed_open`; changing only the count opens the lowest-numbered
    /// closed checkouts (or closes the highest-numbered open ones).
    pub tills: u32,
    /// Which staffed checkouts are open, in staffed order. Empty = the first `tills` of them.
    #[serde(default)]
    pub staffed_open: Vec<bool>,
    /// Seconds per customer at each checkout (staffed first, then self-checkouts); `None` = the
    /// default for its kind (`service_s`, times the self-checkout factor).
    #[serde(default)]
    pub service_each: Vec<Option<f64>>,
    pub barrier: Barrier,
    pub reroute: bool,
    /// One shared snake line feeding every open staffed checkout (sites that offer it).
    pub single_line: bool,
    pub link: Link,
    pub speed: f64,
    pub paused: bool,
    pub seed: u64,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            checkout_per_min: 6.0,
            passers_per_min: 18.0,
            service_s: 10.0,
            walk_speed: 1.3,
            lane2: false,
            tills: 1,
            staffed_open: vec![],
            service_each: vec![],
            barrier: Barrier::Straight,
            reroute: false,
            single_line: false,
            link: Link::FiveG,
            speed: 1.0,
            paused: false,
            seed: 42,
        }
    }
}

impl Controls {
    /// The site's own starting rates and staffing (the concourse's are `Controls::default()`).
    pub fn for_space(space: &Space) -> Controls {
        let d = SimLayout::for_space(space).defaults;
        Controls {
            checkout_per_min: d.checkout_per_min,
            passers_per_min: d.passers_per_min,
            service_s: d.service_s,
            tills: d.tills,
            lane2: d.tills >= 2,
            ..Controls::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Observe,
    Spot,
    Respond,
}

impl Preset {
    pub fn parse(s: &str) -> Option<Preset> {
        match s {
            "observe" | "observe-flow" | "1" => Some(Preset::Observe),
            "spot" | "spot-a-queue" | "2" => Some(Preset::Spot),
            "respond" | "3" => Some(Preset::Respond),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioEvent {
    Rush,
    StationaryGroup,
    CameraDrop,
    StaffBreak,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEvent {
    pub clock: String,
    pub t: f64,
    pub kind: String,
    pub text: String,
    pub passage_los: Option<Los>,
    pub entrance_los: Option<Los>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueueInfo {
    pub length: u32,
    pub est_wait_s: f64,
    pub abandoned: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrendPoint {
    pub clock: String,
    pub queue: u32,
    pub passage_density: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Heat {
    pub cell_m: f64,
    pub cols: usize,
    pub rows: usize,
    pub values: Vec<f64>,
}

/// One checkout as the dashboard shows it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaneInfo {
    pub id: String,
    /// "Checkout 2", "Self-checkout 1".
    pub label: String,
    pub kind: LaneKind,
    /// Staffed and wanted open (self-checkouts are always open).
    pub open: bool,
    /// Open and not on a break.
    pub serving: bool,
    /// A customer is at the checkout right now.
    pub busy: bool,
    /// People in the line this checkout draws from (self-checkouts share one line).
    pub queue: u32,
    /// Average seconds per customer here.
    pub service_s: f64,
}

/// One checkout as the owner controls it (contract `CheckoutState`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckoutState {
    pub id: String,
    pub label: String,
    pub kind: LaneKind,
    /// Wanted open; self-checkouts are always open.
    pub open: bool,
    pub service_s: f64,
}

/// A change to one checkout by id (contract `CheckoutPatch`): fields left out stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CheckoutPatch {
    pub id: String,
    #[serde(default)]
    pub open: Option<bool>,
    #[serde(default)]
    pub service_s: Option<f64>,
}

/// How the line is laid out (contract `LineMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineMode {
    Normal,
    Folded,
    IntoAisle,
    Shared,
}

impl LineMode {
    pub fn label(self) -> &'static str {
        match self {
            LineMode::Normal => "normal line",
            LineMode::Folded => "fold the line",
            LineMode::IntoAisle => "send the line into the aisle",
            LineMode::Shared => "one shared line",
        }
    }
}

/// Everything in the dashboard `Frame` that comes from the floor itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub site_id: String,
    pub t: f64,
    pub clock: String,
    pub people: Vec<Person>,
    /// Staffed tills open and serving.
    pub lanes_open: u32,
    /// Every till (staffed first, then self-checkouts).
    pub lanes: Vec<LaneInfo>,
    pub barrier: Barrier,
    pub reroute: bool,
    pub records: Vec<ZoneRecord>,
    pub passage: Grade,
    pub entrance: Grade,
    pub alert: Alert,
    pub forecast: Forecast,
    pub queue: QueueInfo,
    pub trend: Vec<TrendPoint>,
    pub heat: Heat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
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
    checks: Vec<(f64, String, Los, Los)>,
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

fn mmss(s: f64) -> String {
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
                let selfs = layout.kinds[i] == LaneKind::SelfCheckout;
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
        let mut sim = Sim {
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

    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    /// Keep the open set and its count in step: at least one staffed checkout open, `tills` = how many.
    fn normalise_open(c: &mut Controls) {
        if !c.staffed_open.is_empty() && !c.staffed_open.iter().any(|&o| o) {
            c.staffed_open[0] = true;
        }
        let n = c.staffed_open.iter().filter(|&&o| o).count() as u32;
        if !c.staffed_open.is_empty() {
            c.tills = n;
        }
        c.lane2 = c.tills >= 2;
    }

    /// Open the lowest-numbered closed checkouts, or close the highest-numbered open ones, until `want`
    /// are open (1 to all of them).
    fn with_open_count(mut mask: Vec<bool>, want: u32) -> Vec<bool> {
        let want = (want as usize).clamp(1, mask.len().max(1));
        let mut open = mask.iter().filter(|&&o| o).count();
        while open < want {
            match mask.iter().position(|&o| !o) {
                Some(i) => mask[i] = true,
                None => break,
            }
            open += 1;
        }
        while open > want {
            match mask.iter().rposition(|&o| o) {
                Some(i) => mask[i] = false,
                None => break,
            }
            open -= 1;
        }
        mask
    }

    pub fn set_controls(&mut self, c: Controls) {
        self.apply_controls(c, true);
    }

    /// `set_controls` that keeps the clock of the next arrivals unless the arrival rates changed, so a
    /// future with a change and a future without it see the same customers arrive (plan panel mode).
    pub fn set_controls_keep_arrivals(&mut self, c: Controls) {
        self.apply_controls(c, false);
    }

    fn apply_controls(&mut self, c: Controls, resched: bool) {
        let old = self.controls.clone();
        let mut c = c;
        let n = self.layout.n_staffed;
        // Which staffed checkouts are open: an explicit set wins; otherwise the count (`tills`, or the
        // older `lane2` switch) opens or closes checkouts from the lowest numbers.
        if c.staffed_open.len() != n || c.staffed_open == old.staffed_open {
            let want = if c.tills != old.tills {
                c.tills
            } else if c.lane2 != old.lane2 {
                if c.lane2 { old.tills.max(2) } else { 1 }
            } else {
                old.tills
            };
            c.staffed_open = Sim::with_open_count(old.staffed_open.clone(), want);
        }
        Sim::normalise_open(&mut c);
        c.single_line &= self.layout.single_line;
        c.service_each.resize(self.layout.kinds.len(), None);
        for v in c.service_each.iter_mut() {
            *v = v.filter(|x| x.is_finite()).map(|x| x.clamp(1.0, 900.0));
        }
        if (c.checkout_per_min - old.checkout_per_min).abs() > 1e-9 {
            self.log(
                "scenario",
                format!("Checkout arrivals set to {:.0}/min", c.checkout_per_min),
            );
        }
        if (c.passers_per_min - old.passers_per_min).abs() > 1e-9 {
            self.log("scenario", format!("Passers set to {:.0}/min", c.passers_per_min));
        }
        if (c.service_s - old.service_s).abs() > 1e-9 {
            self.log(
                "scenario",
                format!("Service time set to {:.0} s per customer", c.service_s),
            );
        }
        for (i, (new, was)) in c.service_each.iter().zip(&old.service_each).enumerate() {
            if new != was
                && let (Some(label), Some(v)) = (self.layout.lane_labels.get(i), new)
            {
                self.log("scenario", format!("{label} set to {v:.0} s per customer"));
            }
        }
        if c.link != old.link {
            let text = match c.link {
                Link::FiveG => "Link: 5G slice (simulated), ~20 ms",
                Link::Wifi => "Link: crowded Wi-Fi (simulated), 2-3 s delay",
            };
            self.log("link", text.to_string());
        }
        let rates_changed = (c.checkout_per_min - old.checkout_per_min).abs() > 1e-9
            || (c.passers_per_min - old.passers_per_min).abs() > 1e-9;
        let open_changed = c.staffed_open != old.staffed_open;
        let layout_changed = c.barrier != old.barrier || c.reroute != old.reroute || c.single_line != old.single_line;
        let reseed = c.seed != old.seed;
        self.controls = c;
        if reseed {
            self.rng = Rng::new(self.controls.seed);
        }
        if self.controls.single_line != old.single_line {
            self.regroup_lines();
        }
        if open_changed {
            // open first, so there is always an anchor checkout for people to line up at
            for pass in [true, false] {
                for i in 0..self.layout.n_staffed {
                    let on = self.controls.staffed_open.get(i).copied().unwrap_or(false);
                    if on == pass && self.tills[i].wanted != on {
                        self.want_lane(i, on);
                    }
                }
            }
        }
        if layout_changed {
            self.rebuild_slots();
            let what = match (self.controls.single_line, self.controls.barrier, self.controls.reroute) {
                (true, _, _) => "Line merged into one shared line for all checkouts",
                (false, Barrier::Folded, true) => "Line folded into the barriers and redirected into the store",
                (false, Barrier::Folded, false) => "Line folded into the barriers",
                (false, Barrier::Straight, true) => "Line redirected into the store aisle",
                (false, Barrier::Straight, false) => "Line back to a straight barrier",
            };
            self.log("dispatch", what.to_string());
            if self.controls.single_line || self.controls.barrier == Barrier::Folded || self.controls.reroute {
                self.schedule_checks(what);
            }
        }
        if resched || rates_changed {
            self.schedule_arrivals();
        }
    }

    fn rebuild_slots(&mut self) {
        let (b, r, single) = (self.controls.barrier, self.controls.reroute, self.controls.single_line);
        self.slots = (0..self.layout.n_lines())
            .map(|l| self.layout.lane_slots(l, b, r, single))
            .collect();
        self.spill = self.layout.spill_slots(r);
    }

    /// Switch between one line per till and one shared line: people keep their order.
    fn regroup_lines(&mut self) {
        let n = self.layout.n_staffed;
        if self.controls.single_line {
            let mut all: Vec<u32> = (0..n)
                .flat_map(|l| self.lines[l].drain(..).collect::<Vec<_>>())
                .collect();
            let joined: HashMap<u32, f64> = self.agents.iter().map(|a| (a.id, a.join_t)).collect();
            all.sort_by(|a, b| joined[a].partial_cmp(&joined[b]).expect("finite"));
            self.lines[0].extend(all);
            for t in self.tills.iter_mut().filter(|t| t.kind == LaneKind::Staffed) {
                t.line = 0;
            }
        } else {
            for (i, t) in self.tills.iter_mut().enumerate().take(n) {
                t.line = i;
            }
            let open: Vec<usize> = (0..n).filter(|&i| self.tills[i].open).collect();
            let all: Vec<u32> = self.lines[0].drain(..).collect();
            for (k, id) in all.into_iter().enumerate() {
                let line = open.get(k % open.len().max(1)).copied().unwrap_or(0);
                self.lines[line].push_back(id);
            }
        }
    }

    pub fn apply_preset(&mut self, p: Preset) {
        let spec = self.layout.presets[match p {
            Preset::Observe => 0,
            Preset::Spot => 1,
            Preset::Respond => 2,
        }]
        .clone();
        let mut c = self.controls.clone();
        c.checkout_per_min = spec.checkout_per_min;
        if let Some(pp) = spec.passers_per_min {
            c.passers_per_min = pp;
        }
        if spec.reset_layout {
            c.barrier = Barrier::Straight;
            c.reroute = false;
            c.single_line = false;
            c.tills = spec.tills;
        } else {
            c.tills = c.tills.max(spec.tills);
        }
        c.lane2 = c.tills >= 2;
        c.staffed_open.clear(); // the preset's count decides which checkouts are open
        self.log("scenario", format!("Preset {}", spec.name));
        self.set_controls(c);
    }

    pub fn trigger(&mut self, e: ScenarioEvent) {
        match e {
            ScenarioEvent::Rush => {
                self.rush_until = self.t + 90.0;
                let extra = 8.0 * self.layout.demand_scale;
                self.log("scenario", format!("Event: rush, +{extra:.0}/min to checkout for 90 s"));
                self.schedule_arrivals();
            }
            ScenarioEvent::StationaryGroup => {
                self.group_in_walkway(4, 75.0);
                self.log("scenario", "Event: a group of 4 stops in the passage".into());
            }
            ScenarioEvent::CameraDrop => {
                self.frozen = Frozen {
                    waiting: Some(self.queue_len() as u32),
                    arrivals: Some(count_since(&self.joins, self.t, 60.0)),
                    passing: Some(count_since(&self.passes, self.t, 60.0)),
                };
                self.camera_down = Some((self.t, self.t + 40.0));
                self.log("scenario", "Event: camera cam2 stops sending frames for 40 s".into());
            }
            ScenarioEvent::StaffBreak => {
                if let Some(i) = (0..self.layout.n_staffed).rev().find(|&i| self.tills[i].open) {
                    self.tills[i].break_until = self.t + 120.0;
                    self.log(
                        "scenario",
                        format!("Event: cashier on {} takes a 2 min break", self.layout.lane_label(i)),
                    );
                }
            }
        }
    }

    /// `n` people (up to 6) walk in at the west end of the walkway and stand there for `hold_s`
    /// seconds from the moment they arrive.
    pub fn group_in_walkway(&mut self, n: usize, hold_s: f64) {
        self.group_hold_s = hold_s;
        let spot = self.layout.group_spot;
        let (a, b) = self.layout.west;
        for k in 0..n.min(6) {
            let u = self.rng.f64();
            let start = [a[0] + 0.3 * k as f64 + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
            let off = [
                spot[0] + [0.0, 0.55, 0.1, 0.6, 0.3, 0.85][k],
                spot[1] + [0.0, 0.1, 0.55, 0.6, 0.3, 0.3][k] - 0.3,
            ];
            self.spawn(
                start,
                PersonKind::Group,
                Goal::Group {
                    spot: off,
                    until: f64::INFINITY,
                },
                1.1,
            );
        }
    }

    /// The first staffed checkout that is open goes on a break for `secs` seconds (a cashier break).
    pub fn break_first_open(&mut self, secs: f64) {
        if let Some(i) = (0..self.layout.n_staffed).find(|&i| self.tills[i].open) {
            self.tills[i].break_until = self.t + secs;
            let label = self.layout.lane_label(i);
            self.log(
                "scenario",
                format!("Event: cashier on {label} takes a {:.0} min break", secs / 60.0),
            );
        }
    }

    /// Start again from an empty floor with the current controls.
    pub fn reset(&mut self) {
        let c = self.controls.clone();
        *self = Sim::new(self.space.clone(), c);
    }

    /// Apply an intervention as the floor team would (used by dispatch and the what-if engine).
    pub fn apply_action(&mut self, a: WhatIfId) {
        if let Some(c) = self.action_controls(a) {
            self.set_controls(c);
        }
    }

    /// `apply_action` that keeps the clock of the next arrivals, so the response is compared against
    /// exactly the same customers as the other futures (plan panel mode). Re-drawing arrivals at
    /// near-full load swings a 15-minute result by minutes on luck alone.
    pub fn apply_action_keep_arrivals(&mut self, a: WhatIfId) {
        if let Some(c) = self.action_controls(a) {
            self.set_controls_keep_arrivals(c);
        }
    }

    fn action_controls(&self, a: WhatIfId) -> Option<Controls> {
        let mut c = self.controls.clone();
        match a {
            WhatIfId::DoNothing => return None,
            WhatIfId::OpenLane2 => c.tills = (c.tills + 1).min(self.layout.n_staffed.max(1) as u32),
            WhatIfId::FoldLine => c.barrier = Barrier::Folded,
            WhatIfId::Reroute => c.reroute = true,
            WhatIfId::SingleLine => c.single_line = self.layout.single_line,
        }
        Some(c)
    }

    pub fn take_history(&mut self) -> Vec<HistoryEvent> {
        std::mem::take(&mut self.history)
    }

    pub fn alert_level(&self) -> AlertLevel {
        self.level
    }

    pub fn forecast(&self) -> &Forecast {
        &self.forecast
    }

    pub fn queue_len(&self) -> usize {
        self.lines.iter().map(|l| l.len()).sum()
    }

    /// Everyone waiting, in every line.
    fn waiting_ids(&self) -> impl Iterator<Item = &u32> {
        self.lines.iter().flat_map(|l| l.iter())
    }

    /// Seconds the tills have spent serving so far (summed over tills): customer called to done.
    pub fn busy_s(&self) -> f64 {
        self.busy_s
    }

    /// Staffed checkouts open and serving (self-checkouts are always open and not counted here).
    pub fn lanes_open(&self) -> u32 {
        self.tills
            .iter()
            .filter(|t| t.kind == LaneKind::Staffed && self.till_serving(t))
            .count() as u32
    }

    /// Staffed checkouts this site has (the most a plan can staff).
    pub fn max_tills(&self) -> u32 {
        self.layout.n_staffed.max(1) as u32
    }

    /// The responses this site offers, in display order.
    pub fn actions(&self) -> Vec<WhatIfId> {
        let mut v = WhatIfId::ALL.to_vec();
        if self.layout.single_line {
            v.push(WhatIfId::SingleLine);
        }
        v
    }

    pub fn single_line(&self) -> bool {
        self.controls.single_line
    }

    pub fn site_id(&self) -> &str {
        &self.space.id
    }

    pub fn overlapping(&self) -> bool {
        self.overlap_since.is_some()
    }

    pub fn passage_grade(&self) -> Grade {
        let (i, d) = self
            .win_ema
            .iter()
            .enumerate()
            .fold((0, 0.0), |b, (i, &d)| if d > b.1 { (i, d) } else { b });
        Grade {
            density: d,
            los: Los::from_density(d),
            worst_x: self.win_x.get(i).map(|x| x + 1.0),
        }
    }

    pub fn entrance_grade(&self) -> Grade {
        Grade {
            density: self.entrance_ema,
            los: Los::from_density(self.entrance_ema),
            worst_x: None,
        }
    }

    pub fn worst(&self) -> (Los, Los) {
        (self.worst_passage, self.worst_entrance)
    }

    pub fn waits(&self) -> &[f64] {
        &self.waits
    }

    pub fn abandoned(&self) -> u32 {
        self.abandoned
    }

    /// Wait of everyone still in line right now (for averaging at the end of a horizon).
    pub fn current_waits(&self) -> Vec<f64> {
        self.waiting_ids()
            .filter_map(|id| self.agents.iter().find(|a| a.id == *id))
            .map(|a| self.t - a.join_t)
            .collect()
    }

    /// Staff a checkout immediately (a plan that starts with several checkouts open).
    pub fn open_lane_now(&mut self, i: usize) {
        if i >= self.layout.n_staffed || self.tills[i].open {
            return;
        }
        let mut c = self.controls.clone();
        if c.staffed_open.len() == self.layout.n_staffed {
            c.staffed_open[i] = true;
            Sim::normalise_open(&mut c);
        } else {
            c.tills = c.tills.max(i as u32 + 1);
            c.lane2 = c.tills >= 2;
        }
        self.controls = c;
        let post = self.layout.staff_posts[i];
        if self.tills[i].staff.is_none() {
            let id = self.spawn(post, PersonKind::Staff, Goal::Staff(i), 1.0);
            self.tills[i].staff = Some(id);
        }
        self.tills[i].wanted = true;
        self.tills[i].open = true;
        self.tills[i].opens_at = None;
    }

    /// Compact positions for replays: [x, y, code] with 0 shopper, 1 passer-by, 2 staff, 3 group,
    /// 4 waiting in line.
    pub fn people_codes(&self) -> Vec<[f64; 3]> {
        self.agents
            .iter()
            .map(|a| {
                let code = match (a.kind, a.goal) {
                    (_, Goal::Queue) => 4.0,
                    (PersonKind::Staff, _) => 2.0,
                    (PersonKind::Group, _) => 3.0,
                    (PersonKind::Passer, _) => 1.0,
                    _ => 0.0,
                };
                [
                    (a.pos[0] * 100.0).round() / 100.0,
                    (a.pos[1] * 100.0).round() / 100.0,
                    code,
                ]
            })
            .collect()
    }

    /// Waits of people who joined the line at or after `t0`: served ones plus those still waiting
    /// (time so far). This is the fair comparison between responses; averaging only the people
    /// served would reward a slow till for serving fewer of the long-waiting backlog.
    pub fn waits_of_joiners_since(&self, t0: f64) -> Vec<f64> {
        let mut out: Vec<f64> = self
            .wait_log
            .iter()
            .filter(|(j, _)| *j >= t0)
            .map(|(_, w)| *w)
            .collect();
        out.extend(
            self.waiting_ids()
                .filter_map(|id| self.agents.iter().find(|a| a.id == *id))
                .filter(|a| a.join_t >= t0)
                .map(|a| self.t - a.join_t),
        );
        out
    }

    /// Arrival rate the scenario is generating right now (per min).
    pub fn demand_per_min(&self) -> f64 {
        self.controls.checkout_per_min
            + if self.t < self.rush_until {
                8.0 * self.layout.demand_scale
            } else {
                0.0
            }
    }

    pub fn step(&mut self, dt: f64) {
        self.t += dt;
        self.spawn_arrivals();
        self.update_tills();
        self.assign_tills();
        self.move_agents(dt);
        self.measure(dt);
        if self.t - self.last_eval >= 0.5 {
            self.last_eval = self.t;
            self.update_forecast();
            self.update_alert();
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

    pub fn snapshot(&self) -> Snapshot {
        let people = self
            .agents
            .iter()
            .map(|a| Person {
                id: a.id,
                x: (a.pos[0] * 100.0).round() / 100.0,
                y: (a.pos[1] * 100.0).round() / 100.0,
                kind: a.kind,
                state: match a.goal {
                    Goal::Queue if a.arrived => PersonState::Queuing,
                    Goal::Queue => PersonState::Walking,
                    Goal::Serving(_) => PersonState::Serving,
                    _ if a.speed < 0.1 => PersonState::Standing,
                    _ => PersonState::Walking,
                },
            })
            .collect();
        let q = self.queue_len() as u32;
        let cap = self.capacity_per_min().max(0.1);
        let lanes = self
            .tills
            .iter()
            .enumerate()
            .map(|(i, t)| LaneInfo {
                id: self.layout.lane_ids[i].clone(),
                label: self.layout.lane_label(i),
                kind: t.kind,
                open: t.open,
                serving: self.till_serving(t),
                busy: t.busy.is_some(),
                queue: self.lines[t.line].len() as u32,
                service_s: (self.till_service_s(i) * 10.0).round() / 10.0,
            })
            .collect();
        Snapshot {
            site_id: self.space.id.clone(),
            t: self.t,
            clock: self.clock(),
            people,
            lanes_open: self.lanes_open(),
            lanes,
            barrier: self.controls.barrier,
            reroute: self.controls.reroute,
            records: self.records(),
            passage: self.passage_grade(),
            entrance: self.entrance_grade(),
            alert: self.alert.clone(),
            forecast: self.forecast.clone(),
            queue: QueueInfo {
                length: q,
                est_wait_s: (q as f64 / cap * 60.0).round(),
                abandoned: self.abandoned,
            },
            trend: self.trend.iter().cloned().collect(),
            heat: Heat {
                cell_m: 0.5,
                cols: self.heat_cols,
                rows: self.heat_rows,
                values: self.heat.iter().map(|v| (v * 100.0).round() / 100.0).collect(),
            },
        }
    }

    // ----- internals --------------------------------------------------------------------------

    fn log(&mut self, kind: &str, text: String) {
        let (p, e) = (self.passage_grade().los, self.entrance_grade().los);
        self.history.push(HistoryEvent {
            clock: self.clock(),
            t: self.t,
            kind: kind.into(),
            text,
            passage_los: Some(p),
            entrance_los: Some(e),
        });
    }

    fn schedule_checks(&mut self, what: &str) {
        let (p, e) = (self.passage_grade().los, self.entrance_grade().los);
        for dt in [60.0, 180.0] {
            self.checks.push((self.t + dt, what.to_string(), p, e));
        }
    }

    fn run_checks(&mut self) {
        let due: Vec<_> = self.checks.iter().filter(|c| c.0 <= self.t).cloned().collect();
        self.checks.retain(|c| c.0 > self.t);
        for (_, what, p0, e0) in due {
            let p = self.passage_grade();
            let e = self.entrance_grade();
            let mut text = format!(
                "Check after \"{what}\": passage LOS {} ({:.2} p/m², was {}) · entrance LOS {} (was {})",
                p.los.letter(),
                p.density,
                p0.letter(),
                e.los.letter(),
                e0.letter()
            );
            if e.los > e0 && e.los >= Los::C {
                text.push_str(". Blockage has shifted toward the entrance");
            } else if p.los < Los::D && e.los < Los::D {
                text.push_str(". Passage and entrance clear");
            }
            self.log("check", text);
        }
    }

    /// Whether someone arriving at `p` would actually walk in. Real people don't push into a packed
    /// crowd: past Fruin LOS F (> 2.15 people/m², here 7+ people within 1 m) they go round or turn
    /// back, and no floor holds more than 1.5 people/m² overall. Without this, a floor where more
    /// people arrive than can leave grows without limit (2,163 people on 280 m² after 2.75 h).
    fn room_at(&self, p: Pt) -> bool {
        const CROWD_R: f64 = 1.0;
        const CROWD_N: usize = 7;
        let cap = (self.space.width_m * self.space.depth_m * 1.5).clamp(50.0, 3000.0) as usize;
        if self.agents.len() >= cap {
            return false;
        }
        self.agents
            .iter()
            .filter(|a| dist(a.pos, p) < CROWD_R)
            .take(CROWD_N)
            .count()
            < CROWD_N
    }

    fn spawn(&mut self, pos: Pt, kind: PersonKind, goal: Goal, speed_factor: f64) -> u32 {
        // plans drawn in the editor: nobody appears inside a fixture (they could never get out)
        let pos = if self.layout.robust { self.standable(pos) } else { pos };
        let id = self.next_id;
        self.next_id += 1;
        let v0 = (self.rng.normal(self.controls.walk_speed, 0.12) * speed_factor).clamp(0.6, 1.9);
        self.agents.push(Agent {
            id,
            pos,
            kind,
            goal,
            v0,
            speed: 0.0,
            still_s: 0.0,
            stuck_s: 0.0,
            join_t: 0.0,
            arrived: false,
            service_end: 0.0,
            prev_x: pos[self.layout.passage_axis],
        });
        id
    }

    fn schedule_arrivals(&mut self) {
        let t = self.t;
        let rate = self.demand_per_min();
        self.next_shopper = if rate > 0.0 {
            t + self.rng.exp(60.0 / rate)
        } else {
            f64::INFINITY
        };
        let pr = self.controls.passers_per_min;
        self.next_passer = if pr > 0.0 {
            t + self.rng.exp(60.0 / pr)
        } else {
            f64::INFINITY
        };
        self.next_browser = t + self.rng.exp(60.0 / self.browse_rate());
    }

    /// Shoppers who only look around enter at this rate (per min); it follows demand where the
    /// site says so (a busier day fills the store).
    fn browse_rate(&self) -> f64 {
        let l = &self.layout;
        if l.browse_ref_demand > 0.0 {
            l.browse_per_min * (self.demand_per_min() / l.browse_ref_demand).clamp(0.4, 2.0)
        } else {
            l.browse_per_min
        }
    }

    /// A browse spot with a little scatter; in a packed store a scatter that lands in a fixture is dropped.
    fn scatter(&mut self, spot: Pt) -> Pt {
        let p = [spot[0] + self.rng.range(-0.4, 0.4), spot[1] + self.rng.range(-0.2, 0.2)];
        if self.layout.buyers_in_store && self.space.solid_at(p) {
            spot
        } else {
            p
        }
    }

    /// Shoppers already in the store when the floor starts (sites that have a busy floor).
    fn populate(&mut self) {
        if self.layout.initial_browsers == 0 {
            return;
        }
        let ratio = if self.layout.browse_ref_demand > 0.0 {
            self.browse_rate() / self.layout.browse_per_min
        } else {
            1.0
        };
        let n = (self.layout.initial_browsers as f64 * ratio).round() as usize;
        let (_, hi) = self.layout.browse_dwell_s;
        for _ in 0..n {
            let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
            let spot = self.scatter(spot);
            let until = self.t + self.rng.range(1.0, hi);
            let id = self.spawn(
                spot,
                PersonKind::Shopper,
                Goal::Browse {
                    spot,
                    until,
                    buyer: false,
                },
                0.9,
            );
            if let Some(a) = self.agents.iter_mut().find(|a| a.id == id) {
                a.arrived = true;
            }
        }
    }

    /// The nearest place to `p` where a person can stand (itself when it is free).
    fn standable(&self, p: Pt) -> Pt {
        if self.nav.grid.free_at(Mode::Queue, p) {
            return p;
        }
        for k in 1..=24 {
            let r = 0.25 * k as f64;
            for step in 0..16 {
                let ang = step as f64 * std::f64::consts::TAU / 16.0;
                let cand = [p[0] + r * ang.cos(), p[1] + r * ang.sin()];
                if self.nav.grid.free_at(Mode::Queue, cand) {
                    return cand;
                }
            }
        }
        p
    }

    fn random_on(&mut self, seg: (Pt, Pt)) -> Pt {
        let u = self.rng.f64();
        [
            seg.0[0] + (seg.1[0] - seg.0[0]) * u,
            seg.0[1] + (seg.1[1] - seg.0[1]) * u,
        ]
    }

    fn entrance_spawn(&mut self) -> Pt {
        let e = self.layout.entrance;
        let j = self.rng.range(-1.0, 1.0);
        if self.layout.entrance_axis == 0 {
            [e[0] + j, e[1]]
        } else {
            [e[0], e[1] + j]
        }
    }

    fn spawn_arrivals(&mut self) {
        // shoppers who will check out (rate = the organisers' arrivals slider)
        while self.t >= self.next_shopper {
            let rate = self.demand_per_min();
            self.next_shopper += if rate > 0.0 {
                self.rng.exp(60.0 / rate)
            } else {
                f64::INFINITY
            };
            // Browse briefly so the arrival rate at the queue follows the slider within ~20 s.
            let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
            let spot = self.scatter(spot);
            let until = self.rng.range(self.layout.buyer_dwell_s.0, self.layout.buyer_dwell_s.1);
            // buyers who are already shopping appear in the store; at the concourse they walk in
            let p = if self.layout.buyers_in_store {
                spot
            } else {
                self.entrance_spawn()
            };
            if !self.room_at(p) {
                continue;
            }
            if !self.layout.buyers_in_store {
                self.entries.push_back(self.t);
            }
            self.spawn(
                p,
                PersonKind::Shopper,
                Goal::Browse {
                    spot,
                    until,
                    buyer: true,
                },
                1.0,
            );
        }
        // shoppers who only browse
        while self.t >= self.next_browser {
            self.next_browser += self.rng.exp(60.0 / self.browse_rate());
            let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
            let until = self
                .rng
                .range(self.layout.browse_dwell_s.0, self.layout.browse_dwell_s.1);
            let p = self.entrance_spawn();
            if !self.room_at(p) {
                continue;
            }
            self.spawn(
                p,
                PersonKind::Shopper,
                Goal::Browse {
                    spot,
                    until,
                    buyer: false,
                },
                0.9,
            );
            self.entries.push_back(self.t);
        }
        // passers on the concourse
        while self.t >= self.next_passer {
            let pr = self.controls.passers_per_min;
            self.next_passer += if pr > 0.0 {
                self.rng.exp(60.0 / pr)
            } else {
                f64::INFINITY
            };
            let r = self.rng.f64();
            let via_entrance = r >= 0.85;
            let (from, to) = if r < 0.35 {
                (self.random_on(self.layout.west), self.random_on(self.layout.east))
            } else if r < 0.7 {
                (self.random_on(self.layout.east), self.random_on(self.layout.west))
            } else if r < 0.85 {
                let side = if self.rng.chance(0.5) {
                    self.layout.west
                } else {
                    self.layout.east
                };
                let f = self.random_on(side);
                (f, self.layout.entrance_out)
            } else {
                let side = if self.rng.chance(0.5) {
                    self.layout.west
                } else {
                    self.layout.east
                };
                let to = self.random_on(side);
                (self.entrance_spawn(), to)
            };
            if !self.room_at(from) {
                continue;
            }
            if via_entrance {
                self.entries.push_back(self.t);
            }
            self.spawn(from, PersonKind::Passer, Goal::Exit(to), 1.0);
        }
    }

    fn till_serving(&self, t: &Till) -> bool {
        t.open && self.t >= t.break_until
    }

    fn capacity_per_min(&self) -> f64 {
        self.tills
            .iter()
            .enumerate()
            .filter(|(_, t)| self.till_serving(t))
            .map(|(i, _)| 60.0 / self.till_service_s(i).max(1.0))
            .sum()
    }

    /// What the open checkouts could serve per minute if nobody were on a break: the staffed ones open
    /// (at least one) plus the self-checkouts.
    pub fn nominal_capacity_per_min(&self) -> f64 {
        let open: Vec<usize> = (0..self.layout.n_staffed)
            .filter(|&i| self.till_serving(&self.tills[i]))
            .collect();
        let staffed: f64 = if open.is_empty() {
            60.0 / self.till_service_s(0).max(1.0)
        } else {
            open.iter().map(|&i| 60.0 / self.till_service_s(i).max(1.0)).sum()
        };
        let selfs: f64 = (self.layout.n_staffed..self.layout.kinds.len())
            .map(|i| 60.0 / self.till_service_s(i).max(1.0))
            .sum();
        staffed + selfs
    }

    /// What the checkouts the supervisor wants open could serve per minute once their cashiers are at
    /// them (the self-checkouts always count). `nominal_capacity_per_min` counts only those serving now.
    pub fn planned_capacity_per_min(&self) -> f64 {
        (0..self.layout.kinds.len())
            .filter(|&i| {
                self.layout.kinds[i] == LaneKind::SelfCheckout
                    || self.controls.staffed_open.get(i).copied().unwrap_or(i == 0)
            })
            .map(|i| 60.0 / self.till_service_s(i).max(1.0))
            .sum()
    }

    /// Mean service time of a checkout kind (s): self-checkouts are slower per customer.
    fn service_mean(&self, kind: LaneKind) -> f64 {
        match kind {
            LaneKind::Staffed => self.controls.service_s,
            LaneKind::SelfCheckout => self.controls.service_s * self.layout.self_factor,
        }
    }

    /// Average seconds per customer at checkout `i` (its own setting, else the default for its kind).
    pub fn till_service_s(&self, i: usize) -> f64 {
        let own = self.controls.service_each.get(i).copied().flatten();
        own.unwrap_or_else(|| self.service_mean(self.layout.kinds.get(i).copied().unwrap_or(LaneKind::Staffed)))
    }

    /// Every checkout as the owner controls it: staffed first, then self-checkouts.
    pub fn checkout_states(&self) -> Vec<CheckoutState> {
        (0..self.layout.kinds.len())
            .map(|i| CheckoutState {
                id: self.layout.lane_ids[i].clone(),
                label: self.layout.lane_label(i),
                kind: self.layout.kinds[i],
                open: self.layout.kinds[i] == LaneKind::SelfCheckout
                    || self.controls.staffed_open.get(i).copied().unwrap_or(i == 0),
                service_s: (self.till_service_s(i) * 10.0).round() / 10.0,
            })
            .collect()
    }

    /// The line layout the controls describe.
    pub fn line_mode(&self) -> LineMode {
        let c = &self.controls;
        if c.single_line {
            LineMode::Shared
        } else if c.barrier == Barrier::Folded {
            LineMode::Folded
        } else if c.reroute {
            LineMode::IntoAisle
        } else {
            LineMode::Normal
        }
    }

    /// Does this site offer one shared line?
    pub fn offers_shared_line(&self) -> bool {
        self.layout.single_line
    }

    /// The controls after changing some checkouts by id (open/close, seconds per customer). Nothing is
    /// applied; the error is a plain sentence for the owner.
    pub fn controls_with_patches(&self, patches: &[CheckoutPatch]) -> Result<Controls, String> {
        self.apply_patches(self.controls.clone(), patches)
    }

    /// `controls_with_patches` on a given set of controls (a request in the middle of being merged).
    pub fn apply_patches(&self, c: Controls, patches: &[CheckoutPatch]) -> Result<Controls, String> {
        let mut c = c;
        let n = self.layout.n_staffed;
        if c.staffed_open.len() != n {
            c.staffed_open = Sim::with_open_count(vec![true; n], c.tills);
        }
        c.service_each.resize(self.layout.kinds.len(), None);
        for p in patches {
            let i = self
                .layout
                .lane_ids
                .iter()
                .position(|id| *id == p.id)
                .ok_or_else(|| format!("There is no checkout with id \"{}\" on this floor.", p.id))?;
            if let Some(v) = p.service_s {
                if !v.is_finite() || v <= 0.0 {
                    return Err(format!(
                        "Seconds per customer for {} must be above 0.",
                        self.layout.lane_label(i)
                    ));
                }
                c.service_each[i] = Some(v.clamp(1.0, 900.0));
            }
            if let Some(open) = p.open
                && i < n
            {
                c.staffed_open[i] = open;
            }
        }
        if !c.staffed_open.iter().any(|&o| o) {
            return Err("At least one staffed checkout has to stay open.".into());
        }
        Sim::normalise_open(&mut c);
        Ok(c)
    }

    /// The controls for a line mode (normal = straight, no aisle, no shared line).
    pub fn controls_with_line(&self, mode: LineMode) -> Result<Controls, String> {
        self.apply_line(self.controls.clone(), mode)
    }

    /// `controls_with_line` on a given set of controls.
    pub fn apply_line(&self, c: Controls, mode: LineMode) -> Result<Controls, String> {
        let mut c = c;
        match mode {
            LineMode::Normal => (c.barrier, c.reroute, c.single_line) = (Barrier::Straight, false, false),
            LineMode::Folded => (c.barrier, c.reroute, c.single_line) = (Barrier::Folded, false, false),
            LineMode::IntoAisle => (c.barrier, c.reroute, c.single_line) = (Barrier::Straight, true, false),
            LineMode::Shared => {
                if !self.layout.single_line {
                    return Err(format!(
                        "One shared line needs 3 or more checkouts with at least 2 staffed; this floor has {} ({} staffed).",
                        self.layout.kinds.len(),
                        self.layout.n_staffed
                    ));
                }
                (c.barrier, c.reroute, c.single_line) = (Barrier::Straight, false, true);
            }
        }
        Ok(c)
    }

    /// The staffed checkout that anchors the lines: the lowest-numbered one wanted open.
    fn anchor(&self) -> usize {
        (0..self.layout.n_staffed).find(|&i| self.tills[i].wanted).unwrap_or(0)
    }

    fn want_lane(&mut self, i: usize, on: bool) {
        if i >= self.layout.n_staffed {
            return;
        }
        let cap = self.layout.lane_label(i);
        self.tills[i].wanted = on;
        if on && !self.tills[i].open && self.tills[i].staff.is_none() {
            let home = self.layout.staff_home;
            let id = self.spawn(home, PersonKind::Staff, Goal::Staff(i), 1.0);
            self.tills[i].staff = Some(id);
            self.log("dispatch", format!("{cap} requested: staff on the way"));
        } else if !on && (self.tills[i].open || self.tills[i].opens_at.is_some() || self.tills[i].staff.is_some()) {
            self.tills[i].open = false;
            self.tills[i].opens_at = None;
            if i != self.anchor() && !self.controls.single_line {
                // the line merges into the shortest line that stays open
                let line = self.tills[i].line;
                let back: Vec<u32> = self.lines[line].drain(..).collect();
                let dst = self.shortest_open_line().unwrap_or(0);
                self.lines[dst].extend(back);
            }
            self.log("dispatch", format!("{cap} closing after the current customer"));
        }
    }

    /// The shortest line among the open staffed checkouts (ties: the lowest-numbered).
    fn shortest_open_line(&self) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        let anchor = self.anchor();
        for i in 0..self.layout.n_staffed {
            if i == anchor || self.tills[i].open {
                let line = self.tills[i].line;
                let len = self.lines[line].len();
                if best.is_none_or(|(_, l)| len < l) {
                    best = Some((line, len));
                }
            }
        }
        best.map(|(line, _)| line)
    }

    fn update_tills(&mut self) {
        for i in 0..self.layout.n_staffed {
            // staff arrived → 10 s to log in and open
            if self.tills[i].wanted && !self.tills[i].open {
                if let Some(at) = self.tills[i].opens_at {
                    if self.t >= at {
                        self.tills[i].open = true;
                        self.tills[i].opens_at = None;
                        let moved = if self.controls.single_line {
                            0
                        } else {
                            self.balance_lines(i)
                        };
                        let cap = self.layout.lane_label(i);
                        let text = if self.controls.single_line {
                            format!("{cap} open; it draws from the shared line")
                        } else {
                            format!("{cap} open; {moved} people moved from the back of the line")
                        };
                        self.log("dispatch", text);
                        self.schedule_checks(&format!("Open {cap}"));
                    }
                } else if let Some(sid) = self.tills[i].staff {
                    let post = self.layout.staff_posts[i];
                    if self.agents.iter().any(|a| a.id == sid && dist(a.pos, post) < 0.4) {
                        self.tills[i].opens_at = Some(self.t + 10.0);
                    }
                }
            }
            // closed and idle → staff leaves
            if !self.tills[i].wanted
                && !self.tills[i].open
                && self.tills[i].busy.is_none()
                && let Some(sid) = self.tills[i].staff.take()
                && let Some(a) = self.agents.iter_mut().find(|a| a.id == sid)
            {
                a.goal = Goal::StaffLeave;
            }
        }
    }

    /// Next customer for a free till: its own line, else the head of another staffed line whose
    /// till is away or whose line has more than one waiting.
    fn steal_from(&mut self, i: usize) -> Option<u32> {
        if self.tills[i].kind != LaneKind::Staffed {
            return None;
        }
        let own = self.tills[i].line;
        let mut best: Option<(usize, usize)> = None;
        for j in 0..self.layout.n_staffed {
            let line = self.tills[j].line;
            if line == own {
                continue;
            }
            let len = self.lines[line].len();
            if len == 0 || (self.till_serving(&self.tills[j]) && len <= 1) {
                continue;
            }
            if best.is_none_or(|(_, l)| len > l) {
                best = Some((line, len));
            }
        }
        best.and_then(|(line, _)| self.lines[line].pop_front())
    }

    fn assign_tills(&mut self) {
        for i in 0..self.tills.len() {
            if !self.till_serving(&self.tills[i]) || self.tills[i].busy.is_some() {
                continue;
            }
            if let Some(id) = self.tills[i].clearing {
                let at_till = self
                    .agents
                    .iter()
                    .any(|a| a.id == id && dist(a.pos, self.layout.lanes[i]) < 0.9);
                if at_till {
                    continue;
                }
                self.tills[i].clearing = None;
            }
            let own = self.tills[i].line;
            let id = match self.lines[own].pop_front() {
                Some(id) => id,
                None => match self.steal_from(i) {
                    Some(id) => id,
                    None => continue,
                },
            };
            self.tills[i].busy = Some(id);
            let t = self.t;
            // the service clock starts when the till calls the customer (walking up is part of it)
            let mean = self.till_service_s(i);
            let service = self.rng.gamma_int(4, mean).max(2.0);
            self.busy_s += service;
            if let Some(a) = self.agents.iter_mut().find(|a| a.id == id) {
                self.waits.push(t - a.join_t);
                self.wait_log.push((a.join_t, t - a.join_t));
                a.goal = Goal::ToTill(i);
                a.arrived = false;
                a.service_end = t + service;
            }
        }
    }

    /// Queue length above which newcomers may walk out instead of joining.
    fn abandon_limit(&self) -> usize {
        self.layout.abandon_fixed.unwrap_or_else(|| self.line_capacity() + 14)
    }

    /// Pick a line for a shopper who is ready to pay: some choose a self-checkout, the rest the
    /// shortest open staffed line.
    fn pick_line(&mut self) -> usize {
        let self_line = self.layout.n_staffed;
        if self.layout.has_self() && self.rng.chance(self.layout.self_share) && self.lines[self_line].len() < 12 {
            self_line
        } else {
            self.shortest_open_line().unwrap_or(0)
        }
    }

    /// Does a line still have an open till drawing from it?
    fn line_usable(&self, line: usize) -> bool {
        let anchor = self.anchor();
        self.tills
            .iter()
            .enumerate()
            .any(|(i, t)| t.line == line && (t.open || i == anchor || t.kind == LaneKind::SelfCheckout))
    }

    /// A shopper is ready to pay: join the line now, or head for the back of it.
    fn start_queueing(&mut self, idx: usize) {
        if self.layout.buyers_in_store {
            let line = self.pick_line();
            self.agents[idx].goal = Goal::Heading(line);
            self.agents[idx].arrived = false;
        } else {
            self.join_queue(idx, None);
        }
    }

    fn join_queue(&mut self, idx: usize, preferred: Option<usize>) {
        if self.queue_len() > self.abandon_limit() && self.rng.chance(ABANDON_P) {
            self.abandoned += 1;
            let to = self.layout.entrance_out;
            self.agents[idx].goal = Goal::Exit(to);
            return;
        }
        self.agents[idx].goal = Goal::Queue;
        self.agents[idx].join_t = self.t;
        self.agents[idx].arrived = false;
        let line = match preferred {
            Some(l) if self.line_usable(l) => l,
            Some(_) => self.shortest_open_line().unwrap_or(0),
            None => self.pick_line(),
        };
        self.lines[line].push_back(self.agents[idx].id);
        self.joins.push_back(self.t);
        self.peak_queue = self.peak_queue.max(self.queue_len() as u32);
    }

    /// When another till opens, people at the back of the longest lines move to the new one.
    fn balance_lines(&mut self, new: usize) -> usize {
        let nl = self.tills[new].line;
        let anchor = self.anchor();
        let mut moved = 0;
        loop {
            let mut src: Option<(usize, usize)> = None;
            for j in 0..self.layout.n_staffed {
                let line = self.tills[j].line;
                if j == new || line == nl || !(j == anchor || self.tills[j].open) {
                    continue;
                }
                let len = self.lines[line].len();
                if src.is_none_or(|(_, l)| len > l) {
                    src = Some((line, len));
                }
            }
            let Some((line, len)) = src else { break };
            if len <= self.lines[nl].len() + 1 {
                break;
            }
            let Some(id) = self.lines[line].pop_back() else { break };
            self.lines[nl].push_back(id);
            moved += 1;
        }
        moved
    }

    fn slot_for(&self, line: usize, rank: usize) -> Pt {
        let lane = &self.slots[line];
        if rank < lane.len() {
            return lane[rank];
        }
        if self.layout.shares_spill(line) && !self.spill.is_empty() {
            // beyond the lane: the staffed lines share one overflow route, in line order
            let before: usize = (0..line)
                .filter(|&j| self.layout.shares_spill(j))
                .map(|j| self.lines[j].len().saturating_sub(self.slots[j].len()))
                .sum();
            let k = rank - lane.len() + before;
            return match self.spill.get(k) {
                Some(p) => *p,
                None => {
                    let last = self.spill[self.spill.len() - 1];
                    let e = (k - self.spill.len()) as f64;
                    [last[0] + 0.5 * (e % 6.0), last[1] + 0.5 * (e / 6.0).floor()]
                }
            };
        }
        // beyond the drawn line: bunch up at the end of the overflow
        let last = *lane.last().unwrap_or(&[10.0, 11.5]);
        let k = (rank - lane.len()) as f64;
        [last[0] - 0.5 * (k % 6.0), last[1] - 0.5 * (k / 6.0).floor()]
    }

    fn exit_choice(&mut self) -> Pt {
        let r = self.rng.f64();
        if r < self.layout.exit_p_main {
            self.layout.exit_out
        } else if r < self.layout.exit_p_main + self.layout.exit_p_west {
            self.random_on(self.layout.west)
        } else {
            self.random_on(self.layout.east)
        }
    }

    fn move_agents(&mut self, dt: f64) {
        let ranks: HashMap<u32, (usize, usize)> = (0..self.lines.len())
            .flat_map(|l| self.lines[l].iter().enumerate().map(move |(r, id)| (*id, (l, r))))
            .collect();
        // spatial hash, 1 m buckets
        let bw = self.space.width_m.ceil() as usize + 1;
        let bh = self.space.depth_m.ceil() as usize + 1;
        let mut buckets: Vec<Vec<usize>> = vec![vec![]; bw * bh];
        for (i, a) in self.agents.iter().enumerate() {
            let bx = (a.pos[0].max(0.0) as usize).min(bw - 1);
            let by = (a.pos[1].max(0.0) as usize).min(bh - 1);
            buckets[by * bw + bx].push(i);
        }
        let mut moves: Vec<(Pt, f64)> = Vec::with_capacity(self.agents.len());
        let mut heading_done: Vec<(usize, usize)> = vec![];
        let soft_browsers = self.layout.buyers_in_store;
        for (i, a) in self.agents.iter().enumerate() {
            let (target, mode, standing) = match a.goal {
                Goal::Browse { spot, .. } => (spot, Mode::Walk, a.arrived),
                Goal::Queue => {
                    let (l, r) = *ranks.get(&a.id).unwrap_or(&(0, 0));
                    (self.slot_for(l, r), Mode::Queue, false)
                }
                Goal::Heading(l) => {
                    let l = if self.line_usable(l) {
                        l
                    } else {
                        self.shortest_open_line().unwrap_or(0)
                    };
                    (self.slot_for(l, self.lines[l].len()), Mode::Queue, false)
                }
                Goal::ToTill(t) => (self.layout.lanes[t], Mode::Queue, false),
                Goal::Serving(t) => (self.layout.lanes[t], Mode::Queue, true),
                Goal::Exit(p) => (p, Mode::Walk, false),
                Goal::Group { spot, .. } => (spot, Mode::Walk, a.arrived),
                Goal::Staff(t) => (self.layout.staff_posts[t], Mode::Queue, a.arrived),
                Goal::StaffLeave => (self.layout.staff_home, Mode::Queue, false),
            };
            if standing {
                moves.push((a.pos, 0.0));
                continue;
            }
            // leaving the stanchion lane needs the queue grid
            let mode = if mode == Mode::Walk && !self.nav.grid.free_at(Mode::Walk, a.pos) {
                Mode::Queue
            } else {
                mode
            };
            let (mut e, remaining) = self.nav.direction(mode, a.pos, target);
            let near_goal = remaining < 0.9;
            if let Goal::Heading(l) = a.goal
                && remaining < 1.5
            {
                heading_done.push((i, l));
            }
            // neighbour repulsion
            let (bx, by) = (
                (a.pos[0].max(0.0) as usize).min(bw - 1),
                (a.pos[1].max(0.0) as usize).min(bh - 1),
            );
            let mut rep = [0.0, 0.0];
            let mut gap = f64::INFINITY;
            // Squeeze through: staff move behind counters and through their own colleagues, and anyone
            // stuck for more than 3 s edges past (people do in real crowds). Without this, a called
            // customer wedged in the line holds the till forever and the run is meaningless.
            let ghost = a.kind == PersonKind::Staff || a.stuck_s > 3.0;
            let ghost_k = if ghost { 0.0 } else { 1.0 };
            for yy in by.saturating_sub(1)..=(by + 1).min(bh - 1) {
                for xx in bx.saturating_sub(1)..=(bx + 1).min(bw - 1) {
                    for &j in &buckets[yy * bw + xx] {
                        if j == i {
                            continue;
                        }
                        let b = &self.agents[j];
                        let dx = a.pos[0] - b.pos[0];
                        let dy = a.pos[1] - b.pos[1];
                        let d = (dx * dx + dy * dy).sqrt().max(1e-3);
                        if d > 1.5 {
                            continue;
                        }
                        // in a packed store people step round those who stand and browse
                        let soft = if soft_browsers && b.arrived && matches!(b.goal, Goal::Browse { .. }) {
                            0.3
                        } else {
                            1.0
                        };
                        let k = ghost_k * soft * if near_goal { 0.25 } else { 1.0 } * REP_A * ((L - d) / REP_D).exp();
                        rep[0] += k * dx / d;
                        rep[1] += k * dy / d;
                    }
                }
            }
            e = [e[0] + rep[0].clamp(-3.0, 3.0), e[1] + rep[1].clamp(-3.0, 3.0)];
            let n = (e[0] * e[0] + e[1] * e[1]).sqrt();
            if n < 1e-6 {
                moves.push((a.pos, 0.0));
                continue;
            }
            e = [e[0] / n, e[1] / n];
            if a.stuck_s > 2.0 {
                // sidestep to break deadlocks
                let s = if a.id % 2 == 0 { 1.0 } else { -1.0 };
                e = [e[0] * 0.5 - s * e[1] * 0.866, e[1] * 0.5 + s * e[0] * 0.866];
            }
            // gap ahead along the heading
            for yy in by.saturating_sub(1)..=(by + 1).min(bh - 1) {
                for xx in bx.saturating_sub(1)..=(bx + 1).min(bw - 1) {
                    for &j in &buckets[yy * bw + xx] {
                        if j == i {
                            continue;
                        }
                        if ghost {
                            continue;
                        }
                        let b = &self.agents[j];
                        if soft_browsers && b.arrived && matches!(b.goal, Goal::Browse { .. }) {
                            continue;
                        }
                        let dx = b.pos[0] - a.pos[0];
                        let dy = b.pos[1] - a.pos[1];
                        let along = dx * e[0] + dy * e[1];
                        if along <= 0.0 {
                            continue;
                        }
                        let perp = (dx * e[1] - dy * e[0]).abs();
                        if perp < L {
                            gap = gap.min((dx * dx + dy * dy).sqrt());
                        }
                    }
                }
            }
            let v0 = match a.goal {
                Goal::Queue | Goal::ToTill(_) => a.v0.min(1.0),
                _ => a.v0,
            };
            let mut v = v0.min(((gap - L) / T_GAP).max(0.0));
            if near_goal {
                v = v.min(remaining / dt).max(if remaining > 0.05 { 0.15 } else { 0.0 });
            }
            let mut np = [a.pos[0] + e[0] * v * dt, a.pos[1] + e[1] * v * dt];
            if !self.nav.grid.free_at(mode, np) {
                let tx = [np[0], a.pos[1]];
                let ty = [a.pos[0], np[1]];
                np = if self.nav.grid.free_at(mode, tx) {
                    tx
                } else if self.nav.grid.free_at(mode, ty) {
                    ty
                } else {
                    a.pos
                };
            }
            // wedged against a corner (every slide blocked): try turning away, left or right first
            // by the way the agent was already sidestepping (packed stores only)
            if np == a.pos && v > 0.0 && a.stuck_s > 1.0 && soft_browsers {
                let first = if a.id % 2 == 0 { 1.0 } else { -1.0 };
                'turn: for k in 1..=4 {
                    for side in [first, -first] {
                        let ang = side * 0.5 * k as f64;
                        let (sn, cs) = ang.sin_cos();
                        let t = [e[0] * cs - e[1] * sn, e[0] * sn + e[1] * cs];
                        let cand = [a.pos[0] + t[0] * v * dt, a.pos[1] + t[1] * v * dt];
                        if self.nav.grid.free_at(mode, cand) {
                            np = cand;
                            break 'turn;
                        }
                    }
                }
            }
            let moved = dist(np, a.pos) / dt;
            moves.push((np, moved));
        }
        // apply moves and goal transitions
        let mut joiners = vec![];
        let mut hops = vec![];
        let mut remove = vec![];
        let ax = self.layout.passage_axis;
        let hold = self.group_hold_s;
        for (i, (np, v)) in moves.into_iter().enumerate() {
            let t = self.t;
            let a = &mut self.agents[i];
            a.prev_x = a.pos[ax];
            a.pos = np;
            a.speed = v;
            a.still_s = if v < 0.15 { a.still_s + dt } else { 0.0 };
            let trying = !matches!(a.goal, Goal::Serving(_)) && !a.arrived;
            a.stuck_s = if trying && v < 0.05 {
                a.stuck_s + dt
            } else {
                (a.stuck_s - dt).max(0.0)
            };
            match a.goal {
                Goal::Browse { spot, until, buyer } => {
                    if !a.arrived && dist(a.pos, spot) < 0.35 {
                        a.arrived = true;
                        a.goal = Goal::Browse {
                            spot,
                            until: t + until,
                            buyer,
                        };
                    } else if a.arrived && t >= until {
                        a.arrived = false;
                        if buyer {
                            joiners.push(i);
                        } else {
                            hops.push(i);
                        }
                    }
                }
                Goal::Queue => {
                    // `arrived` = standing in line at (or very near) the slot
                    a.arrived = v < 0.2 && a.stuck_s < 0.5;
                }
                Goal::ToTill(k) => {
                    if dist(a.pos, self.layout.lanes[k]) < 0.35 {
                        a.goal = Goal::Serving(k);
                        a.arrived = true;
                        a.service_end = a.service_end.max(t + 2.0);
                    }
                }
                Goal::Exit(p) => {
                    if dist(a.pos, p) < 0.45 {
                        remove.push(a.id);
                    }
                }
                Goal::Group { spot, until } => {
                    if !a.arrived && dist(a.pos, spot) < 0.35 {
                        a.arrived = true;
                        a.goal = Goal::Group { spot, until: t + hold };
                    } else if a.arrived && t >= until {
                        a.arrived = false;
                        a.goal = Goal::Exit(self.layout.east.0);
                    }
                }
                Goal::Staff(k) => {
                    if dist(a.pos, self.layout.staff_posts[k]) < 0.4 {
                        a.arrived = true;
                    }
                }
                Goal::StaffLeave => {
                    if dist(a.pos, self.layout.staff_home) < 0.5 {
                        remove.push(a.id);
                    }
                }
                Goal::Serving(_) | Goal::Heading(_) => {}
            }
        }
        for i in joiners {
            self.start_queueing(i);
        }
        for (i, l) in heading_done {
            if matches!(self.agents[i].goal, Goal::Heading(_)) {
                self.join_queue(i, Some(l));
            }
        }
        // browsers move on to another spot (busy stores) or head out
        for i in hops {
            let go_on = self.layout.browse_hop_p > 0.0 && self.rng.chance(self.layout.browse_hop_p);
            if go_on {
                let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
                let spot = self.scatter(spot);
                let until = self
                    .rng
                    .range(self.layout.browse_dwell_s.0, self.layout.browse_dwell_s.1);
                self.agents[i].goal = Goal::Browse {
                    spot,
                    until,
                    buyer: false,
                };
            } else {
                self.agents[i].goal = Goal::Exit(self.layout.browse_exit);
            }
        }
        // service times and service completion
        for i in 0..self.agents.len() {
            if let Goal::Serving(k) = self.agents[i].goal
                && self.t >= self.agents[i].service_end
            {
                self.tills[k].busy = None;
                if self.layout.buyers_in_store {
                    self.tills[k].clearing = Some(self.agents[i].id);
                }
                let to = self.exit_choice();
                self.agents[i].goal = Goal::Exit(to);
                self.agents[i].arrived = false;
            }
        }
        if !remove.is_empty() {
            self.agents.retain(|a| !remove.contains(&a.id));
        }
    }

    fn measure(&mut self, dt: f64) {
        let t = self.t;
        let gate = self.layout.gate_x;
        let ax = self.layout.passage_axis;
        for a in &self.agents {
            if (a.prev_x - gate) * (a.pos[ax] - gate) < 0.0 && self.layout.in_passage(a.pos) {
                self.passes.push_back(t);
            }
        }
        for q in [&mut self.joins, &mut self.passes, &mut self.entries] {
            while q.front().is_some_and(|&x| x < t - 180.0) {
                q.pop_front();
            }
        }
        // passage: people per m² in 2 × 2 m windows, smoothed over DENSITY_TAU
        let depth = self.layout.passage_across().max(0.5);
        let alpha = (dt / DENSITY_TAU).min(1.0);
        let in_passage: Vec<f64> = self
            .agents
            .iter()
            .filter(|a| self.layout.in_passage(a.pos))
            .map(|a| a.pos[ax])
            .collect();
        for (k, x0) in self.win_x.iter().enumerate() {
            let n = in_passage.iter().filter(|&&x| x >= *x0 && x < x0 + 2.0).count();
            let inst = n as f64 / (2.0 * depth);
            self.win_ema[k] += alpha * (inst - self.win_ema[k]);
        }
        let entry_area = area(&self.layout.entry).max(0.5);
        let n_entry = self.agents.iter().filter(|a| self.layout.in_entry(a.pos)).count();
        self.entrance_ema += alpha * (n_entry as f64 / entry_area - self.entrance_ema);
        let pg = self.passage_grade();
        if pg.los >= Los::D {
            self.blocked_s += dt;
        }
        self.worst_passage = self.worst_passage.max(pg.los);
        self.worst_entrance = self.worst_entrance.max(self.entrance_grade().los);
        // queue ∩ passage overlap: someone standing in the line inside the passage
        let overlapping = self.waiting_ids().any(|id| {
            self.agents
                .iter()
                .any(|a| a.id == *id && a.arrived && self.layout.in_passage(a.pos))
        });
        match (overlapping, self.overlap_since) {
            (true, None) => self.overlap_since = Some(t),
            (false, Some(_)) => self.overlap_since = None,
            _ => {}
        }
        let minute = ((START_CLOCK_S + t) / 60.0).floor() as i64;
        if self.overlap_window.0 != minute {
            self.overlap_window = (minute, 0.0);
        }
        if overlapping {
            self.overlap_window.1 += dt;
        }
        if let Some((_, until)) = self.camera_down
            && t >= until
        {
            self.camera_down = None;
            self.log("scenario", "Camera cam2 frames restored".into());
        }
    }

    fn camera_age(&self) -> Option<f64> {
        self.camera_down.map(|(since, _)| self.t - since)
    }

    fn update_forecast(&mut self) {
        let lam = count_since(&self.joins, self.t, 120.0).max(0.0) / 2.0;
        let lam = if self.t < 120.0 {
            count_since(&self.joins, self.t, self.t.max(1.0)) / (self.t.max(30.0) / 60.0)
        } else {
            lam
        };
        let mu = self.capacity_per_min();
        let q = self.queue_len() as f64;
        let q3 = (q + (lam - mu) * 3.0).max(0.0);
        let cap = self.line_capacity() as f64;
        let spill_in_s = if self.overlapping() || q >= cap {
            Some(0.0)
        } else if lam > mu + 0.2 {
            Some((cap - q) / (lam - mu) * 60.0)
        } else {
            None
        };
        let spilled = (q3 - cap).max(0.0);
        let base = if self.overlapping() {
            0.12
        } else {
            self.passage_grade().density
        };
        // a person adds less density the wider the walkway (calibrated on the 2 m concourse passage)
        let width_k = 2.0 / self.layout.passage_across().max(0.5);
        let d3 = base + (spilled * width_k).min(3.4) / 4.0 + if spilled > 18.0 { 0.5 } else { 0.0 };
        self.forecast = Forecast {
            arrivals_per_min: (lam * 10.0).round() / 10.0,
            capacity_per_min: (mu * 10.0).round() / 10.0,
            queue_now: q as u32,
            queue_in_3min: (q3 * 10.0).round() / 10.0,
            spill_in_s: spill_in_s.map(|s| s.round()),
            passage_los_in_3min: Los::from_density(d3),
        };
    }

    fn stationary_group_in_passage(&self) -> (usize, f64, f64) {
        let in_line: std::collections::HashSet<u32> = self.waiting_ids().copied().collect();
        let still: Vec<&Agent> = self
            .agents
            .iter()
            .filter(|a| !in_line.contains(&a.id) && a.still_s > 8.0 && self.layout.in_passage(a.pos))
            .collect();
        let dur = still.iter().map(|a| a.still_s).fold(0.0, f64::max);
        let x = if still.is_empty() {
            0.0
        } else {
            still.iter().map(|a| a.pos[self.layout.passage_axis]).sum::<f64>() / still.len() as f64
        };
        (still.len(), dur, x)
    }

    fn update_alert(&mut self) {
        let pg = self.passage_grade();
        let q = self.queue_len();
        let streak = self.overlap_since.map(|s| self.t - s).unwrap_or(0.0);
        let growth = self.forecast.arrivals_per_min - self.forecast.capacity_per_min;
        let (group_n, group_s, group_x) = self.stationary_group_in_passage();
        let cam_age = self.camera_age();
        let los_txt = format!("LOS {} ({:.2} p/m²)", pg.los.letter(), pg.density);
        let trend = if growth > 0.5 {
            format!("growing +{growth:.0}/min")
        } else if growth < -0.5 {
            format!("shrinking {growth:.0}/min")
        } else {
            "steady".into()
        };
        let (level, title, reason, confidence): (AlertLevel, String, String, f64) = if let Some(age) = cam_age {
            let lvl = if pg.los >= Los::D || self.overlapping() {
                AlertLevel::Review
            } else {
                AlertLevel::Watch
            };
            (
                lvl,
                format!("Data uncertain at {}", self.layout.queue_name),
                format!(
                    "Camera cam2 has sent no fresh frames for {age:.0} s. Last count: {} waiting. Ask the floor team to confirm before acting.",
                    self.frozen.waiting.map(|w| w.to_string()).unwrap_or("unknown".into())
                ),
                if age < 15.0 { 0.5 } else { 0.2 },
            )
        } else if self.overlapping() && (pg.los >= Los::D || streak >= 10.0) {
            let lvl = if pg.los >= Los::E {
                AlertLevel::Critical
            } else {
                AlertLevel::Alert
            };
            (
                lvl,
                "Queue is blocking the passage".into(),
                format!(
                    "The {} line crossed into the passage {streak:.0} s ago. Passage {los_txt}; {q} waiting, {trend}.",
                    self.layout.queue_name
                ),
                (0.95 - 0.01 * (q as f64 - 8.0).max(0.0)).max(0.7),
            )
        } else if group_n >= 3 && group_s > 10.0 {
            (
                AlertLevel::Review,
                "Stationary group in the passage".into(),
                format!(
                    "{group_n} people standing still near x = {group_x:.0} m for {group_s:.0} s, not connected to the checkout line. Check on site before acting."
                ),
                0.7,
            )
        } else if self.overlapping() {
            (
                AlertLevel::Watch,
                "Queue reaching the passage".into(),
                format!("The line touched the passage {streak:.0} s ago. Passage {los_txt}; {q} waiting, {trend}."),
                0.85,
            )
        } else if let Some(s) = self.forecast.spill_in_s.filter(|s| *s < 180.0) {
            (
                AlertLevel::Watch,
                if s < 1.0 {
                    "Queue at the edge of the passage".to_string()
                } else {
                    format!("Queue forecast to reach the passage in ~{}", mmss(s))
                },
                format!(
                    "Arrivals {:.0}/min vs capacity {:.0}/min; {q} waiting. Passage forecast LOS {} in 3 min.",
                    self.forecast.arrivals_per_min,
                    self.forecast.capacity_per_min,
                    self.forecast.passage_los_in_3min.letter()
                ),
                0.8,
            )
        } else if pg.los >= Los::C {
            (
                AlertLevel::Watch,
                "Passage busy".into(),
                format!("Passage {los_txt}; the checkout line is inside its zone, so this is through-traffic."),
                0.85,
            )
        } else {
            (
                AlertLevel::Ok,
                "Flow normal".into(),
                format!("Line inside its zone ({q} waiting); passage {los_txt}."),
                0.92,
            )
        };
        // upgrade at once; downgrade only after 10 s at the lower level (no flapping)
        let switch = if level > self.level {
            true
        } else if level < self.level {
            let since = *self.lower_since.get_or_insert(self.t);
            self.t - since >= 10.0
        } else {
            self.lower_since = None;
            false
        };
        if switch {
            let old = self.level;
            self.level = level;
            self.lower_since = None;
            self.level_since = if level == AlertLevel::Ok { None } else { Some(self.t) };
            let kind = match level {
                AlertLevel::Review => "review",
                AlertLevel::Ok => "check",
                _ => "alert",
            };
            // log category changes only (Alert <-> Critical is the same story)
            let cat = |l: AlertLevel| if l >= AlertLevel::Alert { AlertLevel::Alert } else { l };
            if cat(old) != cat(level) {
                let text = if level == AlertLevel::Ok {
                    format!("Cleared: {reason}")
                } else {
                    format!("{title}: {reason}")
                };
                self.log(kind, text);
            }
        }
        if level == self.level || switch {
            self.alert.title = title;
            self.alert.reason = reason;
        }
        self.alert.level = self.level;
        self.alert.since = self.level_since.map(clock_of);
        self.alert.overlap_s = streak.round();
        self.alert.confidence = confidence;
        self.alert.frame_age_s = cam_age.unwrap_or(0.3);
    }

    fn records(&self) -> Vec<ZoneRecord> {
        let t = self.t;
        let m0 = clock_hm(t);
        let m1 = clock_hm(t + 60.0 - (START_CLOCK_S + t) % 60.0);
        let window = format!("{m0}-{m1}");
        let frame_ts = format!("{}.{}", self.clock(), ((t * 10.0) as i64 % 10).abs());
        let joins =
            count_since(&self.joins, t, 60.0_f64.min(t.max(1.0))) * if t < 60.0 { 60.0 / t.max(1.0) } else { 1.0 };
        let passes =
            count_since(&self.passes, t, 60.0_f64.min(t.max(1.0))) * if t < 60.0 { 60.0 / t.max(1.0) } else { 1.0 };
        let entries =
            count_since(&self.entries, t, 60.0_f64.min(t.max(1.0))) * if t < 60.0 { 60.0 / t.max(1.0) } else { 1.0 };
        let (group_n, _, _) = self.stationary_group_in_passage();
        let in_entry_still = self
            .agents
            .iter()
            .filter(|a| self.layout.in_entry(a.pos) && a.still_s > 3.0)
            .count();
        let overlap_win = self.overlap_window.1.round();
        let q = self.queue_len();
        let base_conf = (0.95 - 0.01 * (q as f64 - 8.0).max(0.0)).max(0.7);
        let round1 = |v: f64| (v * 10.0).round() / 10.0;
        let (status, age, conf, waiting, arrivals, passing) = match self.camera_age() {
            Some(age) if age < 15.0 => (
                RecordStatus::Uncertain,
                age,
                0.5,
                self.frozen.waiting,
                self.frozen.arrivals,
                self.frozen.passing,
            ),
            Some(age) => (RecordStatus::Unknown, age, 0.2, None, None, None),
            None => (
                RecordStatus::Ok,
                0.3,
                base_conf,
                Some(q as u32),
                Some(round1(joins)),
                Some(round1(passes)),
            ),
        };
        let spilled = self
            .waiting_ids()
            .filter(|id| {
                self.agents
                    .iter()
                    .any(|a| a.id == **id && self.layout.in_passage(a.pos))
            })
            .count();
        vec![
            ZoneRecord {
                window: window.clone(),
                zone: self.layout.queue_zone_id.clone(),
                waiting_est: waiting,
                arrivals_per_min: arrivals,
                passing_per_min: passing,
                passage_overlap_s: overlap_win,
                frame_ts: frame_ts.clone(),
                confidence: (conf * 100.0_f64).round() / 100.0,
                status,
                last_obs_age_s: (age * 10.0).round() / 10.0,
            },
            ZoneRecord {
                window: window.clone(),
                zone: self.layout.passage_zone_id.clone(),
                waiting_est: if status == RecordStatus::Unknown {
                    None
                } else {
                    Some((group_n + spilled) as u32)
                },
                arrivals_per_min: if status == RecordStatus::Unknown {
                    None
                } else {
                    Some(round1(passes))
                },
                passing_per_min: if status == RecordStatus::Unknown {
                    None
                } else {
                    Some(round1(passes))
                },
                passage_overlap_s: overlap_win,
                frame_ts: frame_ts.clone(),
                confidence: (conf * 100.0_f64).round() / 100.0,
                status,
                last_obs_age_s: (age * 10.0).round() / 10.0,
            },
            ZoneRecord {
                window,
                zone: self.layout.entry_zone_id.clone(),
                waiting_est: Some(in_entry_still as u32),
                arrivals_per_min: Some(round1(entries)),
                passing_per_min: Some(round1(entries)),
                passage_overlap_s: 0.0,
                frame_ts,
                confidence: 0.93,
                status: RecordStatus::Ok,
                last_obs_age_s: 0.3,
            },
        ]
    }

    fn update_heat(&mut self, dt: f64) {
        let sigma = 0.5;
        let norm = 1.0 / (std::f64::consts::TAU * sigma * sigma);
        let mut inst = vec![0.0; self.heat.len()];
        let (cols, rows) = (self.heat_cols, self.heat_rows);
        for a in &self.agents {
            if a.kind == PersonKind::Staff {
                continue;
            }
            let (cx, cy) = ((a.pos[0] / 0.5) as i64, (a.pos[1] / 0.5) as i64);
            for r in (cy - 3).max(0)..=(cy + 3).min(rows as i64 - 1) {
                for c in (cx - 3).max(0)..=(cx + 3).min(cols as i64 - 1) {
                    let px = (c as f64 + 0.5) * 0.5;
                    let py = (r as f64 + 0.5) * 0.5;
                    let d2 = (px - a.pos[0]).powi(2) + (py - a.pos[1]).powi(2);
                    inst[r as usize * cols + c as usize] += norm * (-d2 / (2.0 * sigma * sigma)).exp();
                }
            }
        }
        let alpha = (dt / 6.0).min(1.0);
        for (h, v) in self.heat.iter_mut().zip(inst) {
            *h += alpha * (v - *h);
        }
    }

    /// Are the slots and the space consistent (used by tests)?
    pub fn slot_count_before_passage(&self) -> usize {
        self.line_capacity()
    }

    /// How many can wait before a line reaches the passage: the lanes of the open staffed tills
    /// (one line each, or the shared line) plus the overflow route they share.
    fn line_capacity(&self) -> usize {
        let mut seen: Vec<usize> = vec![];
        let mut cap = 0;
        let anchor = self.anchor();
        for i in 0..self.layout.n_staffed {
            if i == anchor || self.tills[i].open {
                let line = self.tills[i].line;
                if !seen.contains(&line) {
                    seen.push(line);
                    cap += self.layout.slots_before_passage(&self.slots[line]);
                }
            }
        }
        if !seen.is_empty() && self.layout.shares_spill(seen[0]) {
            cap += self.layout.slots_before_passage(&self.spill);
        }
        cap
    }

    /// One line per till: state, who it is serving and how far they are from the till (debugging aid).
    pub fn debug_tills(&self) -> String {
        let mut out = String::new();
        for (i, t) in self.tills.iter().enumerate() {
            let who = t.busy.and_then(|id| self.agents.iter().find(|a| a.id == id));
            out += &format!(
                "checkout {} open={} serving={} line={} busy={}\n",
                i + 1,
                t.open,
                self.till_serving(t),
                self.lines[t.line].len(),
                who.map(|a| format!(
                    "{:?} d={:.2} stuck={:.1} end_in={:.1}",
                    a.goal,
                    dist(a.pos, self.layout.lanes[i]),
                    a.stuck_s,
                    a.service_end - self.t
                ))
                .unwrap_or("-".into())
            );
        }
        out
    }

    /// One agent's goal and motion state (debugging aid).
    pub fn debug_agent(&self, id: u32) -> String {
        self.agents
            .iter()
            .find(|a| a.id == id)
            .map(|a| {
                format!(
                    "{:?} {:?} pos {:.4},{:.4} v {:.2} stuck {:.1} still {:.1} arrived {}",
                    a.kind, a.goal, a.pos[0], a.pos[1], a.speed, a.stuck_s, a.still_s, a.arrived
                )
            })
            .unwrap_or_default()
    }

    pub fn is_in_queue_zone(&self, p: Pt) -> bool {
        contains(&self.layout.queue_zone, p)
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
