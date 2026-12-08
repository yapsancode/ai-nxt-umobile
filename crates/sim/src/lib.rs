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
pub mod rng;
pub mod whatif;

pub use engine::{
    Controls, DT, Heat, HistoryEvent, Link, Preset, QueueInfo, ScenarioEvent, Sim, Snapshot, TrendPoint, clock_of,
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
}
