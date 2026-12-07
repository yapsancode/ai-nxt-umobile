//! Evaluation: the same seeded lunch-rush scenario under three policies, measured the way the
//! brief asks (blocked time, missed/false alerts, obstruction→alert time, wait, abandonment, staff).
//!
//! - `none`: no system. Nobody is alerted; lane 2 never opens.
//! - `rule`: typical counting product. Alert when more than 8 are waiting; open lane 2 at that point.
//! - `flowline`: alerts on passage LOS + overlap; opens lane 2 when the forecast says the line will
//!   reach the passage within 2 min.
//!
//! Both active policies pay the same 90 s staff response delay and keep an opened lane at least 5 min.

use crate::engine::{Controls, DT, Sim};
use proto::AlertLevel;
use serde::{Deserialize, Serialize};
use space::Space;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    None,
    Rule,
    Flowline,
}

impl Policy {
    pub const ALL: [Policy; 3] = [Policy::None, Policy::Rule, Policy::Flowline];
    pub fn label(self) -> &'static str {
        match self {
            Policy::None => "No system",
            Policy::Rule => "Simple rule (alert and open at queue > 8)",
            Policy::Flowline => "Flowline (passage LOS + forecast)",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvalPolicy {
    pub policy: Policy,
    pub label: String,
    pub blocked_s: f64,
    pub obstruction_to_alert_s: Option<f64>,
    pub missed_alerts: f64,
    pub false_alerts: f64,
    pub avg_wait_s: f64,
    pub abandoned: f64,
    pub staff_min: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Evaluation {
    pub runs: usize,
    pub scenario: String,
    pub policies: Vec<EvalPolicy>,
    pub operator_decision_s: Option<f64>,
    pub notes: Vec<String>,
}

pub const SCENARIO: &str =
    "Lunch rush, 20 min: 6/min, rush 12/min (3-9 min), 9/min, bus group 14/min (14-16 min), 6/min; 18 passers/min";
const RESPONSE_S: f64 = 90.0;
const HOLD_S: f64 = 300.0;
const DURATION_S: f64 = 1200.0;

fn arrivals_at(t: f64) -> f64 {
    match t {
        t if t < 180.0 => 6.0,
        t if t < 540.0 => 12.0,
        t if t < 840.0 => 9.0,
        t if t < 960.0 => 14.0,
        _ => 6.0,
    }
}

#[derive(Default)]
struct Episodes {
    list: Vec<(f64, f64)>,
    open: Option<f64>,
}

impl Episodes {
    fn update(&mut self, on: bool, t: f64) {
        match (on, self.open) {
            (true, None) => self.open = Some(t),
            (false, Some(s)) => {
                self.list.push((s, t));
                self.open = None;
            }
            _ => {}
        }
    }
    fn finish(mut self, t: f64, min_len: f64, merge_gap: f64) -> Vec<(f64, f64)> {
        if let Some(s) = self.open {
            self.list.push((s, t));
        }
        let mut merged: Vec<(f64, f64)> = vec![];
        for (s, e) in self.list {
            if let Some(last) = merged.last_mut()
                && s - last.1 < merge_gap
            {
                last.1 = e;
                continue;
            }
            merged.push((s, e));
        }
        merged.into_iter().filter(|(s, e)| e - s >= min_len).collect()
    }
}

struct RunResult {
    blocked_s: f64,
    latencies: Vec<f64>,
    missed: usize,
    false_alerts: usize,
    avg_wait: f64,
    abandoned: u32,
    staff_min: f64,
}

fn run(space: &Space, policy: Policy, seed: u64) -> RunResult {
    let controls = Controls {
        seed,
        checkout_per_min: arrivals_at(0.0),
        ..Controls::default()
    };
    let mut s = Sim::new(space.clone(), controls);
    s.heat_enabled = false;
    let step = DT * 2.0;
    let mut t = 0.0;
    let mut pending_open: Option<f64> = None;
    let mut opened_at: Option<f64> = None;
    let mut obstruction = Episodes::default();
    let mut alerts = Episodes::default();
    let mut staff_s = 0.0;
    while t < DURATION_S {
        let rate = arrivals_at(t);
        if (s.controls().checkout_per_min - rate).abs() > 1e-9 {
            let mut c = s.controls().clone();
            c.checkout_per_min = rate;
            s.set_controls(c);
        }
        s.step(step);
        t += step;
        let q = s.queue_len();
        let alert_on = match policy {
            Policy::None => false,
            Policy::Rule => q > 8,
            Policy::Flowline => s.alert_level() >= AlertLevel::Alert,
        };
        let want_open = match policy {
            Policy::None => false,
            Policy::Rule => q > 8,
            Policy::Flowline => {
                alert_on || s.forecast().spill_in_s.is_some_and(|x| x < 120.0) || s.forecast().queue_in_3min > 9.0
            }
        };
        let want_close = match policy {
            Policy::None => false,
            Policy::Rule => q < 2,
            Policy::Flowline => s.forecast().queue_in_3min < 3.0 && s.forecast().arrivals_per_min < 6.0,
        };
        let lane2 = s.controls().lane2;
        if !lane2 && pending_open.is_none() && want_open {
            pending_open = Some(t + RESPONSE_S);
        }
        if let Some(at) = pending_open
            && t >= at
        {
            let mut c = s.controls().clone();
            c.lane2 = true;
            s.set_controls(c);
            pending_open = None;
            opened_at = Some(t);
        }
        if lane2 && want_close && opened_at.is_some_and(|o| t - o >= HOLD_S) {
            let mut c = s.controls().clone();
            c.lane2 = false;
            s.set_controls(c);
            opened_at = None;
        }
        staff_s += step * s.lanes_open() as f64;
        obstruction.update(s.overlapping(), t);
        alerts.update(alert_on, t);
        let _ = s.take_history();
    }
    let obs = obstruction.finish(t, 5.0, 10.0);
    let als = alerts.finish(t, 1.0, 10.0);
    let mut latencies = vec![];
    let mut missed = 0;
    for &(os, oe) in &obs {
        match als.iter().find(|&&(a_s, a_e)| a_e >= os - 60.0 && a_s <= oe) {
            Some(&(a_s, _)) => latencies.push((a_s - os).max(0.0)),
            None => missed += 1,
        }
    }
    let false_alerts = als
        .iter()
        .filter(|&&(a_s, a_e)| !obs.iter().any(|&(os, oe)| a_e >= os - 60.0 && a_s <= oe + 30.0))
        .count();
    let mut waits = s.waits().to_vec();
    waits.extend(s.current_waits());
    RunResult {
        blocked_s: s.blocked_s,
        latencies,
        missed,
        false_alerts,
        avg_wait: if waits.is_empty() {
            0.0
        } else {
            waits.iter().sum::<f64>() / waits.len() as f64
        },
        abandoned: s.abandoned(),
        staff_min: staff_s / 60.0,
    }
}

pub fn evaluate(space: &Space, seeds: &[u64]) -> Evaluation {
    let results: Vec<(Policy, Vec<RunResult>)> = std::thread::scope(|scope| {
        let hs: Vec<_> = Policy::ALL
            .iter()
            .map(|&p| scope.spawn(move || (p, seeds.iter().map(|&sd| run(space, p, sd)).collect::<Vec<_>>())))
            .collect();
        hs.into_iter().map(|h| h.join().expect("eval thread")).collect()
    });
    let n = seeds.len().max(1) as f64;
    let r1 = |v: f64| (v * 10.0).round() / 10.0;
    let policies = results
        .iter()
        .map(|(p, rs)| {
            let lats: Vec<f64> = rs.iter().flat_map(|r| r.latencies.iter().copied()).collect();
            EvalPolicy {
                policy: *p,
                label: p.label().to_string(),
                blocked_s: r1(rs.iter().map(|r| r.blocked_s).sum::<f64>() / n),
                obstruction_to_alert_s: if lats.is_empty() {
                    None
                } else {
                    Some(r1(lats.iter().sum::<f64>() / lats.len() as f64))
                },
                missed_alerts: r1(rs.iter().map(|r| r.missed as f64).sum::<f64>() / n),
                false_alerts: r1(rs.iter().map(|r| r.false_alerts as f64).sum::<f64>() / n),
                avg_wait_s: r1(rs.iter().map(|r| r.avg_wait).sum::<f64>() / n),
                abandoned: r1(rs.iter().map(|r| r.abandoned as f64).sum::<f64>() / n),
                staff_min: r1(rs.iter().map(|r| r.staff_min).sum::<f64>() / n),
            }
        })
        .collect();
    Evaluation {
        runs: seeds.len(),
        scenario: SCENARIO.to_string(),
        policies,
        operator_decision_s: None,
        notes: vec![
            "Seeded simulated runs on the demo floor, not field data.".into(),
            "Blocked = passage at LOS D or worse (2 x 2 m window, 15 s smoothing).".into(),
            "An obstruction is the line standing in the passage for at least 5 s. An alert counts if it is raised from 60 s before to the end of the obstruction; earlier warnings count as 0 s.".into(),
            "Both active policies wait 90 s for staff and keep lane 2 open at least 5 min.".into(),
        ],
    }
}
