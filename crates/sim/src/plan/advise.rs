//! "What should I do now?": search a small grid of control plans (which lanes are open x which line
//! layout) from the live floor, over the next N minutes, on the same customers, and keep the one that
//! leaves the walkway clearest. The runs are the panel runs of `plan_panel` (`simulate_with` with a
//! change at time 0), so a plan chosen here shows the same numbers when Simulate runs it.

use super::*;

/// One lane to open or close.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneChange {
    pub id: String,
    pub label: String,
    /// The wanted state: true = open it.
    pub open: bool,
    /// Staffed lanes open before this change and after it (changes are listed in order).
    pub open_from: u32,
    pub open_to: u32,
}

/// The chosen control plan.
#[derive(Clone, Debug)]
pub struct AdvisedPlan {
    pub lanes: Vec<LaneChange>,
    pub line_from: LineMode,
    pub line: LineMode,
    /// People one line holds before it reaches the walkway, with these lanes and this layout.
    pub line_limit: u32,
    pub summary: PlanSummary,
    /// Staffed lanes open after the plan.
    pub staff_after: u32,
    /// The same lane changes as a plan request's `checkouts` (all at time 0).
    pub checkouts: Vec<CheckoutPlan>,
}

#[derive(Clone, Debug)]
pub struct Advice {
    pub minutes: f64,
    pub clock: String,
    /// The venue's word for a lane: checkout, counter, gate, till.
    pub noun: String,
    pub staff_before: u32,
    pub baseline: PlanSummary,
    /// `None`: nothing beats doing nothing.
    pub plan: Option<AdvisedPlan>,
    /// How many control plans were simulated against doing nothing.
    pub tried: u32,
    /// The line layout the floor has now.
    pub line_now: LineMode,
    /// What one line holds now before the walkway.
    pub line_limit_now: u32,
    pub has_barriers: bool,
}

struct Cand {
    lanes: Vec<(usize, bool)>,
    line: LineMode,
    timed: Timed,
    staff_after: u32,
    changes: u32,
    limit: u32,
}

fn staffed_open(states: &[CheckoutState]) -> Vec<bool> {
    states.iter().map(|c| c.kind.is_staffed() && c.open).collect()
}

/// The lane-change sets to try: none, close the quietest, open the next one or two closed lanes.
fn lane_sets(start: &Sim) -> Vec<Vec<(usize, bool)>> {
    let states = start.checkout_states();
    let open = staffed_open(&states);
    let n = start.layout.n_staffed;
    let closed: Vec<usize> = (0..n).filter(|&i| !open[i]).collect();
    let mut out = vec![vec![]];
    if let Some(i) = start.quietest_open() {
        out.push(vec![(i, false)]);
    }
    for k in 1..=closed.len().min(2) {
        out.push(closed.iter().take(k).map(|&i| (i, true)).collect());
    }
    out
}

