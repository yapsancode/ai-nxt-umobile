//! Resource utilisation both ways: how busy each checkout is, and the quiet-time advice ("close a
//! checkout and free the cashier"). The busy alert covers the other direction (open one more).
//!
//! Nothing here draws random numbers, spawns people or changes the controls: it only watches, so
//! every seeded run gives the same numbers with or without it.

use super::*;
use serde::{Deserialize, Serialize};

/// Smoothing for "busy %": an exponential window of about 5 minutes.
pub const BUSY_TAU_S: f64 = 300.0;
/// A checkout must have been open this long before it can be called quiet.
pub const MIN_OPEN_S: f64 = 300.0;
/// The quiet conditions must hold this long before the advice shows.
pub const QUIET_HOLD_S: f64 = 120.0;
/// After closing one, the checkouts left open must run at or below this share of their capacity.
pub const QUIET_MAX_LOAD: f64 = 0.7;

/// The number part of the quiet-time rule, so a plan run can be read with the same rule: two or more
/// staffed checkouts open, a short line (no more people than checkouts open), and the checkouts left
/// open after closing one would run at most `QUIET_MAX_LOAD` of their capacity. `walkway_clear` is
/// "the walkway is at A-B" (the caller's own reading).
pub fn quiet_to_close(
    open_staffed: usize,
    queue: usize,
    arrivals_per_min: f64,
    capacity_after_per_min: f64,
    walkway_clear: bool,
) -> bool {
    walkway_clear
        && open_staffed >= 2
        && queue <= open_staffed
        && arrivals_per_min <= QUIET_MAX_LOAD * capacity_after_per_min
}

/// Per-checkout busy tracking (index = checkout, staffed first).
#[derive(Clone, Debug, Default)]
pub(super) struct StaffWatch {
    /// Smoothed busy time and smoothed open time (their ratio is the busy share, without the
    /// start-up bias a single smoothed value would have).
    ema_busy: Vec<f64>,
    ema_open: Vec<f64>,
    /// Seconds open without a break in being open.
    open_s: Vec<f64>,
    /// Totals over the whole run.
    busy_total_s: Vec<f64>,
    open_total_s: Vec<f64>,
    quiet_since: Option<f64>,
    advice: Option<StaffingAdvice>,
}

/// The quiet-time advice (contract `StaffingAdvice`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaffingAdvice {
    /// Always `close` for now: opening is what the busy alert asks for.
    pub kind: String,
    pub lane_id: String,
    pub label: String,
    /// How busy that checkout was over about the last 5 minutes, 0-100.
    pub busy_pct: f64,
    /// Customers per minute heading to the checkouts now.
    pub customers_per_min: f64,
    /// What the checkouts left open could serve per minute.
    pub capacity_after_per_min: f64,
    /// Clock time the floor turned quiet.
    pub since: String,
    pub title: String,
    pub reason: String,
}

/// Busy share of one checkout over the run (contract `CheckoutBusy`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckoutBusy {
    pub id: String,
    pub label: String,
    /// Minutes it was open.
    pub open_min: f64,
    /// Share of its open time spent serving, 0-100.
    pub busy_pct: f64,
}

impl StaffWatch {
    fn fit(&mut self, n: usize) {
        if self.ema_busy.len() != n {
            self.ema_busy.resize(n, 0.0);
            self.ema_open.resize(n, 0.0);
            self.open_s.resize(n, 0.0);
            self.busy_total_s.resize(n, 0.0);
            self.open_total_s.resize(n, 0.0);
        }
    }
}

impl Sim {
    /// Every step: add this step's busy and open time per checkout.
    pub(super) fn staffing_tick(&mut self, dt: f64) {
        let n = self.tills.len();
        let k = (dt / BUSY_TAU_S).min(1.0);
        let serving: Vec<(bool, bool)> = self
            .tills
            .iter()
            .map(|t| (self.till_serving(t), t.busy.is_some()))
            .collect();
        let w = &mut self.staff;
        w.fit(n);
        for (i, (on, busy)) in serving.into_iter().enumerate() {
            if on {
                let b = if busy { 1.0 } else { 0.0 };
                w.ema_busy[i] += (b - w.ema_busy[i]) * k;
                w.ema_open[i] += (1.0 - w.ema_open[i]) * k;
                w.open_s[i] += dt;
                w.busy_total_s[i] += b * dt;
                w.open_total_s[i] += dt;
            } else {
                w.open_s[i] = 0.0;
            }
        }
    }

