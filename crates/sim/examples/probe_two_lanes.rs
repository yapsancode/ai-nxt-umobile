//! Probe: concourse with both checkouts open at a quiet rate for 3 hours. Prints the line, served
//! count and per-checkout busy every 10 minutes, to find a stuck checkout.
use sim::{Controls, DT, Sim};
use space::Space;

fn main() {
    let space = Space::demo_concourse();
    let rate: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(3.0);
    let c = Controls {
        checkout_per_min: rate,
        tills: 2,
        lane2: true,
        seed: 42,
        ..Controls::for_space(&space)
    };
    let mut s = Sim::new(space, c);
    s.heat_enabled = false;
    let step = DT * 2.0;
    for k in 0..18 {
        for _ in 0..(600.0 / step) as usize {
            s.step(step);
        }
        let snap = s.snapshot();
        let lanes: Vec<String> = snap
            .lanes
            .iter()
            .map(|l| {
                format!(
                    "{} open={} serving={} busy={} q={} b%={}",
                    l.id, l.open, l.serving, l.busy, l.queue, l.busy_pct
                )
            })
            .collect();
        println!(
            "{:>3} min  {}  line={} served={} gave_up={}  {}",
            (k + 1) * 10,
            snap.clock,
            snap.queue.length,
            s.waits().len(),
            s.abandoned(),
            lanes.join(" | ")
        );
        println!("      {}", s.debug_tills());
        let _ = s.take_history();
    }
}
