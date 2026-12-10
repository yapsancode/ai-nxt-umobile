//! Running the futures: one simulated future (`simulate`) and the stock-situation plan (`try_plan`).

use super::*;

pub(super) struct Spec {
    pub(super) situation: Situation,
    pub(super) scale: f64,
    pub(super) minutes: f64,
    pub(super) base_checkout: f64,
    pub(super) base_passers: f64,
    /// The situations are written for the concourse; these scale them to the site (1 for "as now").
    pub(super) site_checkout: f64,
    pub(super) site_passers: f64,
    pub(super) panel: Option<Panel>,
    /// Put the space-use metrics into every summary.
    pub(super) with_space_use: bool,
    /// Kiosks that go out of service (a condition of every future), sorted by time.
    pub(super) faults: Vec<KioskFault>,
}

/// Panel mode: absolute demand plus events, the same in both futures.
pub(super) struct Panel {
    pub(super) customers: f64,
    pub(super) passers: f64,
    pub(super) events: Vec<PlanEvent>,
}

impl Panel {
    /// Customers per minute to the checkouts at time `t` (events add to the base demand).
    pub(super) fn customers_at(&self, t: f64) -> f64 {
        let mut v = self.customers;
        for e in &self.events {
            match e.kind {
                PlanEventKind::TourGroup if t >= e.at_s && t < e.at_s + 120.0 => v += 12.5,
                PlanEventKind::LunchRush if t >= e.at_s => {
                    // ramps to double over 5 min, in steps of 25 s so the arrival clock is not reset every tick
                    let ramp = (((t - e.at_s) / 300.0).clamp(0.0, 1.0) * 12.0).floor() / 12.0;
                    v += self.customers * ramp;
                }
                _ => {}
            }
        }
        v
    }
}

/// A change the owner makes at a time in "Your change".
#[derive(Clone, Debug)]
pub(super) struct Timed {
    pub(super) at_s: f64,
    pub(super) patches: Vec<CheckoutPatch>,
    pub(super) line: Option<LineMode>,
    pub(super) moves: Vec<LowCostMove>,
    /// Hold the line / cut it off (see `LineRule`).
    pub(super) rule: Option<LineRule>,
}

impl Spec {
    pub(super) fn checkout_at(&self, m: f64) -> f64 {
        self.situation.checkout(m, self.base_checkout) * self.scale * self.site_checkout
    }
    pub(super) fn passers(&self) -> f64 {
        self.situation.passers(self.base_passers) * self.scale * self.site_passers
    }
}

/// Simulate one future. `action` is applied at `action_at` (seconds from the start), if any.
/// Returns the run and, for the baseline, the moment Flowline would have raised the response.
pub(super) fn simulate(start: &Sim, spec: &Spec, action: WhatIfId, action_at: Option<f64>) -> (PlanRun, Option<f64>) {
    simulate_with(start, spec, action, action_at, &[], None)
}