    /// Busy share of checkout `i` over about the last 5 minutes it was open, 0-100.
    pub fn busy_pct(&self, i: usize) -> f64 {
        let w = &self.staff;
        match (w.ema_busy.get(i), w.ema_open.get(i)) {
            (Some(b), Some(o)) if *o > 1e-6 => (b / o * 100.0).clamp(0.0, 100.0),
            _ => 0.0,
        }
    }

    /// Busy share of every checkout that was open during the run.
    pub fn checkout_busy(&self) -> Vec<CheckoutBusy> {
        let w = &self.staff;
        (0..self.tills.len())
            .filter(|&i| w.open_total_s.get(i).copied().unwrap_or(0.0) > 0.0)
            .map(|i| CheckoutBusy {
                id: self.layout.lane_ids[i].clone(),
                label: self.layout.lane_label(i),
                open_min: (w.open_total_s[i] / 6.0).round() / 10.0,
                busy_pct: (w.busy_total_s[i] / w.open_total_s[i] * 100.0).round(),
            })
            .collect()
    }

    /// Start the run totals of `checkout_busy` again (a plan fork measures only its own future).
    pub fn reset_busy_totals(&mut self) {
        let w = &mut self.staff;
        w.busy_total_s.iter_mut().for_each(|v| *v = 0.0);
        w.open_total_s.iter_mut().for_each(|v| *v = 0.0);
    }

    /// The staffed checkouts open and serving now.
    fn open_staffed(&self) -> Vec<usize> {
        (0..self.layout.n_staffed)
            .filter(|&i| self.tills[i].wanted && self.till_serving(&self.tills[i]))
            .collect()
    }

    /// The open staffed checkout to close first: the least busy one that has been open for a while
    /// (None with fewer than two open).
    pub fn quietest_open(&self) -> Option<usize> {
        let open = self.open_staffed();
        if open.len() < 2 {
            return None;
        }
        open.into_iter()
            .filter(|&i| self.staff.open_s.get(i).copied().unwrap_or(0.0) >= MIN_OPEN_S)
            .min_by(|&a, &b| self.busy_pct(a).total_cmp(&self.busy_pct(b)).then(b.cmp(&a)))
    }

    /// Every half second: is the floor quiet enough to close a checkout?
    pub(super) fn update_staffing(&mut self) {
        let candidate = self.quiet_candidate();
        match candidate {
            Some((i, after)) => {
                let since = *self.staff.quiet_since.get_or_insert(self.t);
                if self.t - since >= QUIET_HOLD_S {
                    let label = self.layout.lane_label(i);
                    let busy = self.busy_pct(i).round();
                    let rate = self.forecast.arrivals_per_min;
                    self.staff.advice = Some(StaffingAdvice {
                        kind: "close".into(),
                        lane_id: self.layout.lane_ids[i].clone(),
                        label: label.clone(),
                        busy_pct: busy,
                        customers_per_min: (rate * 10.0).round() / 10.0,
                        capacity_after_per_min: (after * 10.0).round() / 10.0,
                        since: clock_of(since),
                        title: format!("Quiet: {label} can close"),
                        reason: self.layout.reword(&format!(
                            "{label} was busy {busy:.0}% of the last 5 min. {} a minute arriving; the checkouts left open serve {after:.0} a minute. Close it after the last customer and free the cashier to restock or help on the floor.",
                            if rate.round() == 1.0 {
                                "1 customer".to_string()
                            } else {
                                format!("{rate:.0} customers")
                            }
                        )),
                    });
                }
            }
            None => {
                self.staff.quiet_since = None;
                self.staff.advice = None;
            }
        }
    }

    /// The checkout to close and what the rest could then serve per minute, when the floor is quiet:
    /// no alert, walkway clear (LOS A-B), no forecast spill, a short line, two or more staffed
    /// checkouts open, and the rest would still run at most `QUIET_MAX_LOAD` of their capacity.
    fn quiet_candidate(&self) -> Option<(usize, f64)> {
        if self.level != AlertLevel::Ok || self.camera_age().is_some() || self.forecast.spill_in_s.is_some() {
            return None;
        }
        if self.passage_grade().los >= Los::C {
            return None;
        }
        let open = self.open_staffed();
        if open.len() < 2 || self.queue_len() > open.len() {
            return None;
        }
        let i = self.quietest_open()?;
        let after = self.capacity_per_min() - 60.0 / self.till_service_s(i).max(1.0);
        quiet_to_close(
            open.len(),
            self.queue_len(),
            self.forecast.arrivals_per_min,
            after,
            true,
        )
        .then_some((i, after))
    }

