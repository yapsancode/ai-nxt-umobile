//! Staffing plan for a day, in 15-minute blocks: how many staffed checkouts to open so customers
//! wait no longer than a target, opening just in time and closing once demand drops. Then a seeded
//! check: the same day simulated with that plan and with "staff for the peak all day".
//!
//! The block sizes come from Erlang C (M/G/c, Allen-Cunneen, see `qtheory`), counting the staffed
//! checkouts only (self-checkouts are extra capacity, so the plan errs on the safe side).

use crate::engine::{Controls, DT, Sim};
use crate::par::par_map;
use crate::qtheory::erlang_c;
use serde::{Deserialize, Serialize};
use space::Space;

/// A checkout is not run above this share of its capacity, whatever the wait target says.
pub const MAX_LOAD: f64 = 0.85;
const STEP_S: f64 = DT * 2.0;

/// One block of the plan (contract `StaffBlock`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaffBlock {
    /// Clock time the block starts, `HH:MM`.
    pub start: String,
    pub customers_per_min: f64,
    /// Staffed checkouts open in this block.
    pub checkouts: u32,
    /// Expected average wait with that many open (Erlang C), seconds.
    pub wait_est_s: f64,
}

/// An open or close in the plan (contract `StaffChange`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaffChange {
    pub at: String,
    pub from: u32,
    pub to: u32,
    /// "Open a 2nd checkout" / "Close down to 1 checkout".
    pub words: String,
}

/// One staffing policy run through the whole day (contract `DayOutcome`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DayOutcome {
    pub policy: String,
    /// Cashier time at staffed checkouts, minutes.
    pub staff_min: f64,
    pub avg_wait_s: f64,
    pub p90_wait_s: f64,
    pub walkway_blocked_min: f64,
    pub gave_up: u32,
    pub served: u32,
    /// Share of the open staffed checkout time spent serving, 0-100.
    pub busy_pct: f64,
}

/// The plan and its check (contract `StaffingDay`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaffingDay {
    pub target_wait_s: f64,
    pub service_s: f64,
    pub max_checkouts: u32,
    pub blocks: Vec<StaffBlock>,
    pub changes: Vec<StaffChange>,
    /// Staffed for the busiest block all day.
    pub fixed: DayOutcome,
    /// Following the plan.
    pub adaptive: DayOutcome,
    /// Cashier-minutes the plan saves against fixed staffing.
    pub staff_min_saved: f64,
    pub seed: u64,
    pub notes: Vec<String>,
}

fn ord(n: u32) -> &'static str {
    match n {
        1 => "1st",
        2 => "2nd",
        3 => "3rd",
        4 => "4th",
        5 => "5th",
        6 => "6th",
        _ => "next",
    }
}

/// Fewest staffed checkouts (1..=max) that keep the expected wait within the target and the load
/// at or below `MAX_LOAD`; `max` when even that is not enough.
pub fn checkouts_needed(per_min: f64, service_s: f64, max: u32, target_wait_s: f64) -> (u32, f64) {
    let max = max.max(1);
    for n in 1..=max {
        let e = erlang_c(n, per_min, service_s);
        if e.rho <= MAX_LOAD && e.wq_mgc_s <= target_wait_s {
            return (n, e.wq_mgc_s);
        }
    }
    (max, erlang_c(max, per_min, service_s).wq_mgc_s)
}

/// The block plan for a day's demand (`arrivals_per_15[i]` people in block i from `start_min`).
pub fn plan_blocks(
    start_min: u32,
    arrivals_per_15: &[f64],
    service_s: f64,
    max: u32,
    target_wait_s: f64,
) -> Vec<StaffBlock> {
    let rates: Vec<f64> = arrivals_per_15.iter().map(|a| (a / 15.0).max(0.0)).collect();
    let mut need: Vec<u32> = rates
        .iter()
        .map(|&r| checkouts_needed(r, service_s, max, target_wait_s).0)
        .collect();
    hold_through_dips(&mut need);
    rates
        .iter()
        .zip(&need)
        .enumerate()
        .map(|(i, (&per_min, &n))| {
            let w = erlang_c(n, per_min, service_s).wq_mgc_s;
            let m = start_min + 15 * i as u32;
            StaffBlock {
                start: format!("{:02}:{:02}", (m / 60) % 24, m % 60),
                customers_per_min: (per_min * 10.0).round() / 10.0,
                checkouts: n,
                wait_est_s: if w.is_finite() { w.round() } else { -1.0 },
            }
        })
        .collect()
}

