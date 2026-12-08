//! Command-line Scenario Lab.
//!
//!   cargo run -p sim -- --preset spot-a-queue --seed 42 --minutes 8
//!   cargo run -p sim -- --checkout 9 --passers 25 --service 12 --lane2 --minutes 10
//!   cargo run -p sim -- --preset spot --minutes 4 --whatif
//!   cargo run -p sim -- --eval
//!   cargo run -p sim -- --preset spot --json        (one snapshot per 30 s as JSON lines)

use sim::{Barrier, Controls, DT, Preset, ScenarioEvent, Sim, evaluate, whatif};
use space::Space;

fn usage() -> ! {
    eprintln!(
        "usage: sim [--preset observe|spot|respond] [--seed N] [--minutes M]\n           [--checkout PER_MIN] [--passers PER_MIN] [--service S] [--walk M_PER_S]\n           [--lane2] [--folded] [--reroute] [--event rush|group|camera|break|observe|spot|respond@SECONDS]\n           [--whatif] [--eval] [--json]"
    );
    std::process::exit(2)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut c = Controls::default();
    let mut preset = None;
    let mut minutes = 6.0;
    let mut do_whatif = false;
    let mut do_eval = false;
    let mut json = false;
    let mut events: Vec<(f64, ScenarioEvent)> = vec![];
    let mut presets_at: Vec<(f64, Preset)> = vec![];
    let mut i = 0;
    let val = |i: &mut usize| -> String {
        *i += 1;
        args.get(*i).cloned().unwrap_or_else(|| usage())
    };
    let num = |s: String| -> f64 { s.parse().unwrap_or_else(|_| usage()) };
    while i < args.len() {
        match args[i].as_str() {
            "--preset" => preset = Some(Preset::parse(&val(&mut i)).unwrap_or_else(|| usage())),
            "--seed" => c.seed = num(val(&mut i)) as u64,
            "--minutes" => minutes = num(val(&mut i)),
            "--checkout" => c.checkout_per_min = num(val(&mut i)),
            "--passers" => c.passers_per_min = num(val(&mut i)),
            "--service" => c.service_s = num(val(&mut i)),
            "--walk" => c.walk_speed = num(val(&mut i)),
            "--lane2" => c.lane2 = true,
            "--folded" => c.barrier = Barrier::Folded,
            "--reroute" => c.reroute = true,
            "--whatif" => do_whatif = true,
            "--eval" => do_eval = true,
            "--json" => json = true,
            "--plan" => {
                // --plan lunch_rush:30:1   (situation : crowd % : tills at start)
                let v = val(&mut i);
                let mut it = v.split(':');
                let situation =
                    serde_json::from_value(serde_json::Value::String(it.next().unwrap_or("lunch_rush").to_string()))
                        .unwrap_or_else(|_| usage());
                let crowd_pct = it.next().map(|x| x.parse().unwrap_or_else(|_| usage())).unwrap_or(0.0);
                let lanes = it.next().map(|x| x.parse().unwrap_or_else(|_| usage())).unwrap_or(1);
                let r = sim::plan::plan(
                    &Space::demo_concourse(),
                    None,
                    &sim::plan::PlanRequest {
                        from: sim::plan::From::Fresh,
                        situation,
                        crowd_pct,
                        lanes,
                        minutes,
                        service_s: None,
                        action: None,
                        action_at_s: None,
                    },
                );
                println!(
                    "{} ({} ms)\n{}\n{}",
                    r.situation_label, r.computed_ms, r.demand_note, r.verdict
                );
                for (name, s) in [("do nothing", &r.baseline.summary), ("suggested", &r.suggested.summary)]
                    .into_iter()
                    .chain(r.others.iter().map(|o| (o.label.as_str(), &o.summary)))
                {
                    println!(
                        "  {name:<28} blocked {:>5.1} min · first {:>8} · wait {:>4.0} s · peak {:>3} · entrance {:?} · gave up {} · extra staff {} min",
                        s.blocked_min,
                        s.first_block_clock.clone().unwrap_or("-".into()),
                        s.avg_wait_s,
                        s.peak_queue,
                        s.worst_entrance,
                        s.gave_up,
                        s.extra_staff_min
                    );
                }
                return;
            }
            "--event" => {
                let v = val(&mut i);
                let (name, at) = v.split_once('@').unwrap_or((v.as_str(), "60"));
                if let Some(p) = Preset::parse(name) {
                    presets_at.push((at.parse().unwrap_or_else(|_| usage()), p));
                    i += 1;
                    continue;
                }
                let e = match name {
                    "rush" => ScenarioEvent::Rush,
                    "group" => ScenarioEvent::StationaryGroup,
                    "camera" => ScenarioEvent::CameraDrop,
                    "break" => ScenarioEvent::StaffBreak,
                    _ => usage(),
                };
                events.push((at.parse().unwrap_or_else(|_| usage()), e));
            }
            "-h" | "--help" => usage(),
            _ => usage(),
        }
        i += 1;
    }
    let space = Space::demo_concourse();

    if do_eval {
        let t0 = std::time::Instant::now();
        let ev = evaluate(&space, &[1, 2, 3]);
        println!("{}\n", ev.scenario);
        println!(
            "{:<44} {:>9} {:>10} {:>7} {:>6} {:>9} {:>9} {:>9}",
            "policy", "blocked s", "obs→alert", "missed", "false", "wait s", "abandon", "staff min"
        );
        for p in &ev.policies {
            println!(
                "{:<44} {:>9.0} {:>10} {:>7.1} {:>6.1} {:>9.0} {:>9.1} {:>9.0}",
                p.label,
                p.blocked_s,
                p.obstruction_to_alert_s
                    .map(|x| format!("{x:.0}"))
                    .unwrap_or("-".into()),
                p.missed_alerts,
                p.false_alerts,
                p.avg_wait_s,
                p.abandoned,
                p.staff_min
            );
        }
        println!(
            "\n{} seeded runs per policy, {:.1} s",
            ev.runs,
            t0.elapsed().as_secs_f64()
        );
        return;
    }

    let mut s = Sim::new(
        space,
        Controls {
            seed: c.seed,
            ..Controls::default()
        },
    );
    s.heat_enabled = json;
    if let Some(p) = preset {
        s.apply_preset(p);
    } else {
        s.set_controls(c);
    }
    if !json {
        println!(
            "{:>8} {:>5} {:>6} {:>8} {:>8} {:>5} {:>6} {:>5}  alert",
            "clock", "queue", "lanes", "arr/min", "pass/min", "LOS", "p/m²", "entr"
        );
    }
    let steps = (minutes * 60.0 / DT).round() as usize;
    let mut fired = vec![false; events.len()];
    let mut fired_p = vec![false; presets_at.len()];
    for k in 1..=steps {
        s.step(DT);
        for (j, (at, e)) in events.iter().enumerate() {
            if !fired[j] && s.t() >= *at {
                s.trigger(*e);
                fired[j] = true;
            }
        }
        for (j, (at, p)) in presets_at.iter().enumerate() {
            if !fired_p[j] && s.t() >= *at {
                s.apply_preset(*p);
                fired_p[j] = true;
            }
        }
        if k % (30.0 / DT) as usize == 0 {
            let snap = s.snapshot();
            if json {
                println!("{}", serde_json::to_string(&snap).expect("json"));
            } else {
                if std::env::var("SIM_DEBUG").is_ok() {
                    eprint!("{}", s.debug_tills());
                }
                let r = &snap.records[0];
                let f = |v: Option<f64>| v.map(|x| format!("{x:.0}")).unwrap_or("unknown".into());
                println!(
                    "{:>8} {:>5} {:>6} {:>8} {:>8} {:>5} {:>6.2} {:>5}  {:?}: {}",
                    snap.clock,
                    r.waiting_est.map(|x| x.to_string()).unwrap_or("?".into()),
                    snap.lanes_open,
                    f(r.arrivals_per_min),
                    f(r.passing_per_min),
                    snap.passage.los.letter(),
                    snap.passage.density,
                    snap.entrance.los.letter(),
                    snap.alert.level,
                    snap.alert.title
                );
            }
        }
    }
    if !json {
        println!(
            "\npassage blocked (LOS D+): {:.0} s · peak queue {} · abandoned {}",
            s.blocked_s,
            s.peak_queue,
            s.abandoned()
        );
        for h in s.take_history().iter().filter(|h| h.kind != "scenario") {
            println!("  {} [{}] {}", h.clock, h.kind, h.text);
        }
    }
    if do_whatif {
        let w = whatif(&s, 600.0, &[1, 2]);
        println!("\nwhat-if, next 10 min ({:.0} ms):", w.computed_ms);
        for o in &w.options {
            println!(
                "  {} {:<28} blocked {:>4.0} s · wait {:>4.0} s · peak {:>3} · passage {} · entrance {} · {}",
                if o.recommended { "*" } else { " " },
                o.label,
                o.blocked_s,
                o.avg_wait_s,
                o.peak_queue,
                o.passage_los.letter(),
                o.entrance_los.letter(),
                o.note
            );
        }
    }
}