/// Run the grid. `live` is the floor now (a frozen copy of it); nothing is changed on it.
pub fn advise(live: &Sim, minutes: f64) -> Result<Advice, String> {
    let minutes = minutes.clamp(5.0, 30.0);
    let mut start = live.clone();
    let (base_checkout, base_passers) = (start.controls().checkout_per_min, start.controls().passers_per_min);
    let start_state = start_of(&start, base_checkout, base_passers);
    let _ = start.take_history();
    let spec = Spec {
        situation: Situation::Normal,
        scale: 1.0,
        minutes,
        base_checkout,
        base_passers,
        site_checkout: 1.0,
        site_passers: 1.0,
        panel: Some(Panel {
            customers: base_checkout,
            passers: base_passers,
            events: vec![],
        }),
        with_space_use: false,
        faults: vec![],
    };
    let states = start.checkout_states();
    let open_now = staffed_open(&states);
    let staff_before = open_now.iter().filter(|&&o| o).count() as u32;
    let line_now = start.line_mode();
    let open_idx = |open: &[bool]| -> Vec<usize> { (0..open.len()).filter(|&i| open[i]).collect() };

    let mut lines = vec![LineMode::Normal, LineMode::Folded, LineMode::IntoAisle];
    // one shared line: the floor must offer it, and the control panel shows it from 3 staffed lanes
    if start.actions().contains(&WhatIfId::SingleLine) && start.layout.n_staffed >= 3 {
        lines.push(LineMode::Shared);
    }
    let mut cands: Vec<Cand> = vec![];
    for set in lane_sets(&start) {
        for &line in &lines {
            if set.is_empty() && line == line_now {
                continue; // that is doing nothing
            }
            if start.controls_with_line(line).is_err() {
                continue;
            }
            let patches: Vec<CheckoutPatch> = set
                .iter()
                .map(|&(i, open)| CheckoutPatch {
                    id: states[i].id.clone(),
                    open: Some(open),
                    service_s: None,
                })
                .collect();
            if !patches.is_empty() && start.controls_with_patches(&patches).is_err() {
                continue; // never the last lane
            }
            let mut open = open_now.clone();
            for &(i, o) in &set {
                open[i] = o;
            }
            cands.push(Cand {
                staff_after: open.iter().filter(|&&o| o).count() as u32,
                changes: set.len() as u32 + u32::from(line != line_now),
                limit: start.line_limit(line, &open_idx(&open)),
                timed: Timed {
                    at_s: 0.0,
                    patches,
                    line: (line != line_now).then_some(line),
                    moves: vec![],
                },
                lanes: set.clone(),
                line,
            });
        }
    }
    let baseline = simulate_with(&start, &spec, WhatIfId::DoNothing, None, &[], None)
        .0
        .summary;
    let results: Vec<PlanSummary> = par_map(&cands, |c| {
        simulate_with(
            &start,
            &spec,
            WhatIfId::DoNothing,
            None,
            std::slice::from_ref(&c.timed),
            None,
        )
        .0
        .summary
    });
    let tried = cands.len() as u32;

    // eligible: never worse than doing nothing on the walkway, and no real harm elsewhere
    let eligible = |s: &PlanSummary| {
        s.blocked_min <= baseline.blocked_min + 1e-9
            && s.avg_wait_s <= baseline.avg_wait_s + 15.0
            && s.gave_up <= baseline.gave_up
            && (s.worst_entrance < Level::Crowded || s.worst_entrance <= baseline.worst_entrance)
    };
    // clearest walkway, then fewest staff, then fewest changes from now
    let best = cands
        .iter()
        .zip(&results)
        .filter(|(_, s)| eligible(s))
        .min_by(|(a, sa), (b, sb)| {
            sa.blocked_min
                .total_cmp(&sb.blocked_min)
                .then(a.staff_after.cmp(&b.staff_after))
                .then(a.changes.cmp(&b.changes))
        });
    let best = best.filter(|(c, s)| baseline.blocked_min - s.blocked_min >= 0.05 || c.staff_after < staff_before);
    // A floor too full to clear in this time: no plan clears the walkway sooner, so take the one that
    // shortens the wait most (if it shortens it by a quarter of a minute or more).
    let best = best.or_else(|| {
        if baseline.blocked_min < 0.05 {
            return None;
        }
        cands
            .iter()
            .zip(&results)
            .filter(|(_, s)| eligible(s) && baseline.avg_wait_s - s.avg_wait_s >= 15.0)
            .min_by(|(a, sa), (b, sb)| {
                sa.avg_wait_s
                    .total_cmp(&sb.avg_wait_s)
                    .then(a.staff_after.cmp(&b.staff_after))
                    .then(a.changes.cmp(&b.changes))
            })
    });
    let plan = best.map(|(c, s)| {
        let mut open_count = staff_before;
        let mut lanes = vec![];
        let mut checkouts = vec![];
        for &(i, open) in &c.lanes {
            let from = open_count;
            open_count = if open { open_count + 1 } else { open_count - 1 };
            lanes.push(LaneChange {
                id: states[i].id.clone(),
                label: states[i].label.clone(),
                open,
                open_from: from,
                open_to: open_count,
            });
            checkouts.push(CheckoutPlan {
                id: states[i].id.clone(),
                open,
                service_s: None,
                at_s: Some(0.0),
            });
        }
        AdvisedPlan {
            lanes,
            line_from: line_now,
            line: c.line,
            line_limit: c.limit,
            summary: s.clone(),
            staff_after: c.staff_after,
            checkouts,
        }
    });
    Ok(Advice {
        minutes,
        clock: start_state.clock,
        noun: start.layout.lane_noun().to_string(),
        staff_before,
        baseline,
        plan,
        tried,
        line_now,
        line_limit_now: start.line_limit(line_now, &open_idx(&open_now)),
        has_barriers: start.has_barriers(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{DT, Preset};

    /// The concourse with a queue forming (the demo's "spot a queue" preset), one lane open.
    pub(crate) fn busy_floor() -> Sim {
        let mut s = Sim::new(Space::demo_concourse(), Controls::for_space(&Space::demo_concourse()));
        s.apply_preset(Preset::Spot);
        s.heat_enabled = false;
        for _ in 0..(150.0 / DT) as usize {
            s.step(DT);
        }
        s
    }

    pub(crate) fn quiet_floor() -> Sim {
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
        for _ in 0..(540.0 / DT) as usize {
            s.step(DT);
        }
        s
    }

    fn panel_req(plan: &AdvisedPlan, minutes: f64) -> PlanRequest {
        PlanRequest {
            from: From::Live,
            situation: Situation::AsNow,
            minutes,
            checkouts: Some(plan.checkouts.clone()),
            line: Some(plan.line),
            line_at_s: Some(0.0),
            ..PlanRequest::default()
        }
    }

    #[test]
    fn a_busy_floor_gets_a_plan_that_beats_doing_nothing_and_matches_a_direct_plan_run() {
        let live = busy_floor();
        let a = advise(&live, 15.0).unwrap();
        let p = a.plan.as_ref().expect("a plan for a busy floor");
        assert!(
            p.summary.blocked_min < a.baseline.blocked_min,
            "{:?} vs {:?}",
            p.summary,
            a.baseline
        );
        assert!(a.tried >= 4, "{}", a.tried);
        // the same numbers as a direct panel plan run from the same floor
        let r = try_plan(&live.space, Some(&live), &panel_req(p, 15.0)).unwrap();
        assert_eq!(r.suggested.summary.blocked_min, p.summary.blocked_min);
        assert_eq!(r.suggested.summary.avg_wait_s, p.summary.avg_wait_s);
        assert_eq!(r.suggested.summary.peak_queue, p.summary.peak_queue);
        assert_eq!(r.baseline.summary.blocked_min, a.baseline.blocked_min);
        assert_eq!(r.baseline.summary.avg_wait_s, a.baseline.avg_wait_s);
        assert_eq!(r.baseline.summary.peak_queue, a.baseline.peak_queue);
        // same floor, same answer
        let b = advise(&live, 15.0).unwrap();
        assert_eq!(b.plan.unwrap().summary.blocked_min, p.summary.blocked_min);
    }

    /// A floor left to fill for a long time: nothing clears the walkway within 15 minutes. The advice
    /// is then either "nothing", or a plan that shortens the wait without blocking the walkway more.
    #[test]
    fn an_overfull_floor_gets_a_wait_shortening_plan_or_nothing() {
        let mut s = busy_floor();
        for _ in 0..(1500.0 / DT) as usize {
            s.step(DT);
        }
        let a = advise(&s, 15.0).unwrap();
        if let Some(p) = &a.plan {
            assert!(p.summary.blocked_min <= a.baseline.blocked_min + 1e-9);
            let clearer = a.baseline.blocked_min - p.summary.blocked_min >= 0.05;
            let shorter = a.baseline.avg_wait_s - p.summary.avg_wait_s >= 15.0;
            assert!(
                clearer || shorter,
                "a plan must clear the walkway sooner or shorten the wait"
            );
            assert!(p.summary.gave_up <= a.baseline.gave_up);
        }
        // deterministic: the same floor gives the same advice
        let b = advise(&s, 15.0).unwrap();
        assert_eq!(a.plan.is_some(), b.plan.is_some());
        assert_eq!(a.baseline.avg_wait_s, b.baseline.avg_wait_s);
    }

    #[test]
    fn the_chosen_plan_is_never_worse_than_any_single_move() {
        let live = busy_floor();
        let a = advise(&live, 15.0).unwrap();
        let p = a.plan.as_ref().unwrap();
        let single = |checkouts: Option<Vec<CheckoutPlan>>, line: LineMode| {
            let req = PlanRequest {
                from: From::Live,
                situation: Situation::AsNow,
                minutes: 15.0,
                checkouts,
                line: Some(line),
                line_at_s: Some(0.0),
                ..PlanRequest::default()
            };
            try_plan(&live.space, Some(&live), &req).unwrap().suggested.summary
        };
        let open2 = vec![CheckoutPlan {
            id: live.checkout_states()[1].id.clone(),
            open: true,
            service_s: None,
            at_s: Some(0.0),
        }];
        let now = live.line_mode();
        let mut singles = vec![single(Some(open2), now)];
        for m in [LineMode::Folded, LineMode::IntoAisle] {
            singles.push(single(None, m));
        }
        assert!(p.summary.blocked_min <= a.baseline.blocked_min);
        // a single move that makes many more customers give up and leave is not a fair rival: the
        // search never picks such a plan either (reroute does that on this floor)
        for s in singles.into_iter().filter(|s| s.gave_up <= a.baseline.gave_up) {
            assert!(
                p.summary.blocked_min <= s.blocked_min + 1e-9,
                "plan {} vs single {}",
                p.summary.blocked_min,
                s.blocked_min
            );
        }
    }

    #[test]
    fn the_line_limit_is_the_layouts_own_queue_capacity() {
        let live = busy_floor();
        let a = advise(&live, 15.0).unwrap();
        let p = a.plan.as_ref().unwrap();
        let l = &live.layout;
        let (b, r) = match p.line {
            LineMode::Folded => (crate::layout::Barrier::Folded, false),
            LineMode::IntoAisle => (crate::layout::Barrier::Straight, true),
            _ => (live.default_barrier(), false),
        };
        let open: Vec<usize> = (0..l.n_staffed)
            .filter(|&i| {
                let was = live.checkout_states()[i].open;
                p.lanes
                    .iter()
                    .find(|c| c.id == live.checkout_states()[i].id)
                    .map_or(was, |c| c.open)
            })
            .collect();
        let want = open
            .iter()
            .map(|&i| l.slots_before_passage(&l.slots(i, b, r)))
            .min()
            .unwrap()
            .max(1) as u32;
        assert_eq!(p.line_limit, want);
        assert!(p.line_limit >= 1 && p.line_limit < 200);
    }

    #[test]
    fn a_calm_floor_closes_one_lane_but_never_the_last() {
        let live = quiet_floor();
        assert_eq!(live.lanes_open(), 2);
        let a = advise(&live, 15.0).unwrap();
        let p = a.plan.as_ref().expect("quiet floor: close a lane");
        assert_eq!(p.lanes.len(), 1);
        assert!(!p.lanes[0].open);
        assert_eq!((a.staff_before, p.staff_after), (2, 1));
        assert!(p.summary.blocked_min <= a.baseline.blocked_min);
        // with one lane open, closing is never offered
        let mut one = Sim::new(
            Space::demo_concourse(),
            Controls {
                checkout_per_min: 2.0,
                seed: 7,
                ..Controls::for_space(&Space::demo_concourse())
            },
        );
        one.heat_enabled = false;
        for _ in 0..(540.0 / DT) as usize {
            one.step(DT);
        }
        let a = advise(&one, 15.0).unwrap();
        assert!(
            a.plan.as_ref().is_none_or(|p| p.lanes.iter().all(|c| c.open)),
            "{:?}",
            a.plan
        );
    }

    #[test]
    fn unsupported_layouts_are_never_proposed() {
        // the concourse has no shared line (2 lanes, no 3rd): never offered
        for live in [busy_floor(), quiet_floor()] {
            let a = advise(&live, 15.0).unwrap();
            if let Some(p) = &a.plan {
                assert_ne!(p.line, LineMode::Shared);
            }
        }
        // a floor that offers one shared line (3+ staffed lanes) may be proposed it, others not
        let space = Space::by_id("mall-supermarket").unwrap();
        let mut s = Sim::new(space.clone(), Controls::for_space(&space));
        s.heat_enabled = false;
        for _ in 0..(120.0 / DT) as usize {
            s.step(DT);
        }
        let ok_shared = s.actions().contains(&WhatIfId::SingleLine) && s.layout.n_staffed >= 3;
        let a = advise(&s, 10.0).unwrap();
        if let Some(p) = &a.plan {
            assert!(p.line != LineMode::Shared || ok_shared);
        }
    }

    #[test]
    fn another_venue_words_its_lanes() {
        let space = Space::by_id("event-entry").unwrap();
        let mut s = Sim::new(space.clone(), Controls::for_space(&space));
        s.heat_enabled = false;
        let a = advise(&s, 5.0).unwrap();
        assert_eq!(a.noun, "gate");
    }
}