/// Don't close a checkout for a dip of 30 minutes or less: if the count would come back up within
/// the next two blocks, keep it open (a cashier walking away and back for 15 minutes helps nobody).
pub fn hold_through_dips(need: &mut [u32]) {
    for i in 1..need.len() {
        let prev = need[i - 1];
        if need[i] < prev {
            let back = need[i + 1..need.len().min(i + 3)].iter().copied().max().unwrap_or(0);
            if back >= prev {
                need[i] = prev;
            }
        }
    }
}

pub fn changes_of(blocks: &[StaffBlock]) -> Vec<StaffChange> {
    let mut out = vec![];
    for w in blocks.windows(2) {
        let (a, b) = (w[0].checkouts, w[1].checkouts);
        if a != b {
            let words = if b > a {
                if b - a == 1 {
                    format!("Open a {} checkout", ord(b))
                } else {
                    format!("Open {} more checkouts ({b} in all)", b - a)
                }
            } else {
                format!("Close down to {b} {}", if b == 1 { "checkout" } else { "checkouts" })
            };
            out.push(StaffChange {
                at: w[1].start.clone(),
                from: a,
                to: b,
                words,
            });
        }
    }
    out
}

/// Simulate the whole day with `tills[i]` staffed checkouts open in block i.
pub fn run_day(space: &Space, rates_per_min: &[f64], tills: &[u32], seed: u64, policy: &str) -> DayOutcome {
    let site = Controls::for_space(space);
    let mut s = Sim::new(
        space.clone(),
        Controls {
            seed,
            tills: tills.first().copied().unwrap_or(1),
            lane2: tills.first().copied().unwrap_or(1) >= 2,
            ..site.clone()
        },
    );
    s.heat_enabled = false;
    let steps = (15.0 * 60.0 / STEP_S).round() as usize;
    let mut staff_s = 0.0;
    let ab0 = s.abandoned();
    let blocked0 = s.blocked_s;
    for (i, &rate) in rates_per_min.iter().enumerate() {
        let n = tills.get(i).copied().unwrap_or(1);
        let mut c = s.controls().clone();
        c.checkout_per_min = rate.max(0.05);
        c.tills = n;
        c.lane2 = n >= 2;
        s.set_controls(c);
        for _ in 0..steps {
            s.step(STEP_S);
            staff_s += STEP_S * f64::from(s.lanes_open());
        }
        let _ = s.take_history();
    }
    let mut waits = s.waits_of_joiners_since(0.0);
    waits.sort_by(f64::total_cmp);
    let n = waits.len();
    let avg = if n == 0 {
        0.0
    } else {
        waits.iter().sum::<f64>() / n as f64
    };
    let p90 = if n == 0 {
        0.0
    } else {
        waits[((n as f64 * 0.9).ceil() as usize).clamp(1, n) - 1]
    };
    let staffed: Vec<_> = s
        .checkout_busy()
        .into_iter()
        .filter(|b| !b.label.starts_with("Self"))
        .collect();
    let open_min: f64 = staffed.iter().map(|b| b.open_min).sum();
    let busy_pct = if open_min > 0.0 {
        staffed.iter().map(|b| b.busy_pct * b.open_min).sum::<f64>() / open_min
    } else {
        0.0
    };
    DayOutcome {
        policy: policy.to_string(),
        staff_min: (staff_s / 60.0).round(),
        avg_wait_s: avg.round(),
        p90_wait_s: p90.round(),
        walkway_blocked_min: ((s.blocked_s - blocked0) / 6.0).round() / 10.0,
        gave_up: s.abandoned() - ab0,
        served: s.waits().len() as u32,
        busy_pct: busy_pct.round(),
    }
}

