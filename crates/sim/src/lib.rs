//! Scenario Lab: the simulated floor, the what-if engine and the policy evaluation.
//!
//! ```no_run
//! use sim::{Controls, Preset, Sim, DT};
//! let mut s = Sim::new(space::Space::demo_concourse(), Controls::default());
//! s.apply_preset(Preset::Spot);
//! for _ in 0..600 { s.step(DT); }
//! println!("{}", s.snapshot().alert.title);
//! ```

pub mod engine;
pub mod eval;
pub mod layout;
pub mod nav;
pub mod par;
pub mod plan;
pub mod qtheory;
mod replay_math;
pub mod rng;
pub mod score;
pub mod whatif;

pub use engine::{
    Controls, DT, Heat, HistoryEvent, LaneInfo, Link, Preset, QueueInfo, ScenarioEvent, Sim, Snapshot, TaskRouteCheck,
    TrendPoint, clock_of,
};
pub use eval::{EvalPolicy, Evaluation, Policy, evaluate};
pub use layout::Barrier;
pub use whatif::whatif;

#[cfg(test)]
mod tests {
    use super::*;
    use proto::{AlertLevel, Los, RecordStatus};
    use space::Space;

    fn run(s: &mut Sim, secs: f64) {
        for _ in 0..(secs / DT) as usize {
            s.step(DT);
        }
    }

    fn sim(preset: Preset, seed: u64) -> Sim {
        let mut s = Sim::new(
            Space::demo_concourse(),
            Controls {
                seed,
                ..Controls::default()
            },
        );
        s.heat_enabled = false;
        s.apply_preset(preset);
        s
    }

    #[test]
    fn same_seed_same_result() {
        let mut a = sim(Preset::Spot, 7);
        let mut b = sim(Preset::Spot, 7);
        run(&mut a, 120.0);
        run(&mut b, 120.0);
        assert_eq!(a.queue_len(), b.queue_len());
        assert_eq!(a.snapshot().people.len(), b.snapshot().people.len());
    }

    #[test]
    fn observe_flow_stays_inside_its_zone() {
        // brief beat 1: 6/min against one lane serving 6/min
        let mut s = sim(Preset::Observe, 42);
        run(&mut s, 300.0);
        let snap = s.snapshot();
        assert!(s.passage_grade().los <= Los::B, "passage {:?}", s.passage_grade());
        assert!(snap.alert.level <= AlertLevel::Watch, "alert {:?}", snap.alert);
        assert!(snap.records[0].status == RecordStatus::Ok);
    }

    #[test]
    fn spot_a_queue_crosses_the_passage_and_alerts() {
        // brief beat 2: 12/min against 6/min capacity
        let mut s = sim(Preset::Spot, 42);
        run(&mut s, 360.0);
        assert!(s.queue_len() >= 14, "queue {}", s.queue_len());
        assert!(s.overlapping(), "line reaches the passage");
        assert!(s.alert_level() >= AlertLevel::Alert, "alert {:?}", s.snapshot().alert);
        assert!(s.passage_grade().los >= Los::D, "passage {:?}", s.passage_grade());
    }

    #[test]
    fn respond_clears_the_passage() {
        // brief beat 3: lane 2 opens; check passage and entrance afterwards
        let mut s = sim(Preset::Spot, 42);
        run(&mut s, 300.0);
        s.apply_preset(Preset::Respond);
        run(&mut s, 360.0);
        assert_eq!(s.lanes_open(), 2);
        assert!(s.passage_grade().los < Los::D, "passage {:?}", s.passage_grade());
        assert!(s.entrance_grade().los < Los::D);
        let hist = s.take_history();
        assert!(hist.iter().any(|h| h.kind == "check"), "post-action check logged");
    }

    #[test]
    fn stationary_group_is_review_not_alert() {
        let mut s = sim(Preset::Observe, 3);
        run(&mut s, 60.0);
        s.trigger(ScenarioEvent::StationaryGroup);
        run(&mut s, 40.0);
        let a = s.snapshot().alert;
        assert_eq!(a.level, AlertLevel::Review, "{a:?}");
    }

    #[test]
    fn camera_drop_marks_data_uncertain_then_unknown() {
        let mut s = sim(Preset::Observe, 5);
        run(&mut s, 60.0);
        s.trigger(ScenarioEvent::CameraDrop);
        run(&mut s, 5.0);
        let r = &s.snapshot().records[0];
        assert_eq!(r.status, RecordStatus::Uncertain);
        assert!(r.waiting_est.is_some());
        run(&mut s, 15.0);
        let r = &s.snapshot().records[0];
        assert_eq!(r.status, RecordStatus::Unknown);
        assert!(r.waiting_est.is_none(), "missing count is unknown, never 0");
        assert!(r.last_obs_age_s >= 19.0);
    }

