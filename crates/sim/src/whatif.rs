//! What-if: fork the live floor, apply each response after a staff response delay, run ahead,
//! and compare. Every option uses the same random seeds (common random numbers) so the
//! difference between options is the response, not luck.

use crate::engine::{DT, Sim};
use proto::{Los, WhatIf, WhatIfId, WhatIfOption};
use std::time::Instant;

pub const RESPONSE_DELAY_S: f64 = 60.0;

#[derive(Clone, Debug)]
pub struct Outcome {
    pub blocked_s: f64,
    pub avg_wait_s: f64,
    pub peak_queue: u32,
    pub passage_los: Los,
    pub entrance_los: Los,
    pub clears_after_s: Option<f64>,
    pub abandoned: u32,
}

/// Run one fork: apply `action` after `delay` seconds, simulate `horizon` seconds.
pub fn run_fork(base: &Sim, action: WhatIfId, horizon: f64, delay: f64, seed: u64) -> Outcome {
    let mut s = base.clone();
    s.heat_enabled = false;
    let mut c = s.controls().clone();
    c.seed = seed;
    s.set_controls(c);
    s.blocked_s = 0.0;
    s.peak_queue = s.queue_len() as u32;
    let t0 = s.t();
    let ab0 = s.abandoned();
    let step = DT * 2.0;
    let mut t = 0.0;
    let mut applied = action == WhatIfId::DoNothing;
    let mut worst_p = Los::A;
    let mut worst_e = Los::A;
    let mut clear_run = 0.0;
    let mut clears_after = None;
    while t < horizon {
        if !applied && t >= delay {
            s.apply_action(action);
            applied = true;
        }
        s.step(step);
        t += step;
        let p = s.passage_grade().los;
        worst_p = worst_p.max(p);
        worst_e = worst_e.max(s.entrance_grade().los);
        if p < Los::D && !s.overlapping() {
            clear_run += step;
            if clear_run >= 30.0 && clears_after.is_none() && t > delay {
                clears_after = Some(t - 30.0);
            }
        } else {
            clear_run = 0.0;
            clears_after = None;
        }
    }
    let waits = s.waits_of_joiners_since(t0);
    let avg = if waits.is_empty() {
        0.0
    } else {
        waits.iter().sum::<f64>() / waits.len() as f64
    };
    let _ = s.take_history();
    Outcome {
        blocked_s: s.blocked_s,
        avg_wait_s: avg,
        peak_queue: s.peak_queue,
        passage_los: worst_p,
        entrance_los: worst_e,
        clears_after_s: clears_after,
        abandoned: s.abandoned() - ab0,
    }
}

