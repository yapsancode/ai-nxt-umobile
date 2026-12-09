//! Opening hours and closing: who is still let into a line, and when to stop letting people in so
//! that everyone already waiting is served by closing time.
//!
//! The simulated clock starts at 12:00:00 (`clock_of(0.0)`); hours are read against that clock.

use super::*;
use serde::{Deserialize, Serialize};
use space::Hours;

/// May a new buyer enter right now?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryGate {
    Open,
    /// Before opening time: nobody arrives (not counted).
    NotYet,
    /// After the last entry (or the cut-off): turned away, counted.
    TurnedAway,
}

/// When to stop letting people join the lines so the lines are empty by closing time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cutoff {
    /// Clock time (HH:MM:SS) after which nobody new should join a line.
    pub close_line_at: String,
    /// Seconds from the start of the run (`Sim::t`) for the same moment.
    pub close_line_at_s: f64,
    /// How many more people may still join the line from now.
    pub or_after_people: u32,
    /// With that cut-off, everyone is served by closing time (checked by a seeded look-ahead).
    pub served_by_close: bool,
    /// The look-ahead was run (it is skipped when closing is more than two hours away).
    pub checked: bool,
    pub close: String,
    pub in_line_now: u32,
    pub capacity_per_min: f64,
    pub arrivals_per_min: f64,
    /// How the numbers were found, in plain words.
    pub basis: String,
}

impl Sim {
    /// The hours in force: the controls' own, else the space's.
    pub fn hours(&self) -> Option<Hours> {
        self.controls.hours.clone().or_else(|| self.space.hours.clone())
    }

    /// Set (or clear) the opening hours of this run.
    pub fn set_hours(&mut self, h: Option<Hours>) {
        let mut c = self.controls.clone();
        c.hours = h;
        self.controls = c;
    }

    /// Nobody new joins a line after this moment (seconds from the start of the run).
    pub fn set_entry_cutoff(&mut self, at_s: Option<f64>) {
        self.ext.entry_cutoff = at_s;
    }

    /// Close (or reopen) the lines to new joiners. Used by plan runs for a timed cut-off; people
    /// who would have joined are counted as `balked` ("asked to come back"). Off by default.
    pub fn set_queue_closed(&mut self, closed: bool) {
        self.ext.queue_closed = closed;
    }

    /// Is the line closed to new joiners right now?
    pub fn queue_closed(&self) -> bool {
        self.ext.queue_closed
    }

    /// Hours as sim seconds: (open, last entry, close).
    fn hours_t(&self) -> Option<(f64, f64, f64)> {
        let (o, l, c) = self.hours()?.secs()?;
        Some((o - START_CLOCK_S, l - START_CLOCK_S, c - START_CLOCK_S))
    }

    pub(super) fn entry_gate(&self) -> EntryGate {
        let mut last = self.ext.entry_cutoff.unwrap_or(f64::INFINITY);
        if let Some((open, l, _)) = self.hours_t() {
            if self.t < open {
                return EntryGate::NotYet;
            }
            last = last.min(l);
        }
        if self.t >= last {
            EntryGate::TurnedAway
        } else {
            EntryGate::Open
        }
    }

    /// Latest moment (sim seconds) a person may still join the line so that the line is clear by
    /// closing time, found with a simple fluid (Erlang-style) estimate.
    fn estimate_cutoff(&self, close_t: f64) -> (f64, u32, f64, f64, f64) {
        let mu = {
            let c = self.capacity_per_min();
            if c > 0.0 { c } else { self.nominal_capacity_per_min() }
        }
        .max(0.1);
        let in_service = self.tills.iter().filter(|t| t.busy.is_some()).count() as f64;
        let q0 = self.queue_len() as f64 + in_service;
        let mean_service = 60.0 / mu * self.tills.iter().filter(|t| self.till_serving(t)).count().max(1) as f64;
        let step = 10.0;
        // best latest cut-off: scan forward, keeping the backlog at each moment
        let mut backlog = q0;
        let mut t = self.t;
        let mut best = self.t;
        let mut feasible_now = false;
        let mut lam_now = self.demand_at(self.t);
        while t <= close_t {
            let drain_s = backlog / mu * 60.0 + mean_service.min(60.0);
            if t + drain_s <= close_t {
                best = t;
                if t == self.t {
                    feasible_now = true;
                }
            }
            let lam = self.demand_at(t);
            if t == self.t {
                lam_now = lam;
            }
            backlog = (backlog + (lam - mu) * step / 60.0).max(0.0);
            t += step;
        }
        let room = (mu * (close_t - self.t) / 60.0 - q0).max(0.0).floor();
        let _ = feasible_now;
        (best, room as u32, mu, lam_now, q0)
    }

    /// When to close the line so everyone in it is served by closing time. `None` without hours.
    pub fn cutoff(&self) -> Option<Cutoff> {
        let (_, _, close_t) = self.hours_t()?;
        let close = self.hours()?.close;
        let (mut at, room, mu, lam, _q0) = self.estimate_cutoff(close_t);
        let ahead = close_t + 1800.0 - self.t;
        let checked = ahead <= 7200.0;
        let mut served = false;
        if checked {
            // the seeded look-ahead: the same floor, the same random numbers, stopping at `at`;
            // if someone is still being served after closing, stop 90 s earlier and look again
            for _ in 0..12 {
                if self.look_ahead_overtime(at, close_t) <= 0.5 {
                    served = true;
                    break;
                }
                if at <= self.t {
                    break;
                }
                at = (at - 90.0).max(self.t);
            }
        }
        Some(Cutoff {
            close_line_at: clock_of(at),
            close_line_at_s: at,
            or_after_people: room,
            served_by_close: served,
            checked,
            close,
            in_line_now: self.queue_len() as u32,
            capacity_per_min: (mu * 10.0).round() / 10.0,
            arrivals_per_min: (lam * 10.0).round() / 10.0,
            basis: "Fluid estimate from the line now, the open service points and the arrival rate; \
                    then a seeded look-ahead of the same floor to check it."
                .into(),
        })
    }

    /// Seconds after closing that service goes on if nobody joins the line after `entry_end`.
    fn look_ahead_overtime(&self, entry_end: f64, close_t: f64) -> f64 {
        let mut s = self.clone();
        s.heat_enabled = false;
        s.ext.use_ = None;
        s.ext.entry_cutoff = Some(entry_end.min(s.ext.entry_cutoff.unwrap_or(f64::INFINITY)));
        s.ext.last_service_end = None;
        let end = close_t + 1800.0;
        while s.t < end {
            s.step(DT);
            if s.t >= close_t && s.queue_len() == 0 && s.tills.iter().all(|t| t.busy.is_none()) && !s.buyers_pending() {
                break;
            }
        }
        s.ext.last_service_end.map_or(0.0, |e| (e - close_t).max(0.0))
    }

    /// A buyer is still on their way to a line (browsing, walking to it, or called to a checkout).
    fn buyers_pending(&self) -> bool {
        self.agents.iter().any(|a| {
            matches!(
                a.goal,
                Goal::Browse { buyer: true, .. } | Goal::Heading(_) | Goal::ToTill(_) | Goal::Serving(_)
            )
        })
    }

    /// Seconds service ran after closing time (0 when it ended in time or there are no hours).
    pub fn overtime_s(&self) -> f64 {
        match (self.hours_t(), self.ext.last_service_end) {
            (Some((_, _, close_t)), Some(end)) => (end - close_t).max(0.0),
            _ => 0.0,
        }
    }
}