    #[test]
    fn queue_matches_littles_law_roughly() {
        // M/G/1 at rho = 0.75 (4.5/min vs 6/min): Pollaczek-Khinchine with CV 0.5 gives Lq ~ 1.4
        let mut s = Sim::new(
            Space::demo_concourse(),
            Controls {
                checkout_per_min: 4.5,
                seed: 11,
                ..Controls::default()
            },
        );
        s.heat_enabled = false;
        run(&mut s, 120.0);
        let mut acc = 0.0;
        let n = 6000;
        for _ in 0..n {
            s.step(DT);
            acc += s.queue_len() as f64;
        }
        let lq = acc / n as f64;
        assert!(lq > 0.3 && lq < 4.0, "Lq {lq}");
    }

    // ---- the mall supermarket: N tills, self-checkouts, shared line ----

    fn market(preset: Preset, seed: u64) -> Sim {
        let space = Space::demo_supermarket();
        let controls = Controls {
            seed,
            ..Controls::for_space(&space)
        };
        let mut s = Sim::new(space, controls);
        s.heat_enabled = false;
        s.apply_preset(preset);
        s
    }

    /// (worst passage density, worst entrance density, steps with the line in the passage)
    /// over the next `secs`. Measure sustained clearance, not just the final tick.
    fn worst_over(s: &mut Sim, secs: f64) -> (f64, f64, usize) {
        let (mut p, mut e) = (0.0_f64, 0.0_f64);
        let mut overlap_steps = 0;
        for _ in 0..(secs / DT) as usize {
            s.step(DT);
            p = p.max(s.passage_grade().density);
            e = e.max(s.entrance_grade().density);
            if s.overlapping() {
                overlap_steps += 1;
            }
        }
        (p, e, overlap_steps)
    }

    #[test]
    fn supermarket_starts_calm_with_three_tills_and_a_busy_floor() {
        let mut s = market(Preset::Observe, 42);
        assert_eq!(s.lanes_open(), 3);
        let snap = s.snapshot();
        assert_eq!(snap.site_id, "mall-supermarket");
        assert_eq!(snap.lanes.len(), 10);
        assert!(snap.lanes[..6].iter().all(|l| l.kind == space::LaneKind::Staffed));
        assert!(
            snap.lanes[6..]
                .iter()
                .all(|l| l.kind == space::LaneKind::SelfCheckout && l.open)
        );
        assert_eq!(snap.lanes.iter().filter(|l| l.open).count(), 3 + 4);
        let crowd = snap
            .people
            .iter()
            .filter(|p| p.kind == proto::PersonKind::Shopper)
            .count();
        assert!((40..=150).contains(&crowd), "{crowd} shoppers at the start");
        let (p, _, _) = worst_over(&mut s, 300.0);
        assert!(s.queue_len() < 12, "queue {}", s.queue_len());
        assert!(Los::from_density(p) <= Los::B, "walkway {p}");
        assert!(s.alert_level() <= AlertLevel::Watch);
    }

    #[test]
    fn till_counts_follow_the_controls_for_any_n() {
        let mut s = market(Preset::Observe, 1);
        for want in [5u32, 6, 2, 1, 4] {
            let mut c = s.controls().clone();
            c.tills = want;
            s.set_controls(c);
            run(&mut s, 90.0);
            assert_eq!(s.lanes_open(), want, "tills {want}");
            assert_eq!(s.controls().lane2, want >= 2);
            assert_eq!(s.snapshot().lanes.iter().filter(|l| l.open).count() as u32, want + 4);
        }
        // "open another till" opens exactly one more, and stops at the last till
        let mut s = market(Preset::Observe, 2);
        s.apply_action(proto::WhatIfId::OpenLane2);
        assert_eq!(s.controls().tills, 4);
        for _ in 0..5 {
            s.apply_action(proto::WhatIfId::OpenLane2);
        }
        assert_eq!(s.controls().tills, 6, "the store has six staffed tills");
        run(&mut s, 90.0);
        assert_eq!(s.lanes_open(), 6);
        // out-of-range requests are clamped
        let mut c = s.controls().clone();
        c.tills = 99;
        s.set_controls(c);
        assert_eq!(s.controls().tills, 6);
        // the concourse still counts one and two
        let mut c = Sim::new(Space::demo_concourse(), Controls::default());
        assert_eq!(c.lanes_open(), 1);
        c.apply_action(proto::WhatIfId::OpenLane2);
        run(&mut c, 60.0);
        assert_eq!(c.lanes_open(), 2);
        assert_eq!(c.snapshot().lanes.len(), 2);
        assert_eq!(c.snapshot().site_id, "demo-concourse");
    }

