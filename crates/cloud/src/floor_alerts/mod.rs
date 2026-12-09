//! Staff awareness notices from observations received on the shared floor's simulated link.
use crate::staff_brief::StaffForecast;
use crate::state::Frame;
use proto::{Forecast, RecordStatus, WhatIfId, ZoneRecord};
use sim::Sim;
use std::collections::VecDeque;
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Forecast,
    Passage,
    Entrance,
    BothBlocked,
    Clear,
    Check,
}

pub struct FloorNotice {
    pub kind: NoticeKind,
    pub text: String,
}

#[derive(Default)]
pub struct FloorAlerts {
    pending: VecDeque<FloorNotice>,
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
            self.pending.push_back(notice);
        }
        !self.pending.is_empty()
    }

    pub fn take_next(&mut self) -> Option<FloorNotice> {
        self.pending.pop_front()
    }

    /// Manual dispatch uses the same received observation, including time spent waiting for a new frame.
    pub fn queue_brief(&self, action: WhatIfId, sim_s: f64, now: Instant) -> Result<StaffForecast, String> {
        let unknown = || "Queue count unknown. Check the floor.".to_string();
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
            });
        }
        let status = if zone.check || age >= STALE_S {
            "unknown"
        } else {
            "uncertain"
        };
        Err(format!(
            "Queue count {status}. Last observation {age:.0} s ago. Check the floor."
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
