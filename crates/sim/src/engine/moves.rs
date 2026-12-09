//! Low-cost moves: small changes a supervisor can make without opening another checkout, each with
//! its cost in staff-minutes. The factors they use are ASSUMPTIONS (see `assumptions.rs`).

use super::assumptions::*;
use super::*;
use serde::{Deserialize, Serialize};

/// A low-cost move. `minutes` = how long it runs (default 10).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "move", rename_all = "snake_case")]
pub enum LowCostMove {
    /// A helper bags at this checkout: service x 0.75. Costs 1 staff for the minutes.
    BaggingHelper {
        lane_id: String,
        #[serde(default)]
        minutes: Option<f64>,
    },
    /// Someone scans items ahead in this line: service x 0.8 for the next people. Costs 1 staff.
    LineBuster {
        lane_id: String,
        #[serde(default)]
        minutes: Option<f64>,
    },
    /// A team member sends people to self-service: +0.3 of buyers choose it. Costs 1 helper.
    ToSelfCheckout {
        #[serde(default)]
        minutes: Option<f64>,
    },
    /// Make this checkout an express lane (small baskets only). No staff cost.
    ExpressLane {
        lane_id: String,
        #[serde(default)]
        max_items: Option<u32>,
    },
    /// Open a closed checkout for N minutes, then close it. Costs N staff-minutes.
    BorrowStaff { lane_id: String, minutes: f64 },
}

impl LowCostMove {
    pub fn label(&self) -> &'static str {
        match self {
            LowCostMove::BaggingHelper { .. } => "Bagging helper",
            LowCostMove::LineBuster { .. } => "Line-buster",
            LowCostMove::ToSelfCheckout { .. } => "Send people to self-checkout",
            LowCostMove::ExpressLane { .. } => "Express lane",
            LowCostMove::BorrowStaff { .. } => "Borrow staff",
        }
    }
}

/// What a move did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoveOutcome {
    pub label: String,
    /// Staff-minutes it costs (0 for an express lane).
    pub staff_cost_min: f64,
    pub minutes: f64,
    /// Seconds from now until it ends (None = until changed).
    pub ends_in_s: Option<f64>,
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MoveKind {
    Bagging,
    LineBuster,
    SelfHelper,
    BorrowClose,
}

#[derive(Clone, Debug)]
pub(super) struct ActiveMove {
    kind: MoveKind,
    lane: Option<usize>,
    until: f64,
}

/// The staff cost (staff-minutes) of one of the stock responses over `minutes`: opening another
/// checkout costs the minutes it stays open; the others cost nothing extra.
pub fn action_staff_cost_min(a: WhatIfId, minutes: f64) -> f64 {
    match a {
        WhatIfId::OpenLane2 => minutes.max(0.0),
        _ => 0.0,
    }
}

impl Sim {
    fn lane_index(&self, lane_id: &str) -> Result<usize, String> {
        self.layout.lane_ids.iter().position(|id| id == lane_id).ok_or_else(|| {
            self.layout
                .reword(&format!("There is no checkout with id \"{lane_id}\" on this floor."))
        })
    }

    /// Apply a low-cost move now. Reports its staff cost.
    pub fn apply_move(&mut self, m: &LowCostMove) -> Result<MoveOutcome, String> {
        let label = m.label().to_string();
        let mins = |v: &Option<f64>| v.unwrap_or(DEFAULT_MOVE_MINUTES).clamp(0.5, 480.0);
        let out = |staff: f64, minutes: f64, note: String| MoveOutcome {
            label: label.clone(),
            staff_cost_min: staff,
            minutes,
            ends_in_s: Some(minutes * 60.0),
            note,
        };
        let outcome = match m {
            LowCostMove::BaggingHelper { lane_id, minutes } => {
                let i = self.lane_index(lane_id)?;
                let n = mins(minutes);
                self.ext.moves.push(ActiveMove {
                    kind: MoveKind::Bagging,
                    lane: Some(i),
                    until: self.t + n * 60.0,
                });
                let l = self.layout.lane_label(i);
                self.log("dispatch", format!("Bagging helper at {l} for {n:.0} min"));
                out(n, n, format!("{l}: service time x {BAGGING_SERVICE_FACTOR} (assumed)"))
            }
            LowCostMove::LineBuster { lane_id, minutes } => {
                let i = self.lane_index(lane_id)?;
                let n = mins(minutes);
                self.ext.moves.push(ActiveMove {
                    kind: MoveKind::LineBuster,
                    lane: Some(i),
                    until: self.t + n * 60.0,
                });
                self.mark_line_busted();
                let l = self.layout.lane_label(i);
                self.log("dispatch", format!("Line-buster on the line at {l} for {n:.0} min"));
                out(
                    n,
                    n,
                    format!("{l}: next {LINE_BUSTER_PEOPLE} people x {LINE_BUSTER_SERVICE_FACTOR} (assumed)"),
                )
            }
            LowCostMove::ToSelfCheckout { minutes } => {
                let n = mins(minutes);
                if !self.layout.has_self() {
                    return Err("This floor has no self-service point to send people to.".into());
                }
                self.ext.moves.push(ActiveMove {
                    kind: MoveKind::SelfHelper,
                    lane: None,
                    until: self.t + n * 60.0,
                });
                self.log(
                    "dispatch",
                    format!("A team member sends people to self-service for {n:.0} min"),
                );
                out(
                    n,
                    n,
                    format!(
                        "+{:.0}% of buyers choose self-service (assumed)",
                        TO_SELF_SHARE_BOOST * 100.0
                    ),
                )
            }
            LowCostMove::ExpressLane { lane_id, max_items } => {
                let i = self.lane_index(lane_id)?;
                if i >= self.layout.n_staffed {
                    return Err(self.layout.reword(&format!(
                        "{} is self-service; an express lane has to be a staffed checkout.",
                        self.layout.lane_label(i)
                    )));
                }
                let mut c = self.controls.clone();
                if !c.behaviour.express_lanes.contains(lane_id) {
                    c.behaviour.express_lanes.push(lane_id.clone());
                }
                let max = max_items
                    .or(c.behaviour.express_max_items)
                    .unwrap_or(EXPRESS_DEFAULT_MAX_ITEMS);
                c.behaviour.express_max_items = Some(max);
                self.set_controls_keep_arrivals(c);
                let l = self.layout.lane_label(i);
                self.log("dispatch", format!("{l} is now an express lane ({max} items or fewer)"));
                MoveOutcome {
                    label: label.clone(),
                    staff_cost_min: 0.0,
                    minutes: 0.0,
                    ends_in_s: None,
                    note: format!("{l}: {max} items or fewer"),
                }
            }
            LowCostMove::BorrowStaff { lane_id, minutes } => {
                let i = self.lane_index(lane_id)?;
                if i >= self.layout.n_staffed {
                    return Err(format!("{} cannot be opened by staff.", self.layout.lane_label(i)));
                }
                if self.tills[i].wanted {
                    return Err(format!("{} is already open.", self.layout.lane_label(i)));
                }
                let n = minutes.clamp(0.5, 480.0);
                let c = self.controls_with_patches(&[CheckoutPatch {
                    id: lane_id.clone(),
                    open: Some(true),
                    service_s: None,
                }])?;
                self.set_controls_keep_arrivals(c);
                self.ext.moves.push(ActiveMove {
                    kind: MoveKind::BorrowClose,
                    lane: Some(i),
                    until: self.t + n * 60.0,
                });
                let l = self.layout.lane_label(i);
                self.log("dispatch", format!("Staff borrowed to open {l} for {n:.0} min"));
                out(n, n, format!("{l} open for {n:.0} min, then it closes"))
            }
        };
        self.ext.staff_cost_min += outcome.staff_cost_min;
        Ok(outcome)
    }

