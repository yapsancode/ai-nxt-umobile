//! Queueing-theory sanity check for the till model. The staffed tills of a site are M/G/c servers
//! (Poisson arrivals, gamma service with CV 0.5, one shared pool): this module computes the Erlang C
//! waiting time, scales it to general service times (Allen-Cunneen: x (1 + CV^2) / 2) and runs the
//! simulator with only the tills switched on, so the two can be set side by side.

use crate::engine::{Controls, DT, Sim};
use crate::layout::SimLayout;
use space::Space;

/// Squared coefficient of variation of the till's service time (gamma, shape 4: CV = 0.5).
pub const SERVICE_CV2: f64 = 0.25;

#[derive(Clone, Debug)]
pub struct ErlangC {
    pub servers: u32,
    pub arrivals_per_min: f64,
    pub service_s: f64,
    /// Utilisation per server.
    pub rho: f64,
    /// Probability an arrival has to wait (M/M/c).
    pub p_wait: f64,
    /// Mean wait in line, M/M/c.
    pub wq_mmc_s: f64,
    /// Mean wait in line with gamma (CV 0.5) service: Allen-Cunneen.
    pub wq_mgc_s: f64,
}

/// Erlang C for `servers` tills fed by one line. At utilisation >= 1 nothing drains: `rho >= 1`
/// and the waits are infinite.
pub fn erlang_c(servers: u32, arrivals_per_min: f64, service_s: f64) -> ErlangC {
    let c = servers as f64;
    let mu = 60.0 / service_s; // per min per till
    let a = arrivals_per_min / mu; // offered load
    let rho = a / c;
    if rho >= 1.0 {
        return ErlangC {
            servers,
            arrivals_per_min,
            service_s,
            rho,
            p_wait: 1.0,
            wq_mmc_s: f64::INFINITY,
            wq_mgc_s: f64::INFINITY,
        };
    }
    // sum_{k<c} a^k/k!  and the c-th term, built iteratively
    let (mut term, mut sum) = (1.0, 0.0);
    for k in 0..servers {
        sum += term;
        term *= a / (k as f64 + 1.0);
    }
    let top = term * c / (c - a);
    let p_wait = top / (sum + top);
    let wq_min = p_wait / (c * mu - arrivals_per_min);
    ErlangC {
        servers,
        arrivals_per_min,
        service_s,
        rho,
        p_wait,
        wq_mmc_s: wq_min * 60.0,
        wq_mgc_s: wq_min * 60.0 * (1.0 + SERVICE_CV2) / 2.0,
    }
}

#[derive(Clone, Debug)]
pub struct MgcRun {
    pub served: usize,
    /// Mean time from joining to being called (s), people who joined after the warm-up.
    pub mean_wait_s: f64,
    /// Share of till-time spent serving.
    pub utilisation: f64,
}

/// Run only the staffed tills of `space` (no browsers, no self-checkouts, nobody walks out) at
/// `arrivals_per_min` for `minutes`, ignoring the first `warmup_min`.
pub fn simulate_tills(
    space: &Space,
    tills: u32,
    arrivals_per_min: f64,
    minutes: f64,
    warmup_min: f64,
    seed: u64,
) -> MgcRun {
    let mut layout = SimLayout::for_space(space);
    layout.browse_per_min = 0.0;
    layout.initial_browsers = 0;
    layout.self_share = 0.0;
    layout.abandon_fixed = Some(usize::MAX);
    let controls = Controls {
        seed,
        checkout_per_min: arrivals_per_min,
        passers_per_min: 0.0,
        tills,
        lane2: tills >= 2,
        // one pool: the next free till calls the head, which is what Erlang C assumes
        single_line: layout.single_line,
        ..Controls::for_space(space)
    };
    let mut s = Sim::with_layout(space.clone(), controls, layout);
    s.heat_enabled = false;
    // staff the tills at once so the run starts with all of them serving
    for i in 1..tills as usize {
        s.open_lane_now(i);
    }
    let steps = (minutes * 60.0 / DT) as usize;
    for _ in 0..steps {
        s.step(DT * 2.0);
    }
    let t0 = warmup_min * 60.0;
    let waits = s.waits_of_joiners_since(t0);
    let served = s.waits().len();
    let busy = s.busy_s();
    MgcRun {
        served,
        mean_wait_s: if waits.is_empty() {
            0.0
        } else {
            waits.iter().sum::<f64>() / waits.len() as f64
        },
        utilisation: busy / (tills as f64 * s.t()),
    }
}

/// Simulated waiting time in line at `arrivals_per_min`, with the walk from the shop floor to the
/// queue taken off (measured on a nearly empty floor).
pub fn simulated_wq_s(space: &Space, tills: u32, arrivals_per_min: f64, minutes: f64, seed: u64) -> (f64, MgcRun) {
    let idle = simulate_tills(space, tills, 0.4, 30.0, 3.0, seed);
    let run = simulate_tills(space, tills, arrivals_per_min, minutes, 10.0, seed);
    ((run.mean_wait_s - idle.mean_wait_s).max(0.0), run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erlang_c_matches_textbook_values() {
        // c = 1 reduces to M/M/1: P(wait) = rho, Wq = rho / (mu - lambda)
        let e = erlang_c(1, 4.5, 10.0);
        assert!((e.p_wait - 0.75).abs() < 1e-9);
        assert!((e.wq_mmc_s - 0.75 / (6.0 - 4.5) * 60.0).abs() < 1e-9);
        // c = 3, offered load 2.4 (rho 0.8): P(wait) 0.647, Wq(M/M/3) 48.5 s
        let e = erlang_c(3, 3.2, 45.0);
        assert!((e.p_wait - 0.647).abs() < 0.001, "{e:?}");
        assert!((e.wq_mmc_s - 48.5).abs() < 0.5, "{e:?}");
        assert!((e.wq_mgc_s - 48.5 * 0.625).abs() < 0.5);
        assert!(erlang_c(3, 4.0, 45.0).wq_mgc_s.is_infinite(), "rho = 1: nothing drains");
    }

    #[test]
    fn supermarket_tills_follow_the_m_g_c_curve() {
        let space = Space::demo_supermarket();
        let mut theory = vec![];
        let mut sim = vec![];
        for lambda in [2.0, 3.4] {
            theory.push(erlang_c(3, lambda, 45.0));
            let (wq, run) = simulated_wq_s(&space, 3, lambda, 150.0, 7);
            let rho = theory.last().unwrap().rho;
            assert!(
                (run.utilisation - rho).abs() < 0.07,
                "utilisation {:.2} vs rho {rho:.2}",
                run.utilisation
            );
            sim.push(wq);
        }
        // the waiting time rises with load, by roughly the amount Erlang C predicts
        let (dt, ds) = (theory[1].wq_mgc_s - theory[0].wq_mgc_s, sim[1] - sim[0]);
        assert!(ds > 0.0, "waits {sim:?}");
        assert!(
            (0.4 * dt..=1.8 * dt).contains(&ds),
            "theory +{dt:.0} s, simulation +{ds:.0} s ({sim:?})"
        );
    }
}
