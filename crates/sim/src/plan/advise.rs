//! "What should I do now?": search control plans from the live floor, over the next N minutes, on the
//! same customers, and keep the LIGHTEST plan that clears the walkway. The runs are the panel runs of
//! `plan_panel` (`simulate_with` with a change at time 0), so a plan chosen here shows the same numbers
//! when Simulate runs it.
//!
//! Levers, tried in tiers (a lighter tier that clears the walkway always wins):
//!   1. open or close one or two lanes x the line layout
//!   2. open every lane that can be opened x the line layout
//!   3. hold the line: a customer who sees more than what fits before the walkway is asked to come back
//!   4. cut the line off: nobody joins until the line is down to about half of what fits, then it
//!      reopens (with the hold)
//!
//! If nothing clears within the window the search runs again over the longest window, and if that
//! does not clear either, the plan that gets closest is returned and says so.

use super::*;
use crate::engine::{MIN_OPEN_S, QUIET_HOLD_S, quiet_to_close};

/// The longest window a plan is looked at.
pub const MAX_WINDOW_MIN: f64 = 30.0;
/// The walkway counts as blocked in the do-nothing run from this many minutes (summaries are 0.1 min).
const BLOCKED_MIN: f64 = 0.05;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextKind {
    /// Let new customers join again after a cut-off.
    ReopenLine,
    /// Lift the hold on the line.
    LiftHold,
    /// Close the extra lane and free the cashier.
    CloseLane,
}

/// What to do once the line has cleared, read off the same After run.
#[derive(Clone, Debug, PartialEq)]
pub struct NextStep {
    pub kind: NextKind,
    /// Seconds from the start of the run; `None` = not inside the window.
    pub at_s: Option<f64>,
    /// `HH:MM` for `at_s`.
    pub clock: Option<String>,
    /// The line is back to about this many people (from the quiet-time rule or the reopen level).
    pub line_down_to: u32,
    /// The lane to close (`CloseLane`).
    pub lane: Option<String>,
    /// `CloseLane` only: the arrivals are low enough for one fewer lane (false = the rush has to ease first).
    pub arrivals_ease: bool,
}

/// Closing time is close: when to stop new customers joining (from the live floor's own cut-off).
#[derive(Clone, Debug, PartialEq)]
pub struct ClosingNote {
    pub close: String,
    pub stop_at: String,
    pub minutes_to_close: u32,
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
    /// 1 to 4: the lightest tier that does the job (see the module notes).
    pub tier: u8,
    /// Hold the line at this many people (a customer who sees more does not join).
    pub hold: Option<u32>,
    /// No new joiners until the line (all lines) is down to this many.
    pub cutoff_until: Option<u32>,
    /// People asked to come back later in this run (held or cut off), straight from the run's counter.
    pub asked_back: u32,
    /// Seconds the line stayed closed (cut-off plans).
    pub closed_s: Option<f64>,
    /// The walkway ends the window clear and stays clear (`clears`).
    pub clears: bool,
    /// At most two things to do after it clears.
    pub next: Vec<NextStep>,
}

