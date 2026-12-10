//! "How many customers can I handle?": the highest steady rate at which the line stays off the
//! walkway, for the floor as it is set up now (open lanes, seconds per customer, line layout, people
//! walking past). Every probe is one panel run (`simulate_with`, the same machinery as `advise` and
//! Simulate) that starts from an EMPTY floor of this site, so the answer is about the set-up and not
//! about this minute's backlog.

use super::*;

/// The probes run this long (simulated minutes).
pub const CAPACITY_MINUTES: f64 = 15.0;
/// The walkway counts as clear when it is blocked for less than this many minutes (summaries are
/// rounded to 0.1 min, so this means "not at all").
const CLEAR_BLOCKED_MIN: f64 = 0.05;

/// What opening one more staffed lane buys.
#[derive(Clone, Debug)]
pub struct OneMore {
    pub id: String,
    /// The lane's label ("Checkout 2").
    pub label: String,
    pub lanes_open: u32,
    pub service_per_min: f64,
    pub people_in_line: u32,
    pub safe_per_min: u32,
}

#[derive(Clone, Debug)]
pub struct Capacity {
    pub minutes: f64,
    /// The venue's word for a lane: checkout, counter, gate, till.
    pub noun: String,
    pub lanes_open: u32,
    /// People one line holds before it reaches the walkway (`Sim::line_limit`).
    pub people_in_line: u32,
    /// What the open lanes can serve (`Sim::nominal_capacity_per_min`).
    pub service_per_min: f64,
    /// The highest whole customers a minute at which the walkway stays clear and the line fits
    /// (0 = even one a minute is too many for this set-up).
    pub safe_per_min: u32,
    pub one_more: Option<OneMore>,
    /// The arrivals per minute the live floor has now.
    pub now_per_min: f64,
    pub seed: u64,
    /// Panel runs made to find the answer.
    pub runs: u32,
}

/// An empty floor of the live floor's site with the live set-up (and one more lane when asked).
fn empty_floor(live: &Sim, extra_lane: Option<&str>) -> Result<Sim, String> {
    let mut c = live.controls().clone();
    if let Some(id) = extra_lane {
        let patch = CheckoutPatch {
            id: id.to_string(),
            open: Some(true),
            service_s: None,
        };
        c = live.apply_patches(c, &[patch])?;
    }
    c.paused = false;
    let mut s = Sim::new(live.space.clone(), c);
    s.heat_enabled = false;
    let _ = s.take_history();
    Ok(s)
}

/// Staffed lanes open on `s` (their indexes).
fn open_staffed(s: &Sim) -> Vec<usize> {
    s.checkout_states()
        .iter()
        .take(s.layout.n_staffed)
        .enumerate()
        .filter(|(_, c)| c.kind.is_staffed() && c.open)
        .map(|(i, _)| i)
        .collect()
}

/// How many people the lines hold in all before one reaches the walkway.
fn total_fit(s: &Sim, per_line: u32, open: usize) -> u32 {
    let lines = if s.single_line() { 1 } else { open.max(1) } + usize::from(s.layout.kinds.len() > s.layout.n_staffed);
    per_line * lines as u32
}

fn probe(empty: &Sim, minutes: f64, per_min: f64) -> PlanSummary {
    let passers = empty.controls().passers_per_min;
    let spec = Spec {
        situation: Situation::Normal,
        scale: 1.0,
        minutes,
        base_checkout: per_min,
        base_passers: passers,
        site_checkout: 1.0,
        site_passers: 1.0,
        panel: Some(Panel {
            customers: per_min,
            passers,
            events: vec![],
        }),
        with_space_use: false,
        faults: vec![],
    };
    simulate_with(empty, &spec, WhatIfId::DoNothing, None, &[], None)
        .0
        .summary
}

/// One probe for tests and callers: the live set-up (plus one more lane when `one_more`), an empty
/// floor, `per_min` customers a minute for `minutes`. `Err` when there is no lane left to open.
pub fn capacity_run(live: &Sim, per_min: f64, minutes: f64, one_more: bool) -> Result<PlanSummary, String> {
    let id = if one_more { Some(next_lane(live)?.0) } else { None };
    Ok(probe(
        &empty_floor(live, id.as_deref())?,
        minutes.clamp(5.0, 30.0),
        per_min,
    ))
}

/// The lowest-numbered closed staffed lane: (id, label).
fn next_lane(live: &Sim) -> Result<(String, String), String> {
    live.checkout_states()
        .into_iter()
        .take(live.layout.n_staffed)
        .find(|c| c.kind.is_staffed() && !c.open)
        .map(|c| (c.id, c.label))
        .ok_or_else(|| "every lane is already open".to_string())
}

