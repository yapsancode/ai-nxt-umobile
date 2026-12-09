//! Staff awareness notices from observations received on the shared floor's simulated link.
use crate::staff_brief::{StaffForecast, duration_words};
use crate::state::Frame;
use proto::{Forecast, RecordStatus, WhatIfId, ZoneRecord};
use sim::Sim;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

// Matches the simulator's cutoff for unknown counts and its alert downgrade interval.
const STALE_S: f64 = 15.0;
const STABLE_S: f64 = 10.0;

#[derive(Clone, Copy)]
struct ZoneHealth {
    fresh: bool,
    check: bool,
    age_s: Option<f64>,
}

impl ZoneHealth {
    fn from_record(record: Option<&ZoneRecord>, link_age: f64, extra_lag: f64) -> Self {
        let Some(r) = record else {
            return Self {
                fresh: false,
                check: true,
                age_s: None,
            };
        };
        // The link has already added its delay to the age on each record.
        let age = r.last_obs_age_s.max(link_age) + extra_lag;
        let missing = r.waiting_est.is_none() || r.arrivals_per_min.is_none() || r.passing_per_min.is_none();
        let check = missing || r.status == RecordStatus::Unknown || age >= STALE_S;
        Self {
            fresh: !check && r.status == RecordStatus::Ok,
            check,
            age_s: Some(age),
        }
    }

    fn delayed(mut self, delay: f64) -> Self {
        self.age_s = self.age_s.map(|age| age + delay);
        self.check |= self.age_s.is_none_or(|age| age >= STALE_S);
        self.fresh = false;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    Forecast,
    Passage,
    Entrance,
    BothBlocked,
    Clear,
    Check,
}

/// A floor notice split into the parts the model may not touch. `area` and `details` come from
/// the server's own numbers and rules; the model (if any) only phrases the sentence around them.
pub struct FloorNotice {
    pub kind: NoticeKind,
    pub area: String,
    pub details: String,
    lead: String,
    site: String,
    clock: String,
}

impl FloorNotice {
    pub(super) fn new(kind: NoticeKind, lead: String, details: String, sim: &Sim, clock: &str) -> Self {
        let area = match kind {
            NoticeKind::Forecast => format!("the line at {}", sim.layout.queue_name),
            NoticeKind::Passage => format!("the walkway by {}", sim.layout.queue_name),
            NoticeKind::Entrance => "the entrance".into(),
            NoticeKind::BothBlocked | NoticeKind::Clear => "the walkway and entrance".into(),
            NoticeKind::Check => "the affected areas".into(),
        };
        Self {
            kind,
            area,
            lead,
            details,
            site: sim.space.name.clone(),
            clock: clock.to_owned(),
        }
    }

    pub fn format(&self, body: &str) -> String {
        format!("SCENARIO · {body}\n\n{} · {} simulated time", self.site, self.clock)
    }

    /// The built-in wording: always available, no model involved.
    pub fn fallback(&self) -> String {
        self.format(&format!("{}\n{}", self.lead, self.details))
    }
}

#[derive(Default)]
pub struct FloorAlerts {
    pending: VecDeque<Arc<FloorNotice>>,
    last_frame_s: Option<f64>,
    last_delivery: Option<(Instant, f64)>,
    last_zones: Option<[ZoneHealth; 3]>,
    last_queue: Option<(u32, Forecast)>,
    passage_reported: bool,
    entrance_reported: bool,
    clear_since: Option<f64>,
    forecast_reported: bool,
    forecast_safe_since: Option<f64>,
    check_reported: [bool; 3],
    fresh_since: Option<f64>,
}

/// Require consecutive reliable observations before clearing or rearming an alert.
fn stable(since: &mut Option<f64>, condition: bool, t: f64) -> bool {
    if !condition {
        *since = None;
        return false;
    }
    t - *since.get_or_insert(t) >= STABLE_S
}

impl FloorAlerts {
    /// A slow bot gets the latest outstanding notice of each kind. It never holds up the floor.
    pub fn update(&mut self, frame: Option<&Frame>, sim: &Sim, now: Instant) -> bool {
        for notice in self.observe(frame, sim, now) {
            use NoticeKind::*;
            self.pending.retain(|old| {
                old.kind != notice.kind
                    && !matches!(
                        (notice.kind, old.kind),
                        (Passage | Entrance | BothBlocked, Forecast | Clear)
                            | (BothBlocked, Passage | Entrance)
                            | (Clear | Check, Forecast)
                    )
            });
            self.pending.push_back(Arc::new(notice));
        }
        !self.pending.is_empty()
    }

    /// The oldest outstanding notice, left in the queue while a model drafts it.
    pub fn next(&self) -> Option<Arc<FloorNotice>> {
        self.pending.front().cloned()
    }

    /// Still the front of the queue (not replaced, coalesced away or cleared by a reset)?
    pub fn is_next(&self, notice: &Arc<FloorNotice>) -> bool {
        self.pending.front().is_some_and(|current| Arc::ptr_eq(current, notice))
    }

    pub fn take_next(&mut self) -> Option<Arc<FloorNotice>> {
        self.pending.pop_front()
    }

    /// Manual dispatch uses the same received observation, including time spent waiting for a new frame.
    pub fn queue_brief(&self, action: WhatIfId, sim_s: f64, now: Instant) -> Result<StaffForecast, String> {
        let unknown = || "There’s no current queue count. Please check how many people are waiting.".to_string();
        let (at, received_s) = self.last_delivery.ok_or_else(unknown)?;
        let zone = self.last_zones.ok_or_else(unknown)?[0];
        let age = zone.age_s.ok_or_else(unknown)?;
        let age = age + now.duration_since(at).as_secs_f64().max(sim_s - received_s);
        if zone.fresh
            && age < STALE_S
            && let Some((waiting, forecast)) = &self.last_queue
        {
            return Ok(StaffForecast {
                waiting: *waiting,
                forecast: forecast.clone(),
                action,
                noun: "checkout",
            });
        }
        let reason = if zone.check || age >= STALE_S {
            "The current queue count is unknown."
        } else {
            "The last queue count is uncertain."
        };
        Err(format!(
            "{reason} Last update was {} ago. Please check how many people are waiting.",
            duration_words(age)
        ))
    }

    pub(super) fn break_continuity(&mut self) {
        self.clear_since = None;
        self.forecast_safe_since = None;
        self.fresh_since = None;
    }
}

mod rules;
#[cfg(test)]
mod tests;
