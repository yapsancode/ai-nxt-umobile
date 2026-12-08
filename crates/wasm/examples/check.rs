//! Native twin of scripts/wasm-check.mjs: same calls, so numbers can be compared.
//! Run: cargo run -p flowline-wasm --example check --release
use flowline_wasm::Core;
use serde_json::Value;
use std::time::Instant;

fn main() {
    let mut e = Core::new(42);
    e.set_scenario(r#"{"preset":"spot"}"#).unwrap();
    let t0 = Instant::now();
    for _ in 0..1200 {
        e.step(0.1);
    }
    let step_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t0 = Instant::now();
    let fj = e.frame_json().unwrap();
    let frame_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if let Ok(p) = std::env::var("FRAME_OUT") {
        std::fs::write(p, &fj).unwrap();
    }
    let f: Value = serde_json::from_str(&fj).unwrap();
    println!(
        "t={:.1} clock={} queue={} wait={}s passage=LOS {} entrance=LOS {} alert={}",
        f["t"].as_f64().unwrap(),
        f["clock"].as_str().unwrap(),
        f["queue"]["length"],
        f["queue"]["est_wait_s"],
        f["passage"]["los"],
        f["entrance"]["los"],
        f["alert"]["level"]
    );
    println!(
        "1200 ticks: {step_ms:.0} ms = {:.2} ms/tick; frame(): {frame_ms:.1} ms, {} bytes",
        step_ms / 1200.0,
        fj.len()
    );
    let t0 = Instant::now();
    e.whatif_json().unwrap();
    println!("whatif {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
    let req = r#"{"from":"live","situation":"as_now","crowd_pct":0,"lanes":1,"minutes":15,"action":"open_lane_2","recopy":true}"#;
    let t0 = Instant::now();
    let p: Value = serde_json::from_str(&e.plan(req).unwrap()).unwrap();
    println!(
        "plan(15 min, open_lane_2) {:.0} ms",
        t0.elapsed().as_secs_f64() * 1000.0
    );
    println!("verdict: {}", p["verdict"].as_str().unwrap());
    println!(
        "baseline {}\nsuggested {} {}",
        p["baseline"]["summary"], p["suggested"]["action"], p["suggested"]["summary"]
    );
}