/// `simulate`, plus the owner's timed panel changes and an explicit label for the run.
pub(super) fn simulate_with(
    start: &Sim,
    spec: &Spec,
    action: WhatIfId,
    action_at: Option<f64>,
    timed: &[Timed],
    label: Option<String>,
) -> (PlanRun, Option<f64>) {
    let mut s = start.clone();
    // the line barrier is a live-floor device: a what-if copy runs without its hold
    s.set_gate_hold(None);
    s.heat_enabled = false;
    let t0 = s.t();
    let ab0 = s.abandoned();
    s.blocked_s = 0.0;
    s.peak_queue = s.queue_len() as u32;
    // busy % per checkout counts this run only, not the live floor before the copy
    s.reset_busy_totals();
    let horizon = spec.minutes * 60.0;
    let step = DT * 2.0;
    let mut t = 0.0;
    let mut samples = vec![];
    let mut next_sample = 0.0;
    let mut applied = false;
    let mut broke = false;
    let mut first_block: Option<f64> = None;
    let mut trigger: Option<f64> = None;
    let mut worst_e = Level::Clear;
    let mut extra_staff = 0.0;
    let mut last_bad: Option<f64> = None;
    let start_open = s.lanes_open() as f64;
    let mut next_event = 0;
    let mut next_timed = 0;
    let mut next_fault = 0;
    // a timed cut-off: (reopen when the line is down to this many, since when); then how long it was closed
    let mut cut: Option<(u32, f64)> = None;
    let mut closed_s: Option<f64> = None;
    let mut reopened_at: Option<f64> = None;
    while t <= horizon + 1e-9 {
        // demand follows the situation (or the panel's numbers and events)
        let m = t / 60.0;
        let (want, pass) = match &spec.panel {
            Some(p) => (p.customers_at(t), p.passers),
            None => (spec.checkout_at(m), spec.passers()),
        };
        let c = s.controls();
        if (c.checkout_per_min - want).abs() > 1e-6 || (c.passers_per_min - pass).abs() > 1e-6 {
            let mut c = c.clone();
            c.checkout_per_min = want.max(0.0);
            c.passers_per_min = pass.max(0.0);
            s.set_controls(c);
        }
        if spec.situation == Situation::StaffBreak && !broke && t >= 6.0 * 60.0 {
            s.trigger(ScenarioEvent::StaffBreak);
            broke = true;
        }
        if let Some(at) = action_at
            && !applied
            && t >= at
        {
            // Panel mode compares every future on the same customers (common random numbers);
            // the older planner keeps its original behaviour so its published numbers don't move.
            if spec.panel.is_some() {
                s.apply_action_keep_arrivals(action);
            } else {
                s.apply_action(action);
            }
            applied = true;
        }
        if let Some(p) = &spec.panel {
            while next_event < p.events.len() && t >= p.events[next_event].at_s {
                match p.events[next_event].kind {
                    PlanEventKind::CashierBreak => s.break_first_open(120.0),
                    PlanEventKind::GroupInWalkway => s.group_in_walkway(6, 90.0),
                    // demand events are part of `customers_at`
                    PlanEventKind::TourGroup | PlanEventKind::LunchRush => {}
                }
                next_event += 1;
            }
        }
        while next_fault < spec.faults.len() && t >= spec.faults[next_fault].at_s {
            let f = &spec.faults[next_fault];
            let _ = s.kiosk_fault(&f.lane_id, f.minutes);
            next_fault += 1;
        }
        while next_timed < timed.len() && t >= timed[next_timed].at_s {
            let ch = &timed[next_timed];
            for m in &ch.moves {
                let _ = s.apply_move(m);
            }
            if !ch.patches.is_empty()
                && let Ok(c) = s.controls_with_patches(&ch.patches)
                && c != *s.controls()
            {
                s.set_controls_keep_arrivals(c);
            }
            if let Some(mode) = ch.line
                && let Ok(c) = s.controls_with_line(mode)
                && c != *s.controls()
            {
                s.set_controls_keep_arrivals(c);
            }
            if let Some(r) = ch.rule {
                if let Some(h) = r.hold {
                    let mut c = s.controls().clone();
                    c.behaviour.balk_at = Some(h);
                    s.set_controls_keep_arrivals(c);
                }
                if let Some(n) = r.cutoff_until {
                    s.set_queue_closed(true);
                    cut = Some((n, t));
                }
            }
            next_timed += 1;
        }
        if t >= next_sample - 1e-9 {
            next_sample += SAMPLE_S;
            let snap = s.snapshot();
            samples.push(PlanSample {
                t: (t * 10.0).round() / 10.0,
                clock: snap.clock.clone(),
                queue: snap.queue.length,
                walkway: (snap.passage.density * 100.0).round() / 100.0,
                walkway_level: Level::of(snap.passage.los),
                entrance_level: Level::of(snap.entrance.los),
                wait_s: snap.queue.est_wait_s,
                lanes_open: snap.lanes_open,
                people: s.people_codes(),
            });
        }
        s.step(step);
        t += step;
        if let Some((reopen_at, since)) = cut
            && s.queue_len() as u32 <= reopen_at
        {
            s.set_queue_closed(false);
            closed_s = Some(t - since);
            reopened_at = Some(t);
            cut = None;
        }
        let p = s.passage_grade().los;
        if p >= Los::D {
            if first_block.is_none() {
                first_block = Some(s.t());
            }
            last_bad = Some(t);
        }
        worst_e = worst_e.max(Level::of(s.entrance_grade().los));
        extra_staff += step * (s.lanes_open() as f64 - start_open).max(0.0);
        if trigger.is_none()
            && (s.alert_level() >= AlertLevel::Alert || s.forecast().spill_in_s.is_some_and(|x| x < 120.0))
        {
            trigger = Some(t);
        }
        let _ = s.take_history();
    }
    let waits = s.waits_of_joiners_since(t0);
    let avg = if waits.is_empty() {
        0.0
    } else {
        waits.iter().sum::<f64>() / waits.len() as f64
    };
    // clear from the last crowded moment, if the run then stays clear for at least 30 s
    let clear_from = match last_bad {
        None => Some(0.0),
        Some(b) if t - b >= 30.0 => Some(((b + step) * 10.0).round() / 10.0),
        Some(_) => None,
    };
    if let Some((_, since)) = cut {
        closed_s = Some(t - since); // still closed when the run ended
    }
    let mut extra = s.run_extras(spec.with_space_use);
    extra.line_closed_s = closed_s.map(|v| (v * 10.0).round() / 10.0);
    extra.line_reopened_at_s = reopened_at.map(|v| (v * 10.0).round() / 10.0);
    let label = label.unwrap_or_else(|| match (action, action_at) {
        (WhatIfId::DoNothing, _) | (_, None) => "If you do nothing".to_string(),
        (a, Some(at)) => format!("{} at {}", start.layout.reword(a.label()), &clock_of(t0 + at)[..5]),
    });
    let run = PlanRun {
        label,
        action,
        action_at_s: if action == WhatIfId::DoNothing { None } else { action_at },
        samples,
        summary: PlanSummary {
            blocked_min: (s.blocked_s / 60.0 * 10.0).round() / 10.0,
            first_block_clock: first_block.map(clock_of),
            avg_wait_s: avg.round(),
            peak_queue: s.peak_queue,
            worst_entrance: worst_e,
            extra_staff_min: (extra_staff / 60.0).round(),
            gave_up: s.abandoned() - ab0,
            walkway_clear_from_s: clear_from,
            walkway_clear_clock: clear_from.map(|c| clock_of(t0 + c)),
            extra,
        },
    };
    (run, trigger)
}