/// What one set-up can take: (people in a line, service per minute, safe per minute, runs made).
fn measure(empty: &Sim, minutes: f64) -> (u32, f64, u32, u32) {
    let open = open_staffed(empty);
    let mode = empty.line_mode();
    let per_line = empty.line_limit(mode, &open);
    let fit = total_fit(empty, per_line, open.len());
    let service = empty.nominal_capacity_per_min();
    let top = ((service * 3.0).ceil() as u32).clamp(1, 60);
    let mut runs = 0;
    let mut ok = |r: u32| {
        runs += 1;
        let s = probe(empty, minutes, f64::from(r));
        s.blocked_min < CLEAR_BLOCKED_MIN && s.peak_queue <= fit
    };
    // the largest whole rate that is fine; every probe uses the live floor's own seed
    let safe = if !ok(1) {
        0
    } else if ok(top) {
        top
    } else {
        let (mut lo, mut hi) = (1, top);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if ok(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    };
    (per_line, service, safe, runs)
}

/// The capacity of the live floor's set-up, and of the same set-up with one more staffed lane.
/// Nothing on `live` changes; the two searches run side by side.
pub fn capacity(live: &Sim, minutes: f64) -> Result<Capacity, String> {
    let minutes = minutes.clamp(5.0, 30.0);
    let extra = next_lane(live).ok();
    let now_floor = empty_floor(live, None)?;
    let more_floor = match &extra {
        Some((id, _)) => Some(empty_floor(live, Some(id))?),
        None => None,
    };
    let floors: Vec<&Sim> = std::iter::once(&now_floor).chain(more_floor.as_ref()).collect();
    let mut m = par_map(&floors, |f| measure(f, minutes));
    let (people_in_line, service_per_min, safe_per_min, mut runs) = m.remove(0);
    let one_more = match (m.pop(), extra, more_floor) {
        (Some((per_line, service, safe, n)), Some((id, label)), Some(f)) => {
            runs += n;
            Some(OneMore {
                id,
                label,
                lanes_open: open_staffed(&f).len() as u32,
                service_per_min: service,
                people_in_line: per_line,
                safe_per_min: safe,
            })
        }
        _ => None,
    };
    Ok(Capacity {
        minutes,
        noun: live.layout.lane_noun().to_string(),
        lanes_open: open_staffed(&now_floor).len() as u32,
        people_in_line,
        service_per_min,
        safe_per_min,
        one_more,
        now_per_min: live.controls().checkout_per_min,
        seed: live.controls().seed,
        runs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::DT;

    fn concourse(preset_secs: f64) -> Sim {
        let space = Space::demo_concourse();
        let mut s = Sim::new(space.clone(), Controls::for_space(&space));
        s.heat_enabled = false;
        for _ in 0..(preset_secs / DT) as usize {
            s.step(DT);
        }
        s
    }

    #[test]
    fn the_safe_rate_is_found_by_panel_runs_and_the_next_rates_fail() {
        let live = concourse(60.0);
        let c = capacity(&live, CAPACITY_MINUTES).unwrap();
        assert_eq!(c.lanes_open, 1);
        assert_eq!(c.noun, "checkout");
        assert!(c.safe_per_min >= 1, "{c:?}");
        assert!(f64::from(c.safe_per_min) <= c.service_per_min + 2.0, "{c:?}");
        assert!(c.people_in_line >= 1);
        let at = capacity_run(&live, f64::from(c.safe_per_min), CAPACITY_MINUTES, false).unwrap();
        assert!(
            at.blocked_min < 0.05 && at.peak_queue <= c.people_in_line,
            "{at:?} {c:?}"
        );
        let over = capacity_run(&live, f64::from(c.safe_per_min + 3), CAPACITY_MINUTES, false).unwrap();
        assert!(
            over.blocked_min >= 0.05 || over.peak_queue > c.people_in_line,
            "{over:?} {c:?}"
        );
        // the live floor is untouched
        assert_eq!(live.lanes_open(), 1);
    }

    #[test]
    fn one_more_lane_raises_the_safe_rate_and_the_answer_repeats() {
        let live = concourse(0.0);
        let a = capacity(&live, CAPACITY_MINUTES).unwrap();
        let more = a.one_more.as_ref().expect("the concourse has a second lane");
        assert_eq!(more.label, "Checkout 2");
        assert_eq!(more.lanes_open, 2);
        assert!(more.safe_per_min > a.safe_per_min, "{a:?}");
        let b = capacity(&live, CAPACITY_MINUTES).unwrap();
        assert_eq!(
            (a.safe_per_min, a.people_in_line, a.runs),
            (b.safe_per_min, b.people_in_line, b.runs)
        );
        assert_eq!(a.one_more.unwrap().safe_per_min, b.one_more.unwrap().safe_per_min);
        // the live crowd does not matter: only the set-up does
        let busy = {
            let mut s = concourse(0.0);
            s.apply_preset(crate::engine::Preset::Spot);
            for _ in 0..(150.0 / DT) as usize {
                s.step(DT);
            }
            s
        };
        let d = capacity(&busy, CAPACITY_MINUTES).unwrap();
        assert!(d.safe_per_min >= 1 && d.now_per_min > 0.0);
    }

    #[test]
    fn no_more_lane_to_open_means_no_one_more_answer() {
        let space = Space::demo_concourse();
        let c = Controls {
            tills: 2,
            lane2: true,
            ..Controls::for_space(&space)
        };
        let mut live = Sim::new(space, c);
        live.heat_enabled = false;
        let a = capacity(&live, CAPACITY_MINUTES).unwrap();
        assert_eq!(a.lanes_open, 2);
        assert!(a.one_more.is_none());
        assert!(capacity_run(&live, 5.0, CAPACITY_MINUTES, true).is_err());
    }

    #[test]
    fn another_venue_uses_its_own_word() {
        let space = Space::by_id("event-entry").unwrap();
        let live = Sim::new(space.clone(), Controls::for_space(&space));
        let a = capacity(&live, 10.0).unwrap();
        assert_eq!(a.noun, "gate");
    }
}
