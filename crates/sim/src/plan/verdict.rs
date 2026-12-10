//! Plain-words verdicts, scoring and the label of the owner's change.

use super::*;

pub(super) fn clear_words(s: &PlanSummary) -> String {
    match (&s.walkway_clear_from_s, &s.walkway_clear_clock) {
        (Some(x), _) if *x < 0.05 => "walkway stays clear".into(),
        (Some(_), Some(c)) => format!("walkway clear from {}", &c[..5.min(c.len())]),
        _ => "walkway still crowded at the end".into(),
    }
}

/// Plain-words result of the owner's own change against doing nothing.
pub(super) fn your_verdict(b: &PlanSummary, run: &PlanRun) -> String {
    let s = &run.summary;
    let mut parts = vec![format!("{} (without it: {})", clear_words(s), clear_words(b))];
    if (b.blocked_min - s.blocked_min).abs() >= 0.5 && mins(s.blocked_min) != mins(b.blocked_min) {
        parts.push(format!(
            "walkway blocked {} instead of {}",
            mins(s.blocked_min),
            mins(b.blocked_min)
        ));
    }
    if (b.avg_wait_s - s.avg_wait_s).abs() >= 15.0 {
        parts.push(format!(
            "average wait {} instead of {}",
            mmss(s.avg_wait_s),
            mmss(b.avg_wait_s)
        ));
    }
    if b.gave_up >= s.gave_up + 3 {
        parts.push(format!("{} fewer customers give up", b.gave_up - s.gave_up));
    } else if s.gave_up >= b.gave_up + 3 {
        parts.push(format!("{} more customers give up", s.gave_up - b.gave_up));
    }
    let mut v = format!("{}: {}.", run.label, parts.join("; "));
    if s.worst_entrance >= Level::Crowded {
        v.push_str(&format!(" Watch the entrance: it gets {}.", s.worst_entrance.word()));
    }
    v
}

/// Lower is better (see `crate::score`, shared with the live what-if).
pub(super) fn plan_score(s: &PlanSummary) -> f64 {
    score::score(
        s.blocked_min * 60.0,
        s.avg_wait_s,
        s.gave_up as f64,
        s.extra_staff_min + s.extra.staff_cost_min,
        s.worst_entrance >= Level::Crowded,
    )
}

/// The label of the owner's change: "Open Checkout 2 at 12:36 · fold the line".
pub(super) fn change_label(start: &Sim, t0: f64, timed: &[Timed]) -> Option<String> {
    let state = start.checkout_states();
    let mut open: Vec<bool> = state.iter().map(|c| c.open).collect();
    let mut pieces: Vec<(f64, String)> = vec![];
    for ch in timed {
        let mut opens: Vec<String> = vec![];
        let mut closes: Vec<String> = vec![];
        for p in &ch.patches {
            if let (Some(want), Some(i)) = (p.open, state.iter().position(|c| c.id == p.id))
                && state[i].kind.is_staffed()
                && open[i] != want
            {
                open[i] = want;
                if want {
                    opens.push(state[i].label.clone());
                } else {
                    closes.push(state[i].label.clone());
                }
            }
        }
        if !opens.is_empty() {
            pieces.push((ch.at_s, format!("Open {}", opens.join(" and "))));
        }
        if !closes.is_empty() {
            pieces.push((ch.at_s, format!("Close {}", closes.join(" and "))));
        }
        if let Some(mode) = ch.line
            && mode != start.line_mode()
        {
            pieces.push((ch.at_s, mode.label().to_string()));
        }
        if let Some(r) = ch.rule {
            if let Some(n) = r.cutoff_until {
                pieces.push((
                    ch.at_s,
                    format!("stop new customers joining until the line is down to {n}"),
                ));
            }
            if let Some(h) = r.hold {
                pieces.push((ch.at_s, format!("hold the line at {h}")));
            }
        }
        for m in &ch.moves {
            pieces.push((ch.at_s, m.label().to_lowercase()));
        }
    }
    if pieces.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut last: Option<f64> = None;
    for (k, (at, text)) in pieces.iter().enumerate() {
        if k > 0 {
            out.push_str(" · ");
        }
        // the first piece starts with a capital; later ones read on from it in lower case
        let mut chars = text.chars();
        let text = match chars.next() {
            Some(c) if k == 0 => c.to_uppercase().collect::<String>() + chars.as_str(),
            Some(c) => c.to_lowercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        };
        out.push_str(&text);
        if last != Some(*at) {
            out.push_str(&format!(" at {}", &clock_of(t0 + at)[..5]));
        }
        last = Some(*at);
    }
    Some(out)
}

