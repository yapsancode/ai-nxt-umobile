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
use space::{Space, area, bbox, contains};
use std::collections::{HashMap, VecDeque};

pub const DT: f64 = 0.1;
const RADIUS: f64 = 0.22;
const L: f64 = 2.0 * RADIUS; // body length used by the speed model
const T_GAP: f64 = 0.8; // time gap (s)
const REP_A: f64 = 1.4;
const REP_D: f64 = 0.12;
const DENSITY_TAU: f64 = 15.0; // smoothing for LOS (s), within the 15-30 s rule
const ABANDON_QUEUE: usize = 14;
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
    pub barrier: Barrier,
    pub reroute: bool,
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
            barrier: Barrier::Straight,
            reroute: false,
            link: Link::FiveG,
            speed: 1.0,
            paused: false,
            seed: 42,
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

/// Everything in the dashboard `Frame` that comes from the floor itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub t: f64,
    pub clock: String,
    pub people: Vec<Person>,
    pub lanes_open: u32,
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
    Browse { spot: Pt, until: f64, buyer: bool },
    Queue,
    ToTill(usize),
    Serving(usize),
    Exit(Pt),
    Group { spot: Pt, until: f64 },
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
    /// Supervisor wants it open.
    wanted: bool,
    /// Staffed and serving.
    open: bool,
    opens_at: Option<f64>,
    staff: Option<u32>,
    busy: Option<u32>,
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
    lines: [VecDeque<u32>; 2],
    slots: [Vec<Pt>; 2],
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
        let nav = Nav::new(&space);
        let (px0, _, px1, _) = bbox(&layout.passage);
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
        let tills = layout
            .lanes
            .iter()
            .enumerate()
            .map(|(i, _)| Till {
                wanted: i == 0,
                open: i == 0,
                opens_at: None,
                staff: None,
                busy: None,
                break_until: 0.0,
            })
            .collect();
        let slots = [
            layout.slots(0, controls.barrier, controls.reroute),
            layout.slots(1, controls.barrier, controls.reroute),
        ];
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
            lines: [VecDeque::new(), VecDeque::new()],
            slots,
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
                zone: "checkout_a".into(),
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
        // cashier for lane 1 starts at the till
        let post = sim.layout.staff_posts[0];
        let id = sim.spawn(post, PersonKind::Staff, Goal::Staff(0), 1.0);
        sim.tills[0].staff = Some(id);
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

    pub fn set_controls(&mut self, c: Controls) {
        let old = self.controls.clone();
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
        if c.link != old.link {
            let text = match c.link {
                Link::FiveG => "Link: 5G slice (simulated), ~20 ms",
                Link::Wifi => "Link: crowded Wi-Fi (simulated), 2-3 s delay",
            };
            self.log("link", text.to_string());
        }
        let lane2_changed = c.lane2 != old.lane2;
        let layout_changed = c.barrier != old.barrier || c.reroute != old.reroute;
        let reseed = c.seed != old.seed;
        self.controls = c;
        if reseed {
            self.rng = Rng::new(self.controls.seed);
        }
        if lane2_changed {
            self.want_lane(1, self.controls.lane2);
        }
        if layout_changed {
            self.slots[0] = self.layout.slots(0, self.controls.barrier, self.controls.reroute);
            let what = match (self.controls.barrier, self.controls.reroute) {
                (Barrier::Folded, true) => "Line folded into the barriers and redirected into the store",
                (Barrier::Folded, false) => "Line folded into the barriers",
                (Barrier::Straight, true) => "Line redirected into the store aisle",
                (Barrier::Straight, false) => "Line back to a straight barrier",
            };
            self.log("dispatch", what.to_string());
            if self.controls.barrier == Barrier::Folded || self.controls.reroute {
                self.schedule_checks(what);
            }
        }
        self.schedule_arrivals();
    }

    pub fn apply_preset(&mut self, p: Preset) {
        let mut c = self.controls.clone();
        let name = match p {
            Preset::Observe => {
                c.checkout_per_min = 6.0;
                c.passers_per_min = 18.0;
                c.lane2 = false;
                c.barrier = Barrier::Straight;
                c.reroute = false;
                "1 Observe flow: 6/min to checkout, one lane"
            }
            Preset::Spot => {
                c.checkout_per_min = 12.0;
                c.passers_per_min = 18.0;
                c.lane2 = false;
                c.barrier = Barrier::Straight;
                c.reroute = false;
                "2 Spot a queue: 12/min to checkout, one lane serving 6/min"
            }
            Preset::Respond => {
                c.checkout_per_min = 8.0;
                c.lane2 = true;
                "3 Respond: lane 2 opens; rush easing to 8/min"
            }
        };
        self.log("scenario", format!("Preset {name}"));
        self.set_controls(c);
    }

    pub fn trigger(&mut self, e: ScenarioEvent) {
        match e {
            ScenarioEvent::Rush => {
                self.rush_until = self.t + 90.0;
                self.log("scenario", "Event: rush, +8/min to checkout for 90 s".into());
                self.schedule_arrivals();
            }
            ScenarioEvent::StationaryGroup => {
                let spot = self.layout.group_spot;
                let (a, b) = self.layout.west;
                for k in 0..4 {
                    let start = [a[0] + 0.3 * k as f64, a[1] + (b[1] - a[1]) * self.rng.f64()];
                    let off = [
                        spot[0] + [0.0, 0.55, 0.1, 0.6][k],
                        spot[1] + [0.0, 0.1, 0.55, 0.6][k] - 0.3,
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
                if let Some(i) = (0..self.tills.len()).rev().find(|&i| self.tills[i].open) {
                    self.tills[i].break_until = self.t + 120.0;
                    self.log(
                        "scenario",
                        format!("Event: cashier on lane {} takes a 2 min break", i + 1),
                    );
                }
            }
        }
    }

    /// Start again from an empty floor with the current controls.
    pub fn reset(&mut self) {
        let c = self.controls.clone();
        *self = Sim::new(self.space.clone(), c);
    }

    /// Apply an intervention as the floor team would (used by dispatch and the what-if engine).
    pub fn apply_action(&mut self, a: WhatIfId) {
        let mut c = self.controls.clone();
        match a {
            WhatIfId::DoNothing => return,
            WhatIfId::OpenLane2 => c.lane2 = true,
            WhatIfId::FoldLine => c.barrier = Barrier::Folded,
            WhatIfId::Reroute => c.reroute = true,
        }
        self.set_controls(c);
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
        self.lines[0].len() + self.lines[1].len()
    }

    /// Everyone waiting, in both lines.
    fn waiting_ids(&self) -> impl Iterator<Item = &u32> {
        self.lines[0].iter().chain(self.lines[1].iter())
    }

    pub fn lanes_open(&self) -> u32 {
        self.tills.iter().filter(|t| self.till_serving(t)).count() as u32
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

    /// Staff a till immediately (a plan that starts with two tills open).
    pub fn open_lane_now(&mut self, i: usize) {
        if i >= self.tills.len() || self.tills[i].open {
            return;
        }
        let mut c = self.controls.clone();
        if i == 1 {
            c.lane2 = true;
            self.controls = c;
        }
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
        self.controls.checkout_per_min + if self.t < self.rush_until { 8.0 } else { 0.0 }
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
        Snapshot {
            t: self.t,
            clock: self.clock(),
            people,
            lanes_open: self.lanes_open(),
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

    fn spawn(&mut self, pos: Pt, kind: PersonKind, goal: Goal, speed_factor: f64) -> u32 {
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
            prev_x: pos[0],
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
        self.next_browser = t + self.rng.exp(60.0 / 3.0);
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
        [e[0] + self.rng.range(-1.0, 1.0), e[1]]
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
            let spot = [spot[0] + self.rng.range(-0.4, 0.4), spot[1] + self.rng.range(-0.2, 0.2)];
            let until = self.rng.range(4.0, 12.0);
            let p = self.entrance_spawn();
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
            self.entries.push_back(self.t);
        }
        // shoppers who only browse
        while self.t >= self.next_browser {
            self.next_browser += self.rng.exp(20.0);
            let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
            let until = self.rng.range(20.0, 60.0);
            let p = self.entrance_spawn();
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
                self.entries.push_back(self.t);
                let side = if self.rng.chance(0.5) {
                    self.layout.west
                } else {
                    self.layout.east
                };
                let to = self.random_on(side);
                (self.entrance_spawn(), to)
            };
            self.spawn(from, PersonKind::Passer, Goal::Exit(to), 1.0);
        }
    }

    fn till_serving(&self, t: &Till) -> bool {
        t.open && self.t >= t.break_until
    }

    fn capacity_per_min(&self) -> f64 {
        self.lanes_open() as f64 * 60.0 / self.controls.service_s.max(1.0)
    }

    fn want_lane(&mut self, i: usize, on: bool) {
        if i >= self.tills.len() {
            return;
        }
        self.tills[i].wanted = on;
        if on && !self.tills[i].open && self.tills[i].staff.is_none() {
            let home = self.layout.staff_home;
            let id = self.spawn(home, PersonKind::Staff, Goal::Staff(i), 1.0);
            self.tills[i].staff = Some(id);
            self.log("dispatch", format!("Lane {} requested: staff on the way", i + 1));
        } else if !on && (self.tills[i].open || self.tills[i].opens_at.is_some() || self.tills[i].staff.is_some()) {
            self.tills[i].open = false;
            self.tills[i].opens_at = None;
            if i > 0 {
                let back: Vec<u32> = self.lines[i].drain(..).collect();
                self.lines[0].extend(back);
            }
            self.log("dispatch", format!("Lane {} closing after the current customer", i + 1));
        }
    }

    fn update_tills(&mut self) {
        for i in 0..self.tills.len() {
            // staff arrived → 10 s to log in and open
            if self.tills[i].wanted && !self.tills[i].open {
                if let Some(at) = self.tills[i].opens_at {
                    if self.t >= at {
                        self.tills[i].open = true;
                        self.tills[i].opens_at = None;
                        let moved = self.balance_lines();
                        self.log(
                            "dispatch",
                            format!("Lane {} open; {moved} people moved from the back of the line", i + 1),
                        );
                        self.schedule_checks(&format!("Open lane {}", i + 1));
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
                && i > 0
                && let Some(sid) = self.tills[i].staff.take()
                && let Some(a) = self.agents.iter_mut().find(|a| a.id == sid)
            {
                a.goal = Goal::StaffLeave;
            }
        }
    }

    fn assign_tills(&mut self) {
        for i in 0..self.tills.len() {
            if !self.till_serving(&self.tills[i]) || self.tills[i].busy.is_some() {
                continue;
            }
            // a till serves its own line; if that is empty it calls the head of the other line
            let other = 1 - i.min(1);
            let other_busy = self.tills.get(other).is_some_and(|t| self.till_serving(t));
            let id = match self.lines[i.min(1)].pop_front() {
                Some(id) => id,
                None if !other_busy || self.lines[other].len() > 1 => match self.lines[other].pop_front() {
                    Some(id) => id,
                    None => continue,
                },
                None => continue,
            };
            self.tills[i].busy = Some(id);
            let t = self.t;
            // the service clock starts when the till calls the customer (walking up is part of it)
            let service = self.rng.gamma_int(4, self.controls.service_s).max(2.0);
            if let Some(a) = self.agents.iter_mut().find(|a| a.id == id) {
                self.waits.push(t - a.join_t);
                self.wait_log.push((a.join_t, t - a.join_t));
                a.goal = Goal::ToTill(i);
                a.arrived = false;
                a.service_end = t + service;
            }
        }
    }

    fn join_queue(&mut self, idx: usize) {
        if self.queue_len() > ABANDON_QUEUE && self.rng.chance(ABANDON_P) {
            self.abandoned += 1;
            let to = self.layout.entrance_out;
            self.agents[idx].goal = Goal::Exit(to);
            return;
        }
        self.agents[idx].goal = Goal::Queue;
        self.agents[idx].join_t = self.t;
        self.agents[idx].arrived = false;
        // join the shorter open line
        let line = if self.line_open(1) && self.lines[1].len() < self.lines[0].len() {
            1
        } else {
            0
        };
        self.lines[line].push_back(self.agents[idx].id);
        self.joins.push_back(self.t);
        self.peak_queue = self.peak_queue.max(self.queue_len() as u32);
    }

    fn line_open(&self, i: usize) -> bool {
        self.tills.get(i).is_some_and(|t| t.open)
    }

    /// When a second lane opens, people at the back of the long line move to the new one.
    fn balance_lines(&mut self) -> usize {
        let mut moved = 0;
        while self.lines[0].len() > self.lines[1].len() + 1 {
            let Some(id) = self.lines[0].pop_back() else { break };
            self.lines[1].push_back(id);
            moved += 1;
        }
        moved
    }

    fn slot_for(&self, line: usize, rank: usize) -> Pt {
        let slots = &self.slots[line];
        if rank < slots.len() {
            slots[rank]
        } else {
            // beyond the drawn line: bunch up at the end of the overflow
            let last = *slots.last().unwrap_or(&[10.0, 11.5]);
            let k = (rank - slots.len()) as f64;
            [last[0] - 0.5 * (k % 6.0), last[1] - 0.5 * (k / 6.0).floor()]
        }
    }

    fn exit_choice(&mut self) -> Pt {
        let r = self.rng.f64();
        if r < 0.7 {
            self.layout.entrance_out
        } else if r < 0.85 {
            self.random_on(self.layout.west)
        } else {
            self.random_on(self.layout.east)
        }
    }

    fn move_agents(&mut self, dt: f64) {
        let ranks: HashMap<u32, (usize, usize)> = (0..2)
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
        for (i, a) in self.agents.iter().enumerate() {
            let (target, mode, standing) = match a.goal {
                Goal::Browse { spot, .. } => (spot, Mode::Walk, a.arrived),
                Goal::Queue => {
                    let (l, r) = *ranks.get(&a.id).unwrap_or(&(0, 0));
                    (self.slot_for(l, r), Mode::Queue, false)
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
                        let k = ghost_k * if near_goal { 0.25 } else { 1.0 } * REP_A * ((L - d) / REP_D).exp();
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
            let moved = dist(np, a.pos) / dt;
            moves.push((np, moved));
        }
        // apply moves and goal transitions
        let mut joiners = vec![];
        let mut remove = vec![];
        for (i, (np, v)) in moves.into_iter().enumerate() {
            let t = self.t;
            let a = &mut self.agents[i];
            a.prev_x = a.pos[0];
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
                            a.goal = Goal::Exit(self.layout.entrance_out);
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
                        a.goal = Goal::Group { spot, until: t + 75.0 };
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
                Goal::Serving(_) => {}
            }
        }
        for i in joiners {
            self.join_queue(i);
        }
        // service times and service completion
        for i in 0..self.agents.len() {
            if let Goal::Serving(k) = self.agents[i].goal
                && self.t >= self.agents[i].service_end
            {
                self.tills[k].busy = None;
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
        for a in &self.agents {
            if (a.prev_x - gate) * (a.pos[0] - gate) < 0.0 && self.layout.in_passage(a.pos) {
                self.passes.push_back(t);
            }
        }
        for q in [&mut self.joins, &mut self.passes, &mut self.entries] {
            while q.front().is_some_and(|&x| x < t - 180.0) {
                q.pop_front();
            }
        }
        // passage: people per m² in 2 × 2 m windows, smoothed over DENSITY_TAU
        let (_, py0, _, py1) = self.layout.passage_bbox();
        let depth = (py1 - py0).max(0.5);
        let alpha = (dt / DENSITY_TAU).min(1.0);
        for (k, x0) in self.win_x.iter().enumerate() {
            let n = self
                .agents
                .iter()
                .filter(|a| a.pos[0] >= *x0 && a.pos[0] < x0 + 2.0 && self.layout.in_passage(a.pos))
                .count();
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
        let d3 = base + spilled.min(3.4) / 4.0 + if spilled > 18.0 { 0.5 } else { 0.0 };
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
            still.iter().map(|a| a.pos[0]).sum::<f64>() / still.len() as f64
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
                "Data uncertain at Checkout A".into(),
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
                    "The Checkout A line crossed into the passage {streak:.0} s ago. Passage {los_txt}; {q} waiting, {trend}."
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
                zone: "checkout_a".into(),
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
                zone: "passage".into(),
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
                zone: "entry".into(),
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

    /// How many can wait before a line reaches the passage (both lines when lane 2 is open).
    fn line_capacity(&self) -> usize {
        let mut cap = self.layout.slots_before_passage(&self.slots[0]);
        if self.line_open(1) {
            cap += self.layout.slots_before_passage(&self.slots[1]);
        }
        cap
    }

    /// One line per till: state, who it is serving and how far they are from the till (debugging aid).
    pub fn debug_tills(&self) -> String {
        let mut out = String::new();
        for (i, t) in self.tills.iter().enumerate() {
            let who = t.busy.and_then(|id| self.agents.iter().find(|a| a.id == id));
            out += &format!(
                "till {} open={} serving={} line={} busy={}\n",
                i + 1,
                t.open,
                self.till_serving(t),
                self.lines[i.min(1)].len(),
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

    pub fn is_in_queue_zone(&self, p: Pt) -> bool {
        contains(&self.layout.queue_zone, p)
    }
}