fn mean(xs: impl Iterator<Item = f64>) -> f64 {
    let v: Vec<f64> = xs.collect();
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

/// Lower is better, in seconds of walkway blocking. Same weights as the owner planner
/// (`plan::score`): walkway, wait and above all customers who walk out; an extra cashier for the
/// horizon costs ~2 per staff-minute; a crowded entrance is the brief's trap.
fn score(o: &WhatIfOption, gave_up: f64, horizon: f64) -> f64 {
    o.blocked_s
        + 0.5 * o.avg_wait_s
        + 25.0 * gave_up
        + 2.0 * o.staff_delta as f64 * (horizon - RESPONSE_DELAY_S).max(0.0) / 60.0
        + if o.entrance_los >= Los::D { 120.0 } else { 0.0 }
}

pub fn whatif(base: &Sim, horizon: f64, seeds: &[u64]) -> WhatIf {
    let started = Instant::now();
    let results: Vec<(WhatIfOption, f64)> = std::thread::scope(|scope| {
        let handles: Vec<_> = WhatIfId::ALL
            .iter()
            .map(|&id| {
                scope.spawn(move || {
                    let outs: Vec<Outcome> = seeds
                        .iter()
                        .map(|&sd| run_fork(base, id, horizon, RESPONSE_DELAY_S, sd))
                        .collect();
                    (id, outs)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                let (id, outs) = h.join().expect("what-if thread");
                let blocked = mean(outs.iter().map(|o| o.blocked_s));
                let wait = mean(outs.iter().map(|o| o.avg_wait_s));
                let peak = outs.iter().map(|o| o.peak_queue).max().unwrap_or(0);
                let p = outs.iter().map(|o| o.passage_los).max().unwrap_or(Los::A);
                let e = outs.iter().map(|o| o.entrance_los).max().unwrap_or(Los::A);
                let clears: Vec<f64> = outs.iter().filter_map(|o| o.clears_after_s).collect();
                let clear_txt = if clears.len() == outs.len() && blocked > 0.5 {
                    let c = mean(clears.iter().copied());
                    format!(
                        "Passage clears ~{}:{:02} after the call",
                        (c as u32) / 60,
                        (c as u32) % 60
                    )
                } else if blocked < 0.5 {
                    "Passage stays below LOS D".to_string()
                } else {
                    "Passage does not clear within 10 min".to_string()
                };
                let staff_delta = if id == WhatIfId::OpenLane2 && base.lanes_open() < 2 {
                    1
                } else {
                    0
                };
                let extra = match id {
                    WhatIfId::DoNothing => "",
                    WhatIfId::OpenLane2 => "; one extra cashier",
                    WhatIfId::FoldLine => "; wait unchanged, line held inside the barriers",
                    WhatIfId::Reroute => "; line moves into the shop aisle, slows browsing",
                };
                let entr = if e >= Los::C {
                    format!("; entrance reaches LOS {}", e.letter())
                } else {
                    String::new()
                };
                let gave_up = mean(outs.iter().map(|o| o.abandoned as f64));
                let gave_txt = if gave_up >= 1.0 {
                    format!("; ~{gave_up:.0} give up and leave")
                } else {
                    String::new()
                };
                let opt = WhatIfOption {
                    id,
                    label: id.label().to_string(),
                    blocked_s: blocked.round(),
                    avg_wait_s: wait.round(),
                    peak_queue: peak,
                    passage_los: p,
                    entrance_los: e,
                    staff_delta,
                    note: format!("{clear_txt}{extra}{entr}{gave_txt}."),
                    recommended: false,
                };
                (opt, gave_up)
            })
            .collect()
    });
    let scores: Vec<f64> = results.iter().map(|(o, g)| score(o, *g, horizon)).collect();
    let mut options: Vec<WhatIfOption> = results.into_iter().map(|(o, _)| o).collect();
    if let Some(best) = (0..options.len()).min_by(|&a, &b| scores[a].partial_cmp(&scores[b]).expect("finite score")) {
        options[best].recommended = true;
    }
    WhatIf {
        horizon_s: horizon,
        computed_ms: started.elapsed().as_secs_f64() * 1000.0,
        options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Controls, Preset};
    use space::Space;

    #[test]
    fn opening_lane_2_beats_doing_nothing_in_a_spill() {
        let mut s = Sim::new(Space::demo_concourse(), Controls::default());
        s.heat_enabled = false;
        s.apply_preset(Preset::Spot);
        for _ in 0..(240.0 / DT) as usize {
            s.step(DT);
        }
        let w = whatif(&s, 420.0, &[1]);
        let get = |id| w.options.iter().find(|o| o.id == id).unwrap().clone();
        let nothing = get(WhatIfId::DoNothing);
        let lane2 = get(WhatIfId::OpenLane2);
        // At a steady 12/min two 10 s tills only just keep up, so the backlog may not clear within
        // the horizon; lane 2 must still never be worse on the walkway and clearly better otherwise.
        assert!(
            nothing.blocked_s >= lane2.blocked_s,
            "nothing {nothing:?} vs lane2 {lane2:?}"
        );
        assert!(
            nothing.avg_wait_s > lane2.avg_wait_s + 30.0,
            "nothing {nothing:?} vs lane2 {lane2:?}"
        );
        assert!(nothing.peak_queue > lane2.peak_queue);
        assert!(nothing.entrance_los >= lane2.entrance_los);
        assert!(w.options.iter().filter(|o| o.recommended).count() == 1);
    }
}