    #[test]
    fn supermarket_same_seed_same_result() {
        let mut a = market(Preset::Spot, 9);
        let mut b = market(Preset::Spot, 9);
        run(&mut a, 150.0);
        run(&mut b, 150.0);
        assert_eq!(a.queue_len(), b.queue_len());
        let (pa, pb) = (a.snapshot().people, b.snapshot().people);
        assert_eq!(pa.len(), pb.len());
        assert!(pa.iter().zip(&pb).all(|(x, y)| x.x == y.x && x.y == y.y));
    }

    #[test]
    fn supermarket_spot_spills_into_the_walkway_and_entrance() {
        let mut s = market(Preset::Spot, 42);
        run(&mut s, 570.0);
        assert!(s.queue_len() >= 35, "queue {}", s.queue_len());
        assert!(s.overlapping(), "the line reaches the walkway");
        assert!(s.alert_level() >= AlertLevel::Alert, "alert {:?}", s.snapshot().alert);
        let (p, e, _) = worst_over(&mut s, 180.0);
        assert!(Los::from_density(p) >= Los::D, "walkway {p}");
        assert!(Los::from_density(e) >= Los::C, "entrance {e}");
    }

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn opening_tills_in_the_supermarket_clears_the_walkway_and_entrance() {
        let mut base = market(Preset::Spot, 42);
        run(&mut base, 570.0);
        assert!(base.overlapping(), "setup: the line is in the walkway");
        let mut nothing = base.clone();
        let mut respond = base.clone();
        // brief beat 3: two more tills open and the rush eases
        respond.apply_preset(Preset::Respond);
        run(&mut nothing, 420.0);
        run(&mut respond, 420.0);
        assert_eq!(respond.lanes_open(), 5);
        let (pn, en, on) = worst_over(&mut nothing, 180.0);
        let (pr, er, or) = worst_over(&mut respond, 180.0);
        assert!(on > 0, "setup: doing nothing still blocks the walkway");
        assert!(or * 10 < on, "line still in the walkway: {or} vs {on} overlap steps");
        assert!(pr < pn, "walkway {pr} with five tills vs {pn} with three");
        assert!(Los::from_density(pr) < Los::D, "walkway {pr}");
        assert!(er < en && Los::from_density(er) < Los::D, "entrance {er} vs {en}");
        // Replay checkpoint from the original Windows run, independent of the LOS rules above.
        assert_eq!((or, on, respond.queue_len(), nothing.queue_len()), (0, 1800, 20, 94));
        assert!(
            respond.queue_len() + 25 < nothing.queue_len(),
            "{} vs {}",
            respond.queue_len(),
            nothing.queue_len()
        );
        let hist = respond.take_history();
        assert!(hist.iter().any(|h| h.kind == "check"), "post-action check logged");
    }

    #[test]
    fn one_shared_line_feeds_every_till_and_splits_back() {
        let mut s = market(Preset::Spot, 3);
        run(&mut s, 330.0);
        let q = s.queue_len();
        assert!(q >= 10, "queue {q}");
        let mut c = s.controls().clone();
        c.single_line = true;
        s.set_controls(c);
        assert_eq!(s.queue_len(), q, "nobody lost in the merge");
        let lanes = s.snapshot().lanes;
        let staffed_q: Vec<u32> = lanes[..3].iter().map(|l| l.queue).collect();
        assert!(staffed_q.iter().all(|&n| n == staffed_q[0]), "{staffed_q:?}: one line");
        run(&mut s, 120.0);
        assert_eq!(s.lanes_open(), 3);
        assert!(s.take_history().iter().any(|h| h.text.contains("one shared line")));
        let mut c = s.controls().clone();
        c.single_line = false;
        s.set_controls(c);
        let sizes: Vec<u32> = s.snapshot().lanes[..3].iter().map(|l| l.queue).collect();
        assert!(sizes.iter().all(|&n| n > 0), "{sizes:?}: a line per till again");
        // the concourse refuses a shared line (it has no such mode)
        let mut c = Sim::new(Space::demo_concourse(), Controls::default());
        c.apply_action(proto::WhatIfId::SingleLine);
        assert!(!c.controls().single_line);
    }

    #[test]
    fn self_checkouts_are_slower_and_never_need_staff() {
        let mut s = market(Preset::Observe, 5);
        run(&mut s, 600.0);
        let lanes = s.snapshot().lanes;
        assert!(lanes[6..].iter().all(|l| l.open && l.serving));
        // 4 self-checkouts at 90 s and 3 tills at 45 s: 2.7 + 4.0 per minute
        let f = s.forecast();
        assert!(
            (f.capacity_per_min - 6.7).abs() < 0.2,
            "capacity {}",
            f.capacity_per_min
        );
        assert!(s.waits().len() >= 15, "{} customers served in 10 min", s.waits().len());
    }
}