    /// Service time multiplier of a checkout from bagging helpers (1.0 when none).
    pub(super) fn lane_factor(&self, i: usize) -> f64 {
        if self
            .ext
            .moves
            .iter()
            .any(|m| m.kind == MoveKind::Bagging && m.lane == Some(i) && self.t < m.until)
        {
            BAGGING_SERVICE_FACTOR
        } else {
            1.0
        }
    }

    pub(super) fn self_boost(&self) -> f64 {
        if self
            .ext
            .moves
            .iter()
            .any(|m| m.kind == MoveKind::SelfHelper && self.t < m.until)
        {
            TO_SELF_SHARE_BOOST
        } else {
            0.0
        }
    }

    pub(super) fn active_helpers(&self) -> u32 {
        self.ext
            .moves
            .iter()
            .filter(|m| m.kind == MoveKind::SelfHelper && self.t < m.until)
            .count() as u32
    }

    /// The first people in lines that have a line-buster working them are marked as pre-scanned.
    fn mark_line_busted(&mut self) {
        let lines: Vec<usize> = self
            .ext
            .moves
            .iter()
            .filter(|m| m.kind == MoveKind::LineBuster && self.t < m.until)
            .filter_map(|m| m.lane.map(|i| self.tills[i].line))
            .collect();
        for l in lines {
            let ids: Vec<u32> = self.lines[l].iter().take(LINE_BUSTER_PEOPLE).copied().collect();
            for a in self.agents.iter_mut().filter(|a| ids.contains(&a.id)) {
                a.fast = true;
            }
        }
    }

    /// Once a second: line-busters keep marking the front of their line, finished moves are dropped
    /// and borrowed checkouts close again.
    pub(super) fn moves_tick(&mut self) {
        if self.ext.moves.is_empty() || self.t < self.ext.next_moves {
            return;
        }
        self.ext.next_moves = self.t + 1.0;
        self.mark_line_busted();
        let (done, keep): (Vec<ActiveMove>, Vec<ActiveMove>) = std::mem::take(&mut self.ext.moves)
            .into_iter()
            .partition(|m| self.t >= m.until);
        self.ext.moves = keep;
        for m in done {
            if m.kind == MoveKind::BorrowClose
                && let Some(i) = m.lane
            {
                let id = self.layout.lane_ids[i].clone();
                if let Ok(c) = self.controls_with_patches(&[CheckoutPatch {
                    id,
                    open: Some(false),
                    service_s: None,
                }]) {
                    self.set_controls_keep_arrivals(c);
                    let l = self.layout.lane_label(i);
                    self.log("dispatch", format!("Borrowed staff go back: {l} closes"));
                }
            }
        }
    }
}

/// Info for the UI: what each move needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoveInfo {
    pub id: String,
    pub label: String,
    /// The move needs a `lane_id`.
    pub needs_lane: bool,
    pub cost: String,
}

pub fn move_catalog() -> Vec<MoveInfo> {
    let m = |id: &str, label: &str, needs_lane: bool, cost: &str| MoveInfo {
        id: id.into(),
        label: label.into(),
        needs_lane,
        cost: cost.into(),
    };
    vec![
        m("bagging_helper", "Bagging helper", true, "1 staff for the minutes"),
        m("line_buster", "Line-buster", true, "1 staff for the minutes"),
        m(
            "to_self_checkout",
            "Send people to self-checkout",
            false,
            "1 helper for the minutes",
        ),
        m("express_lane", "Express lane", true, "no extra staff"),
        m(
            "borrow_staff",
            "Borrow staff for a checkout",
            true,
            "the minutes it stays open",
        ),
    ]
}