/// The stock response that best matches what the owner changed (what "Send to floor team" dispatches).
pub(super) fn mapped_action(start: &Sim, timed: &[Timed]) -> WhatIfId {
    let state = start.checkout_states();
    let opens_one = timed
        .iter()
        .flat_map(|t| &t.patches)
        .any(|p| p.open == Some(true) && state.iter().any(|c| c.id == p.id && c.kind.is_staffed() && !c.open));
    if opens_one {
        return WhatIfId::OpenLane2;
    }
    match timed.iter().find_map(|t| t.line) {
        Some(LineMode::Folded) => WhatIfId::FoldLine,
        Some(LineMode::IntoAisle) => WhatIfId::Reroute,
        Some(LineMode::Shared) => WhatIfId::SingleLine,
        _ => WhatIfId::DoNothing,
    }
}

pub(super) fn differs(a: &str, b: &str) -> bool {
    a != b
}

/// Plain-words result of the owner's panel change against doing nothing. Only real differences are
/// printed, and nothing claims the walkway clears when demand is at or above what the checkouts serve.
pub(super) fn panel_verdict(
    b: &PlanSummary,
    run: &PlanRun,
    changed: bool,
    minutes: f64,
    peak_demand: f64,
    cap_end: f64,
    freed: u32,
) -> String {
    let s = &run.summary;
    let mut gains = vec![];
    let (sb, bb) = (mins(s.blocked_min), mins(b.blocked_min));
    if (b.blocked_min - s.blocked_min).abs() >= 0.5 && differs(&sb, &bb) {
        gains.push(format!("walkway blocked {sb} instead of {bb}"));
    }
    let (sw, bw) = (mmss(s.avg_wait_s), mmss(b.avg_wait_s));
    if (b.avg_wait_s - s.avg_wait_s).abs() >= 15.0 && differs(&sw, &bw) {
        gains.push(format!("average wait {sw} instead of {bw}"));
    }
    if b.gave_up >= s.gave_up + 3 {
        gains.push(format!("{} fewer customers give up", b.gave_up - s.gave_up));
    } else if s.gave_up >= b.gave_up + 3 {
        gains.push(format!("{} more customers give up", s.gave_up - b.gave_up));
    }
    let overloaded = peak_demand > cap_end - 0.2 && peak_demand > 0.5;
    let mut v = if !changed {
        "Nothing changes on the floor in this plan, so the result is the same as doing nothing.".to_string()
    } else if freed > 0 && gains.is_empty() {
        let who = if freed == 1 {
            "a cashier".to_string()
        } else {
            format!("{freed} cashiers")
        };
        format!(
            "{} frees {who} to restock or help on the floor, and the walkway and the waits stay about the same as keeping it open.",
            run.label
        )
    } else if freed > 0 {
        format!("{} frees a cashier, but: {}.", run.label, gains.join("; "))
    } else if gains.is_empty() {
        format!(
            "{} makes no real difference over these {minutes:.0} minutes: the walkway and the waits come out about the same as doing nothing.",
            run.label
        )
    } else {
        format!("{}: {}.", run.label, gains.join("; "))
    };
    if overloaded {
        v.push_str(&format!(
            " Up to {peak_demand:.0} customers a minute arrive against about {cap_end:.0} the open checkouts can serve, so the line keeps growing: staff another checkout or speed one up."
        ));
    }
    if s.blocked_min >= 1.0 && changed && !overloaded {
        v.push_str(&format!(
            " The walkway is still crowded for about {} at the peak.",
            mins(s.blocked_min)
        ));
    }
    if s.worst_entrance >= Level::Crowded && s.worst_entrance > b.worst_entrance {
        v.push_str(&format!(" Watch the entrance: it gets {}.", s.worst_entrance.word()));
    }
    v
}

pub(super) fn start_of(sim: &Sim, customers: f64, passers: f64) -> PlanStart {
    PlanStart {
        clock: sim.clock(),
        customers_per_min: customers,
        passers_per_min: passers,
        checkouts: sim.checkout_states(),
        line: sim.line_mode(),
    }
}
