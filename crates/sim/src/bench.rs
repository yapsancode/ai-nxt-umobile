//! Timing probes (`cargo test -p sim --release -- --ignored --nocapture bench`). They print
//! wall-clock milliseconds and assert nothing about speed.

use crate::engine::{Controls, DT, Preset, Sim};
use crate::plan::{PlanRequest, Situation, plan};
use space::Space;
use std::time::Instant;

/// A 15-minute lunch-rush plan on the supermarket (the baseline plus every response).
#[test]
#[ignore]
fn bench_plan_15_min_supermarket_peak() {
    let space = Space::by_id("mall-supermarket").expect("site");
    let req = PlanRequest {
        situation: Situation::LunchRush,
        crowd_pct: 30.0,
        lanes: 1,
        minutes: 15.0,
        ..PlanRequest::default()
    };
    let t0 = Instant::now();
    let r = plan(&space, None, &req);
    println!(
        "bench plan 15 min supermarket peak: {:.0} ms ({} options)",
        t0.elapsed().as_secs_f64() * 1000.0,
        2 + r.others.len()
    );
}

/// 1,000 live steps (100 s of floor time) on the supermarket at its Spot peak, after a 5 min warm-up.
#[test]
#[ignore]
fn bench_1000_live_steps_supermarket_peak() {
    let space = Space::by_id("mall-supermarket").expect("site");
    let c = Controls {
        seed: 42,
        ..Controls::for_space(&space)
    };
    let mut s = Sim::new(space, c);
    s.heat_enabled = true;
    s.apply_preset(Preset::Spot);
    for _ in 0..3000 {
        s.step(DT);
    }
    let people = s.snapshot().people.len();
    let t0 = Instant::now();
    for _ in 0..1000 {
        s.step(DT);
    }
    println!(
        "bench 1000 live steps supermarket peak ({people} people): {:.0} ms",
        t0.elapsed().as_secs_f64() * 1000.0
    );
}
