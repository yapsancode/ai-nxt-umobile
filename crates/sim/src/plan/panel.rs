//! Panel mode: "do nothing" against "your change" with the same customers and random numbers.

use super::*;

/// Panel mode: "Do nothing" against "Your change" with the same customers and the same random numbers.
pub(super) fn plan_panel(
    mut start: Sim,
    req: &PlanRequest,
    minutes: f64,
    base_checkout: f64,
    base_passers: f64,
    started: Instant,
) -> Result<PlanResult, String> {
    let customers = req.customers_per_min.unwrap_or(base_checkout);
    let passers = req.passers_per_min.unwrap_or(base_passers);
    let start_state = start_of(&start, base_checkout, base_passers);
    // seconds per customer is a condition of both futures
    let cond = service_patches(req);
    if !cond.is_empty() {
        let c = start.controls_with_patches(&cond)?;
        start.set_controls_keep_arrivals(c);
    }
    let _ = start.take_history();
    let t0 = start.t();
    let timed = timed_changes(req);
    let label = change_label(&start, t0, &timed);
    let changed = label.is_some();
    let mut events = req.events.clone();
    events.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    let spec = Spec {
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
            events: events.clone(),
        }),
        with_space_use: req.space_use,
        faults: sorted_faults(req),
    };
    let first_at = timed.first().map(|t| t.at_s).unwrap_or(0.0).min(minutes * 60.0);
    let mapped = mapped_action(&start, &timed);
    let (baseline, _) = simulate_with(&start, &spec, WhatIfId::DoNothing, None, &[], None);
    let me = |timed: &[Timed], lbl: Option<String>, action: WhatIfId| {
        let (mut run, _) = simulate_with(&start, &spec, WhatIfId::DoNothing, None, timed, lbl);
        run.action = action;
        run.action_at_s = (action != WhatIfId::DoNothing).then_some(first_at);
        run
    };
    // the stock responses, from the same start and the same demand, for comparison
    let mut candidates = vec![WhatIfId::FoldLine, WhatIfId::Reroute];
    if start.actions().contains(&WhatIfId::SingleLine) && !start.single_line() {
        candidates.push(WhatIfId::SingleLine);
    }
    if start.lanes_open() < start.max_tills() {
        candidates.insert(0, WhatIfId::OpenLane2);
    }
    // Count only settings that differ from the start: the panel sends every checkout and the line
    // mode on each request, and an unchanged "line: normal" must not count as a second change.
    let single_kind = {
        let changes_checkouts = timed.iter().flat_map(|t| &t.patches).any(|p| {
            p.open
                .is_some_and(|o| start_state.checkouts.iter().any(|c| c.id == p.id && c.open != o))
        });
        let changes_line = timed.iter().any(|t| t.line.is_some_and(|m| m != start_state.line));
        changes_checkouts != changes_line
    };
    if single_kind && mapped != WhatIfId::DoNothing {
        candidates.retain(|&a| a != mapped);
    }
    let jobs: Vec<Option<WhatIfId>> = std::iter::once(None)
        .chain(candidates.iter().map(|&a| Some(a)))
        .collect();
    let mut runs = par_map(&jobs, |job| match job {
        None => me(
            &timed,
            Some(label.clone().unwrap_or_else(|| "Your change".into())),
            mapped,
        ),
        Some(a) => simulate(&start, &spec, *a, Some(first_at)).0,
    });
    let mine = runs.remove(0);
    let others = runs;
    let others: Vec<OtherOption> = others
        .into_iter()
        .map(|r| OtherOption {
            action: r.action,
            label: start.layout.reword(r.action.label()),
            summary: r.summary,
        })
        .collect();

    // what the checkouts can serve after the owner's changes, against the demand at its peak
    let mut after = start.clone();
    // the line barrier is a live-floor device: a what-if copy runs without its hold
    after.set_gate_hold(None);
    for ch in &timed {
        if let Ok(c) = after.controls_with_patches(&ch.patches) {
            after.set_controls(c);
        }
        if let Some(m) = ch.line
            && let Ok(c) = after.controls_with_line(m)
        {
            after.set_controls(c);
        }
    }
    let cap_end = after.planned_capacity_per_min();
    let cap_now = start.nominal_capacity_per_min();
    let (lo, hi) = (0..=(minutes * 6.0) as i64)
        .map(|k| spec.panel.as_ref().map_or(0.0, |p| p.customers_at(k as f64 * 10.0)))
        .fold((f64::MAX, 0.0_f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    // steady demand at the end of the run decides whether anything can drain (a short tour group does not)
    let end_demand = spec.panel.as_ref().map_or(0.0, |p| p.customers_at(minutes * 60.0));
    let freed = start.lanes_open().saturating_sub(after.lanes_open());
    let verdict = start.layout.reword(&panel_verdict(
        &baseline.summary,
        &mine,
        changed,
        minutes,
        end_demand,
        cap_end,
        freed,
    ));
    let noun = start.layout.lane_noun();
    let n_open = start.lanes_open().max(1);
    let n_self = start.layout.kinds.len() - start.layout.n_staffed;
    let lanes_txt = {
        let c = format!("{n_open} {noun}{}", if n_open == 1 { "" } else { "s" });
        if n_self == 0 {
            c
        } else if noun == "checkout" {
            format!("{c} + {n_self} self-checkouts")
        } else {
            format!("{c} + {n_self} self-service")
        }
    };
    let demand_note = if (hi - lo).abs() < 0.5 {
        format!(
            "About {hi:.0} customers a minute head to the {noun}s; {lanes_txt} can serve about {cap_now:.0} a minute."
        )
    } else {
        format!(
            "Customers heading to the {noun}s: {lo:.0} to {hi:.0} a minute; {lanes_txt} can serve about {cap_now:.0} a minute."
        )
    };
    let extra = events
        .iter()
        .map(|e| format!(", {} at {}", e.kind.words(), &clock_of(t0 + e.at_s)[..5]))
        .collect::<String>();
    let situation_label = format!("{customers:.0} customers a minute, {lanes_txt}{extra}");
    Ok(PlanResult {
        situation_label,
        demand_note,
        baseline,
        suggested: mine,
        others,
        verdict,
        computed_ms: (started.elapsed().as_secs_f64() * 1000.0).round(),
        start: start_state,
    })
}