impl AdvisedPlan {
    /// The line hold / cut-off as a plan request's rule.
    pub fn line_rule(&self) -> Option<LineRule> {
        (self.hold.is_some() || self.cutoff_until.is_some()).then_some(LineRule {
            hold: self.hold,
            cutoff_until: self.cutoff_until,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Advice {
    /// The window the plan was looked at over (15, or 30 when 15 was too short to clear).
    pub minutes: f64,
    pub clock: String,
    /// The venue's word for a lane: checkout, counter, gate, till.
    pub noun: String,
    pub staff_before: u32,
    pub baseline: PlanSummary,
    /// `None`: nothing beats doing nothing.
    pub plan: Option<AdvisedPlan>,
    /// How many control plans were simulated in all.
    pub tried: u32,
    /// The line layout the floor has now.
    pub line_now: LineMode,
    /// What one line holds now before the walkway.
    pub line_limit_now: u32,
    pub has_barriers: bool,
    /// Closing is within the hour: when to stop new customers joining.
    pub closing: Option<ClosingNote>,
}

/// The walkway clears in this run: it is below crowded from `walkway_clear_from_s` to the end of the
/// run (at least 30 s), so no time after that point is crowded or blocked. Never crowded counts (0 s).
pub fn clears(s: &PlanSummary) -> bool {
    s.walkway_clear_from_s.is_some()
}

#[derive(Clone)]
struct Cand {
    lanes: Vec<(usize, bool)>,
    line: LineMode,
    rule: Option<LineRule>,
    tier: u8,
    timed: Timed,
    staff_after: u32,
    changes: u32,
    limit: u32,
    /// People the open lines hold in all before the walkway.
    fit: u32,
}

struct Ctx<'a> {
    start: &'a Sim,
    states: Vec<CheckoutState>,
    open_now: Vec<bool>,
    line_now: LineMode,
    lines: Vec<LineMode>,
}

fn staffed_open(states: &[CheckoutState]) -> Vec<bool> {
    states.iter().map(|c| c.kind.is_staffed() && c.open).collect()
}

fn open_idx(open: &[bool]) -> Vec<usize> {
    (0..open.len()).filter(|&i| open[i]).collect()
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

impl Ctx<'_> {
    fn closed(&self) -> Vec<usize> {
        (0..self.start.layout.n_staffed)
            .filter(|&i| !self.open_now[i])
            .collect()
    }

    /// One candidate; `None` when it is doing nothing or the floor does not allow it.
    fn cand(&self, set: &[(usize, bool)], line: LineMode, tier: u8, hold: bool, cutoff: bool) -> Option<Cand> {
        if set.is_empty() && line == self.line_now && !hold && !cutoff {
            return None; // that is doing nothing
        }
        self.start.controls_with_line(line).ok()?;
        let patches: Vec<CheckoutPatch> = set
            .iter()
            .map(|&(i, open)| CheckoutPatch {
                id: self.states[i].id.clone(),
                open: Some(open),
                service_s: None,
            })
            .collect();
        if !patches.is_empty() && self.start.controls_with_patches(&patches).is_err() {
            return None; // never the last lane
        }
        let mut open = self.open_now.clone();
        for &(i, o) in set {
            open[i] = o;
        }
        let n_open = open.iter().filter(|&&o| o).count();
        let limit = self.start.line_limit(line, &open_idx(&open));
        let lines = if line == LineMode::Shared { 1 } else { n_open.max(1) } as u32;
        let fit = limit * lines;
        let rule = match (hold || cutoff, cutoff) {
            (false, _) => None,
            (true, false) => Some(LineRule {
                hold: Some(limit),
                cutoff_until: None,
            }),
            (true, true) => Some(LineRule {
                hold: Some(limit),
                cutoff_until: Some((fit / 2).max(1)),
            }),
        };
        Some(Cand {
            staff_after: n_open as u32,
            changes: set.len() as u32
                + u32::from(line != self.line_now)
                + u32::from(hold || cutoff)
                + u32::from(cutoff),
            limit,
            fit,
            timed: Timed {
                at_s: 0.0,
                patches,
                line: (line != self.line_now).then_some(line),
                moves: vec![],
                rule,
            },
            lanes: set.to_vec(),
            line,
            rule,
            tier,
        })
    }

    fn tier_cands(&self, tier: u8) -> Vec<Cand> {
        let closed = self.closed();
        let sets: Vec<Vec<(usize, bool)>> = match tier {
            1 => lane_sets(self.start),
            // every lane that can be opened (only when that is more than tier 1 tried)
            2 if closed.len() > 2 => vec![closed.iter().map(|&i| (i, true)).collect()],
            3 | 4 => {
                let mut v: Vec<Vec<(usize, bool)>> = vec![vec![]];
                if let Some(&i) = closed.first() {
                    v.push(vec![(i, true)]);
                }
                if closed.len() > 1 {
                    v.push(closed.iter().map(|&i| (i, true)).collect());
                }
                v
            }
            _ => vec![],
        };
        let mut out = vec![];
        for set in &sets {
            for &line in &self.lines {
                if let Some(c) = self.cand(set, line, tier, tier >= 3, tier == 4) {
                    out.push(c);
                }
            }
        }
        out
    }
}

/// Simulate every candidate on the same customers (the run's per-person map is dropped: it is not needed).
fn run_all(start: &Sim, spec: &Spec, cands: &[Cand]) -> Vec<PlanRun> {
    par_map(cands, |c| {
        let mut r = simulate_with(
            start,
            spec,
            WhatIfId::DoNothing,
            None,
            std::slice::from_ref(&c.timed),
            None,
        )
        .0;
        for s in &mut r.samples {
            s.people = vec![];
        }
        r
    })
}

struct Solved {
    baseline: PlanRun,
    pool: Vec<(Cand, PlanRun)>,
    /// Index into `pool`.
    chosen: Option<usize>,
    tried: u32,
}

/// Never worse than doing nothing on the walkway, and no real harm elsewhere.
fn eligible(s: &PlanSummary, b: &PlanSummary) -> bool {
    s.blocked_min <= b.blocked_min + 1e-9
        && s.avg_wait_s <= b.avg_wait_s + 15.0
        && s.gave_up <= b.gave_up
        && (s.worst_entrance < Level::Crowded || s.worst_entrance <= b.worst_entrance)
}

/// Clearest walkway, then (for a hold or cut-off) the fewest people asked to come back, then fewest
/// staff, then fewest changes from now.
fn rank(a: &(&Cand, &PlanRun), b: &(&Cand, &PlanRun)) -> std::cmp::Ordering {
    a.1.summary
        .blocked_min
        .total_cmp(&b.1.summary.blocked_min)
        .then(a.1.summary.extra.balked.cmp(&b.1.summary.extra.balked))
        .then(a.0.staff_after.cmp(&b.0.staff_after))
        .then(a.0.changes.cmp(&b.0.changes))
}

fn spec_for(minutes: f64, customers: f64, passers: f64) -> Spec {
    Spec {
        situation: Situation::Normal,
        scale: 1.0,
        minutes,
        base_checkout: customers,
        base_passers: passers,
        site_checkout: 1.0,
        site_passers: 1.0,
        panel: Some(Panel {
            customers,
            passers,
            events: vec![],
        }),
        with_space_use: false,
        faults: vec![],
    }
}

fn baseline_run(start: &Sim, spec: &Spec) -> PlanRun {
    let mut r = simulate_with(start, spec, WhatIfId::DoNothing, None, &[], None).0;
    for s in &mut r.samples {
        s.people = vec![];
    }
    r
}

/// The plan that gets closest when nothing clears: the clearest walkway among the plans that do no
/// harm elsewhere, else among those that help at all, else the clearest of all.
fn closest(pool: &[(Cand, PlanRun)], b: &PlanSummary) -> Option<usize> {
    let helps = |r: &PlanRun| b.blocked_min - r.summary.blocked_min >= 0.05;
    let best = |f: &dyn Fn(&PlanRun) -> bool| {
        pool.iter()
            .enumerate()
            .filter(|(_, (_, r))| f(r))
            .min_by(|(_, a), (_, c)| rank(&(&a.0, &a.1), &(&c.0, &c.1)).then(a.0.tier.cmp(&c.0.tier)))
            .map(|(i, _)| i)
    };
    best(&|r| eligible(&r.summary, b) && helps(r))
        .or_else(|| best(&helps))
        .or_else(|| best(&|_| true))
}

fn solve(start: &Sim, ctx: &Ctx, minutes: f64, customers: f64, passers: f64, staff_before: u32) -> Solved {
    let spec = spec_for(minutes, customers, passers);
    let baseline = baseline_run(start, &spec);
    let b = baseline.summary.clone();
    let jammed = b.blocked_min >= BLOCKED_MIN;
    let mut pool: Vec<(Cand, PlanRun)> = vec![];
    let mut chosen = None;
    // the calm floor looks at tier 1 only (close a lane); a jammed one escalates until the walkway clears
    let last_tier = if jammed { 4 } else { 1 };
    for tier in 1..=last_tier {
        let cands = ctx.tier_cands(tier);
        if cands.is_empty() {
            continue;
        }
        let runs = run_all(start, &spec, &cands);
        let from = pool.len();
        pool.extend(cands.into_iter().zip(runs));
        let better = |c: &Cand, r: &PlanRun| {
            let s = &r.summary;
            eligible(s, &b) && (b.blocked_min - s.blocked_min >= 0.05 || c.staff_after < staff_before)
        };
        let best = pool[from..]
            .iter()
            .enumerate()
            .map(|(k, (c, r))| (from + k, c, r))
            .filter(|(_, c, r)| better(c, r) && (!jammed || clears(&r.summary)))
            .min_by(|a, b| rank(&(a.1, a.2), &(b.1, b.2)));
        if let Some((i, _, _)) = best {
            chosen = Some(i);
            break;
        }
    }
    if chosen.is_none() && jammed {
        chosen = closest(&pool, &b);
    }
    let tried = pool.len() as u32;
    Solved {
        baseline,
        pool,
        chosen,
        tried,
    }
}

/// The longest window: run the plans that got closest again over it (and doing nothing), and take the
/// one that clears, else the one that gets closest.
fn solve_longer(start: &Sim, cands: Vec<Cand>, minutes: f64, customers: f64, passers: f64) -> Solved {
    let spec = spec_for(minutes, customers, passers);
    let baseline = baseline_run(start, &spec);
    let b = baseline.summary.clone();
    let runs = run_all(start, &spec, &cands);
    let pool: Vec<(Cand, PlanRun)> = cands.into_iter().zip(runs).collect();
    let clearing = pool
        .iter()
        .enumerate()
        .filter(|(_, (_, r))| eligible(&r.summary, &b) && clears(&r.summary))
        .min_by(|(_, a), (_, c)| rank(&(&a.0, &a.1), &(&c.0, &c.1)).then(a.0.tier.cmp(&c.0.tier)))
        .map(|(i, _)| i);
    let chosen = clearing.or_else(|| closest(&pool, &b));
    let tried = pool.len() as u32;
    Solved {
        baseline,
        pool,
        chosen,
        tried,
    }
}

/// The after-run read for what comes next (at most two steps).
fn next_steps(ctx: &Ctx, c: &Cand, run: &PlanRun, customers: f64, t0: f64) -> Vec<NextStep> {
    let clock = |s: f64| clock_of(t0 + s)[..5].to_string();
    let level = (c.fit / 2).max(1);
    let clear_s = run.summary.walkway_clear_from_s.unwrap_or(0.0);
    let mut release: Vec<NextStep> = vec![];
    if let Some(n) = c.rule.and_then(|r| r.cutoff_until) {
        let at = run.summary.extra.line_reopened_at_s;
        release.push(NextStep {
            kind: NextKind::ReopenLine,
            at_s: at,
            clock: at.map(clock),
            line_down_to: n,
            lane: None,
            arrivals_ease: true,
        });
    }
    let hold_step = c.rule.and_then(|r| r.hold).map(|_| {
        let at = run
            .samples
            .iter()
            .find(|s| s.t >= clear_s && s.queue <= level)
            .map(|s| s.t);
        NextStep {
            kind: NextKind::LiftHold,
            at_s: at,
            clock: at.map(clock),
            line_down_to: level,
            lane: None,
            arrivals_ease: true,
        }
    });
    // the lane the plan opened is the one to close again, by the quiet-time rule read along the run
    let lane_step = c
        .lanes
        .iter()
        .filter(|(_, o)| *o)
        .map(|&(i, _)| i)
        .next_back()
        .map(|i| {
            let mut after = ctx.start.clone();
            if let Ok(ctl) = after.controls_with_patches(&c.timed.patches) {
                after.set_controls(ctl);
            }
            let cap_after = after.planned_capacity_per_min() - 60.0 / after.till_service_s(i).max(1.0);
            let mut since: Option<f64> = None;
            let mut found = None;
            for s in &run.samples {
                let ok = s.t >= MIN_OPEN_S
                    && quiet_to_close(
                        s.lanes_open as usize,
                        s.queue as usize,
                        customers,
                        cap_after,
                        s.walkway_level == Level::Clear,
                    );
                if ok {
                    let from = *since.get_or_insert(s.t);
                    if s.t - from >= QUIET_HOLD_S {
                        found = Some(from);
                        break;
                    }
                } else {
                    since = None;
                }
            }
            NextStep {
                kind: NextKind::CloseLane,
                at_s: found,
                clock: found.map(clock),
                line_down_to: c.staff_after,
                lane: Some(ctx.states[i].label.clone()),
                arrivals_ease: customers <= crate::engine::QUIET_MAX_LOAD * cap_after,
            }
        });
    let mut out = release;
    if c.tier >= 4 {
        // the cut-off reopens first; then the lane (or, with no lane, the hold)
        out.extend(lane_step.or(hold_step));
    } else {
        out.extend(hold_step);
        out.extend(lane_step);
    }
    out.truncate(2);
    out
}

/// Closing time within the hour: when to stop new customers joining, from the floor's own cut-off.
fn closing_note(live: &Sim) -> Option<ClosingNote> {
    let hours = live.hours()?;
    let (_, _, close_s) = hours.secs()?;
    let now = space::parse_clock(&clock_of(live.t()))?;
    let mins = (close_s - now) / 60.0;
    if !(mins > 0.0 && mins <= 60.0) {
        return None;
    }
    let cut = live.cutoff()?;
    let hhmm = |s: f64| format!("{:02}:{:02}", (s / 3600.0) as u32 % 24, (s / 60.0) as u32 % 60);
    Some(ClosingNote {
        close: hhmm(close_s),
        stop_at: cut.close_line_at.chars().take(5).collect(),
        minutes_to_close: mins.round() as u32,
    })
}

/// Run the search. `live` is the floor now (a frozen copy of it); nothing is changed on it.
pub fn advise(live: &Sim, minutes: f64) -> Result<Advice, String> {
    let minutes = minutes.clamp(5.0, MAX_WINDOW_MIN);
    let mut start = live.clone();
    // the line barrier is a live-floor device: a what-if copy runs without its hold
    start.set_gate_hold(None);
    let (customers, passers) = (start.controls().checkout_per_min, start.controls().passers_per_min);
    let start_state = start_of(&start, customers, passers);
    let _ = start.take_history();
    let states = start.checkout_states();
    let open_now = staffed_open(&states);
    let staff_before = open_now.iter().filter(|&&o| o).count() as u32;
    let line_now = start.line_mode();
    let mut lines = vec![LineMode::Normal, LineMode::Folded, LineMode::IntoAisle];
    // one shared line: the floor must offer it, and the control panel shows it from 3 staffed lanes
    if start.actions().contains(&WhatIfId::SingleLine) && start.layout.n_staffed >= 3 {
        lines.push(LineMode::Shared);
    }
    let ctx = Ctx {
        start: &start,
        states: states.clone(),
        open_now: open_now.clone(),
        line_now,
        lines,
    };
    let mut used = minutes;
    let mut sol = solve(&start, &ctx, used, customers, passers, staff_before);
    let jammed = sol.baseline.summary.blocked_min >= BLOCKED_MIN;
    let cleared = |s: &Solved| s.chosen.is_some_and(|i| clears(&s.pool[i].1.summary));
    let mut tried = sol.tried;
    if jammed && !cleared(&sol) && used < MAX_WINDOW_MIN {
        // the window is too short for anything to clear: look again over the longest one
        used = MAX_WINDOW_MIN;
        let mut order: Vec<usize> = (0..sol.pool.len()).collect();
        order.sort_by(|&a, &c| {
            let (x, y) = (&sol.pool[a], &sol.pool[c]);
            rank(&(&x.0, &x.1), &(&y.0, &y.1)).then(x.0.tier.cmp(&y.0.tier))
        });
        let best: Vec<Cand> = order.iter().take(4).map(|&i| sol.pool[i].0.clone()).collect();
        sol = solve_longer(&start, best, used, customers, passers);
        tried += sol.tried;
    }
    let start_balked = live.run_stats().balked;
    let t0 = start.t();
    let plan = sol.chosen.map(|i| {
        let (c, run) = &sol.pool[i];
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
        let s = run.summary.clone();
        AdvisedPlan {
            lanes,
            line_from: line_now,
            line: c.line,
            line_limit: c.limit,
            staff_after: c.staff_after,
            checkouts,
            tier: c.tier,
            hold: c.rule.and_then(|r| r.hold),
            cutoff_until: c.rule.and_then(|r| r.cutoff_until),
            asked_back: s.extra.balked.saturating_sub(start_balked),
            closed_s: s.extra.line_closed_s,
            clears: clears(&s),
            next: if c.lanes.iter().any(|(_, o)| *o) || c.rule.is_some() {
                next_steps(&ctx, c, run, customers, t0)
            } else {
                vec![]
            },
            summary: s,
        }
    });
    let open_for_limit = open_idx(&open_now);
    Ok(Advice {
        minutes: used,
        clock: start_state.clock,
        noun: start.layout.lane_noun().to_string(),
        staff_before,
        baseline: sol.baseline.summary.clone(),
        plan,
        tried,
        line_now,
        line_limit_now: start.line_limit(line_now, &open_for_limit),
        has_barriers: start.has_barriers(),
        closing: closing_note(live),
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

    /// The line barrier holds people on the live floor only. A shut barrier must not leak into the
    /// what-if copies, or every simulated customer would be turned away and the advice would be wrong.
    #[test]
    fn a_shut_barrier_on_the_live_floor_does_not_change_the_advice() {
        let open = busy_floor();
        let mut shut = busy_floor();
        shut.set_gate_hold(Some(0));
        let a = advise(&open, 15.0).unwrap();
        let b = advise(&shut, 15.0).unwrap();
        assert_eq!(a.baseline.avg_wait_s, b.baseline.avg_wait_s);
        assert_eq!(a.baseline.blocked_min, b.baseline.blocked_min);
        assert_eq!(a.plan.is_some(), b.plan.is_some());
        let w0 = crate::whatif::whatif(&open, 120.0, &[1]);
        let w1 = crate::whatif::whatif(&shut, 120.0, &[1]);
        assert_eq!(w0.options[0].blocked_s, w1.options[0].blocked_s);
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

#[cfg(test)]
mod escalation {
    use super::tests::{busy_floor, quiet_floor};
    use super::*;
    use crate::engine::DT;

    /// The busy preset left running (one lane open): the longer, the bigger the backlog.
    fn jam(secs: f64) -> Sim {
        let mut s = busy_floor();
        for _ in 0..(secs / DT) as usize {
            s.step(DT);
        }
        s
    }

    fn ctx_of(start: &Sim) -> Ctx<'_> {
        let states = start.checkout_states();
        Ctx {
            start,
            open_now: staffed_open(&states),
            states,
            line_now: start.line_mode(),
            lines: vec![LineMode::Normal, LineMode::Folded, LineMode::IntoAisle],
        }
    }

    fn request_of(p: &AdvisedPlan, minutes: f64) -> PlanRequest {
        PlanRequest {
            from: From::Live,
            situation: Situation::AsNow,
            minutes,
            checkouts: Some(p.checkouts.clone()),
            line: Some(p.line),
            line_at_s: Some(0.0),
            line_rule: p.line_rule(),
            line_rule_at_s: Some(0.0),
            ..PlanRequest::default()
        }
    }

    #[test]
    fn a_jammed_floor_always_gets_a_plan_that_clears_the_walkway() {
        for secs in [0.0, 600.0, 1500.0, 3000.0] {
            let live = jam(secs);
            let a = advise(&live, 15.0).unwrap();
            assert!(a.baseline.blocked_min >= 0.05, "{secs}: not jammed");
            let p = a.plan.as_ref().unwrap_or_else(|| panic!("{secs}: no plan"));
            assert!(p.clears && clears(&p.summary), "{secs}: {:?}", p.summary);
            assert!(p.summary.blocked_min < a.baseline.blocked_min, "{secs}");
            assert!((1..=4).contains(&p.tier) && a.tried >= 5);
            // a run that clears has no crowded or blocked time after the clear point
            let r = try_plan(&live.space, Some(&live), &request_of(p, a.minutes)).unwrap();
            let from = r.suggested.summary.walkway_clear_from_s.expect("clears");
            assert!(
                r.suggested
                    .samples
                    .iter()
                    .filter(|s| s.t > from + 2.0)
                    .all(|s| s.walkway_level < Level::Crowded),
                "{secs}: crowded after the clear point {from}"
            );
        }
    }

    #[test]
    fn the_lightest_tier_that_clears_is_the_one_chosen() {
        for secs in [0.0, 600.0, 1500.0] {
            let live = jam(secs);
            let a = advise(&live, 15.0).unwrap();
            let p = a.plan.as_ref().unwrap();
            let ctx = ctx_of(&live);
            let spec = spec_for(
                a.minutes,
                live.controls().checkout_per_min,
                live.controls().passers_per_min,
            );
            let base = baseline_run(&live, &spec).summary;
            for tier in 1..p.tier {
                let cands = ctx.tier_cands(tier);
                for (c, r) in cands.iter().zip(run_all(&live, &spec, &cands)) {
                    let s = &r.summary;
                    let fine = eligible(s, &base) && clears(s) && base.blocked_min - s.blocked_min >= 0.05;
                    assert!(
                        !fine,
                        "{secs}: tier {tier} already clears ({:?}) but tier {} was chosen",
                        c.rule, p.tier
                    );
                }
            }
            if p.tier <= 2 {
                assert!(
                    p.hold.is_none() && p.cutoff_until.is_none() && p.asked_back == 0,
                    "{secs}"
                );
            }
        }
        // a floor tier 1 clears never gets a hold
        let a = advise(&jam(0.0), 15.0).unwrap();
        assert_eq!(a.plan.unwrap().tier, 1);
        // the big backlog needs more than lanes and layout
        let a = advise(&jam(1500.0), 15.0).unwrap();
        assert!(a.plan.unwrap().tier >= 3);
    }

    #[test]
    fn a_hold_keeps_the_line_short_and_counts_the_people_asked_back() {
        let live = jam(1500.0);
        let a = advise(&live, 15.0).unwrap();
        let p = a.plan.as_ref().unwrap();
        let hold = p.hold.expect("this backlog needs a hold");
        assert!(p.asked_back > 0);
        let r = try_plan(&live.space, Some(&live), &request_of(p, a.minutes)).unwrap();
        let s = &r.suggested.summary;
        // the people asked to come back are the run's own balked count
        assert_eq!(p.asked_back, s.extra.balked - live.run_stats().balked);
        assert_eq!(p.summary.extra.balked, s.extra.balked);
        // once the line is down to the hold it never goes far above it (people already walking to it may join)
        let lines = if p.line == LineMode::Shared { 1 } else { p.staff_after };
        let ceiling = hold * lines + 3;
        let first_ok = r.suggested.samples.iter().position(|x| x.queue <= ceiling).unwrap();
        assert!(
            r.suggested.samples[first_ok..].iter().all(|x| x.queue <= ceiling),
            "peak above {ceiling}"
        );
        // and the same plan replays to the same numbers
        let again = try_plan(&live.space, Some(&live), &request_of(p, a.minutes)).unwrap();
        assert_eq!(s.blocked_min, again.suggested.summary.blocked_min);
        assert_eq!(s.extra.balked, again.suggested.summary.extra.balked);
        // doing nothing never has the hold
        assert_eq!(r.baseline.summary.extra.balked, live.run_stats().balked);
    }

    #[test]
    fn a_cut_off_reopens_and_replays_identically_through_the_panel_request() {
        let live = jam(1500.0);
        let ctx = ctx_of(&live);
        let c = ctx.cand(&[], ctx.line_now, 4, true, true).expect("a cut-off plan");
        let rule = c.rule.unwrap();
        let reopen = rule.cutoff_until.unwrap();
        let spec = spec_for(15.0, live.controls().checkout_per_min, live.controls().passers_per_min);
        let direct = run_all(&live, &spec, std::slice::from_ref(&c)).remove(0);
        let req = PlanRequest {
            from: From::Live,
            situation: Situation::AsNow,
            minutes: 15.0,
            line_rule: Some(rule),
            line_rule_at_s: Some(0.0),
            ..PlanRequest::default()
        };
        assert!(req.is_panel());
        let r = try_plan(&live.space, Some(&live), &req).unwrap();
        let (a, b) = (&direct.summary, &r.suggested.summary);
        assert_eq!(
            (a.blocked_min, a.avg_wait_s, a.peak_queue),
            (b.blocked_min, b.avg_wait_s, b.peak_queue)
        );
        assert_eq!(a.extra.balked, b.extra.balked);
        assert_eq!(
            (a.extra.line_closed_s, a.extra.line_reopened_at_s),
            (b.extra.line_closed_s, b.extra.line_reopened_at_s)
        );
        // it closed, turned people away, and reopened when the line was down to the level
        let (closed, at) = (
            b.extra.line_closed_s.expect("closed"),
            b.extra.line_reopened_at_s.expect("reopened"),
        );
        assert!(closed > 0.0 && at <= 900.0 && b.extra.balked > live.run_stats().balked);
        let q_at = r
            .suggested
            .samples
            .iter()
            .filter(|s| s.t >= at - 2.0)
            .map(|s| s.queue)
            .next()
            .unwrap();
        assert!(q_at <= reopen + 1, "line {q_at} at the reopen, level {reopen}");
        // while closed nobody joins: the line only shrinks
        let during: Vec<u32> = r
            .suggested
            .samples
            .iter()
            .filter(|s| s.t < at - 2.0)
            .map(|s| s.queue)
            .collect();
        assert!(
            during.windows(2).all(|w| w[1] <= w[0] + 1),
            "the line grew while closed: {during:?}"
        );
        // doing nothing never has the cut-off
        assert_eq!(r.baseline.summary.extra.line_closed_s, None);
        // the label says what it does
        assert!(
            r.suggested.label.to_lowercase().contains("stop new customers joining"),
            "{}",
            r.suggested.label
        );
    }

    #[test]
    fn what_comes_next_is_read_off_the_same_after_run() {
        for secs in [0.0, 600.0, 1500.0] {
            let live = jam(secs);
            let a = advise(&live, 15.0).unwrap();
            let p = a.plan.as_ref().unwrap();
            let opened = p.lanes.iter().any(|l| l.open);
            if opened || p.hold.is_some() || p.cutoff_until.is_some() {
                assert!(!p.next.is_empty() && p.next.len() <= 2, "{secs}: {:?}", p.next);
            }
            for n in &p.next {
                assert!(n.at_s.is_none_or(|t| (0.0..=a.minutes * 60.0).contains(&t)), "{n:?}");
                assert_eq!(n.at_s.is_some(), n.clock.is_some());
            }
            if opened {
                let close = p
                    .next
                    .iter()
                    .find(|n| n.kind == NextKind::CloseLane)
                    .expect("close the lane again");
                assert_eq!(
                    close.lane.as_deref(),
                    p.lanes.iter().find(|l| l.open).map(|l| l.label.as_str())
                );
                // the quiet-time rule on the After run: when it names a time, the line then really is short
                if let Some(t) = close.at_s {
                    let r = try_plan(&live.space, Some(&live), &request_of(p, a.minutes)).unwrap();
                    let at = r.suggested.samples.iter().find(|s| s.t >= t).unwrap();
                    assert!(at.queue <= p.staff_after && at.walkway_level == Level::Clear);
                }
            }
        }
        // a cut-off plan reopens first
        let live = jam(1500.0);
        let ctx = ctx_of(&live);
        let c = ctx.cand(&[], ctx.line_now, 4, true, true).unwrap();
        let spec = spec_for(15.0, live.controls().checkout_per_min, live.controls().passers_per_min);
        let run = run_all(&live, &spec, std::slice::from_ref(&c)).remove(0);
        let n = next_steps(&ctx, &c, &run, live.controls().checkout_per_min, live.t());
        assert_eq!(n[0].kind, NextKind::ReopenLine);
        assert_eq!(n[0].at_s, run.summary.extra.line_reopened_at_s);
        assert!(n.len() <= 2);
    }

    #[test]
    fn the_longest_window_reruns_the_closest_plans_and_a_cleared_one_needs_no_rerun() {
        let live = jam(1500.0);
        // 15 minutes are enough here: no second look
        assert_eq!(advise(&live, 15.0).unwrap().minutes, 15.0);
        // the rerun over 30 minutes: the same plans, doing nothing alongside, one pick
        let ctx = ctx_of(&live);
        let (customers, passers) = (live.controls().checkout_per_min, live.controls().passers_per_min);
        let cands = ctx.tier_cands(3);
        let n = cands.len();
        let sol = solve_longer(&live, cands, MAX_WINDOW_MIN, customers, passers);
        assert_eq!((sol.tried as usize, sol.pool.len()), (n, n));
        let i = sol.chosen.expect("a pick");
        let s = &sol.pool[i].1.summary;
        assert!(s.blocked_min < sol.baseline.summary.blocked_min, "{s:?}");
        assert!(clears(s), "a hold clears this backlog inside 30 minutes");
        // the replay of that plan over 30 minutes through the panel request gives the same numbers
        let c = &sol.pool[i].0;
        let req = PlanRequest {
            from: From::Live,
            situation: Situation::AsNow,
            minutes: MAX_WINDOW_MIN,
            checkouts: Some(
                c.lanes
                    .iter()
                    .map(|&(k, open)| CheckoutPlan {
                        id: ctx.states[k].id.clone(),
                        open,
                        service_s: None,
                        at_s: Some(0.0),
                    })
                    .collect(),
            ),
            line: Some(c.line),
            line_at_s: Some(0.0),
            line_rule: c.rule,
            line_rule_at_s: Some(0.0),
            ..PlanRequest::default()
        };
        let r = try_plan(&live.space, Some(&live), &req).unwrap();
        assert_eq!(r.suggested.summary.blocked_min, s.blocked_min);
        assert_eq!(r.suggested.summary.extra.balked, s.extra.balked);
    }

    #[test]
    fn a_calm_floor_has_nothing_to_close_or_hold() {
        // nobody is blocking anything and the one lane is never closed: nothing to change
        let space = Space::demo_concourse();
        let mut live = Sim::new(
            space.clone(),
            Controls {
                checkout_per_min: 0.5,
                passers_per_min: 2.0,
                seed: 3,
                ..Controls::for_space(&space)
            },
        );
        live.heat_enabled = false;
        for _ in 0..(300.0 / DT) as usize {
            live.step(DT);
        }
        let a = advise(&live, 15.0).unwrap();
        assert!(a.baseline.blocked_min < 0.05 && a.plan.is_none());
        // a calm floor with two lanes closes one (tier 1), with no hold and no next step
        let a = advise(&quiet_floor(), 15.0).unwrap();
        let p = a.plan.unwrap();
        assert_eq!((p.tier, p.hold, p.cutoff_until, p.asked_back), (1, None, None, 0));
        assert!(p.next.is_empty());
    }

    #[test]
    fn closing_time_shows_only_when_it_is_within_the_hour() {
        let mut live = jam(0.0);
        assert!(
            advise(&live, 15.0).unwrap().closing.is_none(),
            "no hours, no closing note"
        );
        let now = space::parse_clock(&clock_of(live.t())).unwrap();
        let at = |plus_min: f64| {
            let s = now + plus_min * 60.0;
            format!("{:02}:{:02}", (s / 3600.0) as u32, (s / 60.0) as u32 % 60)
        };
        live.set_hours(Some(space::Hours::new("09:00", None, &at(40.0))));
        let c = advise(&live, 15.0)
            .unwrap()
            .closing
            .expect("closing is 40 minutes away");
        assert_eq!((c.close.clone(), c.minutes_to_close), (at(40.0), 40));
        assert!(c.stop_at.as_str() <= c.close.as_str(), "{c:?}");
        live.set_hours(Some(space::Hours::new("09:00", None, &at(180.0))));
        assert!(advise(&live, 15.0).unwrap().closing.is_none(), "closing is hours away");
    }

    #[test]
    fn the_line_rule_is_part_of_the_panel_request_and_off_by_default() {
        let r: PlanRequest = serde_json::from_str(r#"{"line_rule":{"hold":5},"line_rule_at_s":0}"#).unwrap();
        assert!(r.is_panel());
        assert_eq!(
            r.line_rule,
            Some(LineRule {
                hold: Some(5),
                cutoff_until: None
            })
        );
        let r: PlanRequest = serde_json::from_str("{}").unwrap();
        assert!(r.line_rule.is_none() && !r.is_panel());
        let live = jam(0.0);
        let bad = PlanRequest {
            from: From::Live,
            line_rule: Some(LineRule {
                hold: Some(0),
                cutoff_until: None,
            }),
            ..PlanRequest::default()
        };
        assert!(try_plan(&live.space, Some(&live), &bad).is_err());
    }
}