    pub fn staffing_advice(&self) -> Option<&StaffingAdvice> {
        self.staff.advice.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Sim, secs: f64) {
        for _ in 0..(secs / DT) as usize {
            s.step(DT);
        }
    }

    fn quiet_floor() -> Sim {
        let space = Space::demo_concourse();
        let c = Controls {
            checkout_per_min: 2.0,
            passers_per_min: 4.0,
            tills: 2,
            lane2: true,
            seed: 7,
            ..Controls::for_space(&space)
        };
        let mut s = Sim::new(space, c);
        s.heat_enabled = false;
        s
    }

    #[test]
    fn a_quiet_floor_with_two_checkouts_open_advises_closing_one() {
        let mut s = quiet_floor();
        run(&mut s, 9.0 * 60.0);
        let a = s.staffing_advice().expect("quiet advice after 9 quiet minutes");
        assert_eq!(a.kind, "close");
        assert!(a.busy_pct < 60.0, "{a:?}");
        assert!(
            a.customers_per_min <= QUIET_MAX_LOAD * a.capacity_after_per_min + 0.1,
            "{a:?}"
        );
        assert!(s.busy_pct(0) >= 0.0 && s.busy_pct(0) <= 100.0);
        // the advice is a separate signal: the alert stays calm
        assert_eq!(s.snapshot().alert.level, AlertLevel::Ok);
    }

    #[test]
    fn no_advice_with_one_checkout_or_a_busy_floor() {
        let space = Space::demo_concourse();
        let mut one = Sim::new(
            space.clone(),
            Controls {
                checkout_per_min: 2.0,
                seed: 7,
                ..Controls::for_space(&space)
            },
        );
        one.heat_enabled = false;
        run(&mut one, 9.0 * 60.0);
        assert!(one.staffing_advice().is_none(), "never close the last checkout");

        let mut busy = Sim::new(
            space.clone(),
            Controls {
                checkout_per_min: 11.0,
                tills: 2,
                lane2: true,
                seed: 7,
                ..Controls::for_space(&space)
            },
        );
        busy.heat_enabled = false;
        run(&mut busy, 9.0 * 60.0);
        assert!(busy.staffing_advice().is_none(), "11/min needs both checkouts");
    }

    #[test]
    fn closing_frees_the_quietest_checkout_and_leaves_one_open() {
        let mut s = quiet_floor();
        run(&mut s, 9.0 * 60.0);
        let lane = s.staffing_advice().expect("advice").lane_id.clone();
        s.apply_action(WhatIfId::CloseLane);
        run(&mut s, 60.0);
        let snap = s.snapshot();
        let closed = snap.lanes.iter().find(|l| l.id == lane).unwrap();
        assert!(!closed.open, "{lane} should be closed");
        assert_eq!(snap.lanes_open, 1);
        // with one open the advice cannot ask for another close
        run(&mut s, 6.0 * 60.0);
        assert!(s.staffing_advice().is_none());
    }

    #[test]
    fn no_checkout_stays_frozen_on_a_wedged_customer() {
        // Regression: with both concourse checkouts open for hours, a called customer could shuffle
        // 14 m from Checkout 1 forever and hold it at "busy 100%" while Checkout 2 did all the work.
        let space = Space::demo_concourse();
        let c = Controls {
            checkout_per_min: 2.5,
            tills: 2,
            lane2: true,
            seed: 42,
            ..Controls::for_space(&space)
        };
        let mut s = Sim::new(space, c);
        s.heat_enabled = false;
        let mut frozen_10min_windows = 0;
        for _ in 0..12 {
            run(&mut s, 600.0);
            if s.snapshot().lanes.iter().any(|l| l.busy_pct >= 99.0) {
                frozen_10min_windows += 1;
            }
        }
        assert!(
            frozen_10min_windows <= 1,
            "a checkout looked frozen in {frozen_10min_windows} of 12 windows"
        );
        assert!(s.waits().len() > 300, "served {}", s.waits().len());
    }

    #[test]
    fn busy_share_matches_service_time_at_a_steady_load() {
        // 3/min at 10 s each on one checkout is about 50% busy
        let space = Space::demo_concourse();
        let c = Controls {
            checkout_per_min: 3.0,
            passers_per_min: 2.0,
            seed: 11,
            ..Controls::for_space(&space)
        };
        let mut s = Sim::new(space, c);
        s.heat_enabled = false;
        run(&mut s, 20.0 * 60.0);
        let b = s.checkout_busy();
        let first = b.first().expect("checkout 1 was open");
        assert!((first.busy_pct - 50.0).abs() < 20.0, "{b:?}");
    }
}