/// Plan a day and check it against fixed (peak) staffing on the same seeded customers.
pub fn staffing_day(
    space: &Space,
    start_min: u32,
    arrivals_per_15: &[f64],
    target_wait_s: f64,
    seed: u64,
) -> StaffingDay {
    let site = Controls::for_space(space);
    let service_s = site.service_s.max(1.0);
    let max = (space.till_counts().0 as u32).max(1);
    let blocks = plan_blocks(start_min, arrivals_per_15, service_s, max, target_wait_s);
    // checkout venues keep their wording; gates, counters, kiosks and tills get their own noun
    let word = |t: &str| crate::layout::SimLayout::try_for_space(space).map_or_else(|_| t.to_string(), |l| l.reword(t));
    let mut changes = changes_of(&blocks);
    for c in &mut changes {
        c.words = word(&c.words);
    }
    let rates: Vec<f64> = arrivals_per_15.iter().map(|a| (a / 15.0).max(0.0)).collect();
    let adaptive: Vec<u32> = blocks.iter().map(|b| b.checkouts).collect();
    let peak = adaptive.iter().copied().max().unwrap_or(1);
    let fixed = vec![peak; adaptive.len()];
    let runs = par_map(&[("fixed", fixed), ("adaptive", adaptive)], |(name, t)| {
        run_day(space, &rates, t, seed, name)
    });
    let (f, a) = (runs[0].clone(), runs[1].clone());
    StaffingDay {
        target_wait_s,
        service_s,
        max_checkouts: max,
        staff_min_saved: (f.staff_min - a.staff_min).max(0.0),
        blocks,
        changes,
        fixed: f,
        adaptive: a,
        seed,
        notes: vec![
            word(
                "Checkouts needed per 15 min from Erlang C (M/G/c), staffed checkouts only; self-checkouts are spare capacity.",
            ),
            word(&format!(
                "A checkout is never planned above {:.0}% busy.",
                MAX_LOAD * 100.0
            )),
            word("A checkout stays open through a dip of 30 minutes or less."),
            word(
                "Both policies run the same seeded customers through the simulated floor; staff walk to and from the checkouts.",
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_demand_never_needs_fewer_checkouts() {
        let mut last = 0;
        for r in [0.5, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0] {
            let (n, _) = checkouts_needed(r, 10.0, 4, 60.0);
            assert!(n >= last, "{r}/min -> {n} after {last}");
            last = n;
        }
        assert_eq!(checkouts_needed(1.0, 10.0, 4, 60.0).0, 1);
        assert!(checkouts_needed(12.0, 10.0, 4, 60.0).0 >= 3);
    }

    #[test]
    fn short_dips_do_not_close_a_checkout() {
        let mut n = vec![4, 3, 4, 5, 6, 5, 6, 5, 5, 5, 4, 4];
        hold_through_dips(&mut n);
        assert_eq!(n, vec![4, 4, 4, 5, 6, 6, 6, 5, 5, 5, 4, 4]);
    }

    #[test]
    fn changes_name_opens_and_closes() {
        let b = plan_blocks(12 * 60, &[30.0, 30.0, 120.0, 150.0, 45.0], 10.0, 3, 60.0);
        let c = changes_of(&b);
        assert!(c.iter().any(|x| x.to > x.from && x.words.starts_with("Open")), "{c:?}");
        assert!(c.iter().any(|x| x.to < x.from && x.words.starts_with("Close")), "{c:?}");
        assert_eq!(b[0].start, "12:00");
        assert_eq!(b[2].start, "12:30");
    }

    #[test]
    fn adaptive_staffing_saves_cashier_time_without_long_waits() {
        // a quiet hour, a 30-minute rush, a quiet hour: 2 h on the concourse
        let space = Space::demo_concourse();
        let arrivals: Vec<f64> = [20.0, 20.0, 25.0, 25.0, 130.0, 130.0, 25.0, 20.0].to_vec();
        let d = staffing_day(&space, 11 * 60, &arrivals, 60.0, 3);
        assert!(
            d.adaptive.staff_min < d.fixed.staff_min,
            "{:?} vs {:?}",
            d.adaptive,
            d.fixed
        );
        assert!(d.staff_min_saved > 0.0);
        assert!(d.adaptive.busy_pct > d.fixed.busy_pct, "adaptive keeps cashiers busier");
        // waits stay reasonable with the plan (simulated, not only the formula)
        assert!(d.adaptive.avg_wait_s < 120.0, "{:?}", d.adaptive);
        // same inputs, same numbers
        let again = staffing_day(&space, 11 * 60, &arrivals, 60.0, 3);
        assert_eq!(d, again);
    }
}