/// Run a plan. `live` is the current floor (needed for `From::Live` and `Situation::AsNow`). A panel
/// request that does not fit the floor (unknown checkout id, nothing left open) is refused with a
/// plain sentence; other requests always succeed.
pub fn try_plan(space: &Space, live: Option<&Sim>, req: &PlanRequest) -> Result<PlanResult, String> {
    let started = Instant::now();
    let minutes = req.minutes.clamp(5.0, 30.0);
    let scale = (1.0 + req.crowd_pct.clamp(-50.0, 100.0) / 100.0).max(0.1);
    let site = Controls::for_space(space);
    let (base_checkout, base_passers) = live
        .map(|l| (l.controls().checkout_per_min, l.controls().passers_per_min))
        .unwrap_or((site.checkout_per_min, site.passers_per_min));
    let panel_mode = req.is_panel();
    let situation = if req.situation == Situation::AsNow && live.is_none() {
        Situation::Normal
    } else {
        req.situation
    };
    let site_layout = crate::layout::SimLayout::try_for_space(space)?;
    let max_tills = site_layout.n_staffed.max(1) as u32;
    let lanes = req.lanes.clamp(1, max_tills);
    let mut start = match (req.from, live) {
        (From::Live, Some(l)) => l.clone(),
        _ => {
            let c = Controls {
                seed: req.seed.unwrap_or(42),
                tills: if panel_mode { site.tills } else { lanes.min(site.tills) },
                ..site.clone()
            };
            let mut s = Sim::new(space.clone(), c);
            s.heat_enabled = false;
            s
        }
    };
    req.apply_conditions(&mut start);
    if panel_mode {
        validate_panel(&start, req)?;
        return plan_panel(start, req, minutes, base_checkout, base_passers, started);
    }
    if let Some(sv) = req.service_s {
        let mut c = start.controls().clone();
        c.service_s = sv.clamp(3.0, 90.0);
        c.service_each = vec![];
        start.set_controls(c);
    }
    for i in 1..lanes as usize {
        start.open_lane_now(i);
    }
    let _ = start.take_history();
    let as_now = situation == Situation::AsNow;
    let spec = Spec {
        situation,
        scale,
        minutes,
        base_checkout,
        base_passers,
        site_checkout: if as_now { 1.0 } else { site_layout.demand_scale },
        site_passers: if as_now { 1.0 } else { site.passers_per_min / 18.0 },
        panel: None,
        with_space_use: req.space_use,
        faults: sorted_faults(req),
    };
    let start_state = start_of(&start, base_checkout, base_passers);

    let (baseline, trigger) = simulate(&start, &spec, WhatIfId::DoNothing, None);
    let mut candidates = vec![WhatIfId::FoldLine, WhatIfId::Reroute];
    if start.actions().contains(&WhatIfId::SingleLine) && !start.single_line() {
        candidates.push(WhatIfId::SingleLine);
    }
    if start.lanes_open() < start.max_tills() {
        candidates.insert(0, WhatIfId::OpenLane2);
    }
    let mine = req.action.filter(|&a| a != WhatIfId::DoNothing);
    if let Some(a) = mine
        && !candidates.contains(&a)
    {
        candidates.push(a);
    }
    let action_at = match req.action {
        Some(_) => Some(req.action_at_s.unwrap_or(0.0).clamp(0.0, minutes * 60.0)),
        None => trigger.map(|t| t + RESPONSE_S),
    };
    let runs: Vec<PlanRun> = match action_at {
        Some(at) if at < minutes * 60.0 => par_map(&candidates, |&a| simulate(&start, &spec, a, Some(at)).0),
        _ => vec![],
    };
    let best = runs
        .iter()
        .enumerate()
        .min_by(|a, b| plan_score(&a.1.summary).total_cmp(&plan_score(&b.1.summary)))
        .map(|(i, _)| i);
    let base_score = plan_score(&baseline.summary);
    // the owner's own change is always the one shown, however it scores
    let chosen = match (req.action, mine) {
        (Some(WhatIfId::DoNothing), _) => None,
        (_, Some(a)) => runs.iter().position(|r| r.action == a),
        _ => best.filter(|&i| plan_score(&runs[i].summary) < base_score - 30.0),
    };
    let (suggested, others) = match chosen {
        Some(i) => {
            let mut runs = runs;
            let s = runs.remove(i);
            let others = runs
                .into_iter()
                .map(|r| OtherOption {
                    action: r.action,
                    label: start.layout.reword(r.action.label()),
                    summary: r.summary,
                })
                .collect();
            (s, others)
        }
        _ => {
            let others = runs
                .into_iter()
                .map(|r| OtherOption {
                    action: r.action,
                    label: start.layout.reword(r.action.label()),
                    summary: r.summary,
                })
                .collect();
            (baseline.clone(), others)
        }
    };

    let noun = site_layout.lane_noun();
    let n_open = start.lanes_open().max(1);
    let lanes_txt = {
        let checkouts = format!("{n_open} {noun}{}", if n_open == 1 { "" } else { "s" });
        match site_layout.kinds.len() - site_layout.n_staffed {
            0 => checkouts,
            n if noun == "checkout" => format!("{checkouts} + {n} self-checkouts"),
            n => format!("{checkouts} + {n} self-service"),
        }
    };
    let busy = if req.crowd_pct.abs() < 1.0 {
        String::new()
    } else if req.crowd_pct > 0.0 {
        format!(", {:.0}% busier", req.crowd_pct)
    } else {
        format!(", {:.0}% quieter", -req.crowd_pct)
    };
    let (lo, hi) = (0..=(minutes as i64))
        .map(|m| spec.checkout_at(m as f64))
        .fold((f64::MAX, 0.0_f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let cap = start.nominal_capacity_per_min();
    let demand_note = if (hi - lo).abs() < 0.5 {
        format!("About {hi:.0} customers a minute head to the {noun}s; {lanes_txt} can serve about {cap:.0} a minute.")
    } else {
        format!(
            "Customers heading to the {noun}s: {lo:.0} to {hi:.0} a minute; {lanes_txt} can serve about {cap:.0} a minute."
        )
    };
    let b = &baseline.summary;
    let verdict = if mine.is_some() {
        your_verdict(b, &suggested)
    } else if req.action == Some(WhatIfId::DoNothing) {
        format!(
            "If you do nothing: {}; walkway blocked {}; average wait {}; {} customers give up.",
            clear_words(b),
            mins(b.blocked_min),
            mmss(b.avg_wait_s),
            b.gave_up
        )
    } else if suggested.action == WhatIfId::DoNothing {
        if b.blocked_min < 0.1 && hi > cap + 0.5 && b.avg_wait_s >= 45.0 {
            // nothing drains above utilisation 1: say so instead of calling it fine
            format!(
                "The walkway stays clear for these {minutes:.0} minutes, but up to {hi:.0} customers a minute arrive against about {cap:.0} the checkouts can serve, so the line keeps growing (average wait {}). Staff another checkout before the rush.",
                mmss(b.avg_wait_s)
            )
        } else if b.blocked_min < 0.1 {
            format!(
                "No action needed: the walkway stays clear and the average wait is {}.",
                mmss(b.avg_wait_s)
            )
        } else {
            if hi > cap + 0.5 {
                format!(
                    "More customers than the checkouts can serve: up to {hi:.0} a minute against about {cap:.0}. The walkway is crowded or blocked for {} whatever the line does. Staff another checkout before the rush or speed up checkout.",
                    mins(b.blocked_min)
                )
            } else {
                format!(
                    "None of the responses helps much here: the walkway is crowded or blocked for {} either way.",
                    mins(b.blocked_min)
                )
            }
        }
    } else {
        let s = &suggested.summary;
        // only mention what really changes
        let mut gains = vec![];
        let (sb, bb) = (mins(s.blocked_min), mins(b.blocked_min));
        if b.blocked_min - s.blocked_min >= 0.5 && differs(&sb, &bb) {
            gains.push(format!("walkway blocked {sb} instead of {bb}"));
        }
        if b.avg_wait_s - s.avg_wait_s >= 15.0 {
            gains.push(format!(
                "average wait {} instead of {}",
                mmss(s.avg_wait_s),
                mmss(b.avg_wait_s)
            ));
        }
        if b.gave_up >= s.gave_up + 3 {
            gains.push(format!("{} fewer customers give up and leave", b.gave_up - s.gave_up));
        }
        if gains.is_empty() {
            gains.push("a small improvement overall".into());
        }
        let mut v = format!("{}: {}.", suggested.label, gains.join("; "));
        if s.blocked_min >= 1.0 {
            v.push_str(&format!(
                " The walkway is still crowded for about {} at the peak.",
                mins(s.blocked_min)
            ));
        }
        if s.worst_entrance >= Level::Crowded {
            v.push_str(&format!(
                " Watch the entrance: it gets {} for a while.",
                s.worst_entrance.word()
            ));
        }
        if suggested.action == WhatIfId::OpenLane2 {
            v.push_str(&format!(" Costs about {} staff-minutes.", s.extra_staff_min));
        }
        v
    };
    Ok(PlanResult {
        situation_label: format!("{}{busy}, {lanes_txt}", situation.label()),
        demand_note,
        baseline,
        suggested,
        others,
        verdict: site_layout.reword(&verdict),
        computed_ms: (started.elapsed().as_secs_f64() * 1000.0).round(),
        start: start_state,
    })
}
