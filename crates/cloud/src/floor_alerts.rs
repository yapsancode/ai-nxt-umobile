//! Staff awareness notices from observations received on the shared floor's simulated link.
use crate::staff_brief::StaffForecast;
use crate::state::Frame;
use proto::{AlertLevel, Forecast, Los, RecordStatus, WhatIfId, ZoneRecord};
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

    fn break_continuity(&mut self) {
        self.clear_since = None;
        self.forecast_safe_since = None;
        self.fresh_since = None;
    }

    fn floor_check(&mut self, zones: &[ZoneHealth; 3], sim: &Sim, clock: &str, link_gap: bool) -> Option<FloorNotice> {
        if !zones
            .iter()
            .zip(self.check_reported)
            .any(|(z, reported)| z.check && !reported)
        {
            return None;
        }
        let names = [sim.layout.queue_name.as_str(), "passage", "entrance"];
        let mut affected = Vec::new();
        for (i, z) in zones.iter().enumerate().filter(|(_, z)| z.check) {
            self.check_reported[i] = true;
            let name = names[i];
            affected.push(match z.age_s {
                Some(age) => format!("{name} (last observation {age:.0} s ago)"),
                None => format!("{name} (no observation)"),
            });
        }
        let cause = if link_gap {
            "Waiting for a current update on the simulated link."
        } else {
            "Counts are unreliable."
        };
        Some(FloorNotice {
            kind: NoticeKind::Check,
            text: format!(
                "Flowline · SCENARIO · {} · {clock}\nFloor check needed. {cause} Check {} on site.",
                sim.space.name,
                affected.join(", ")
            ),
        })
    }

    fn observe(&mut self, frame: Option<&Frame>, sim: &Sim, now: Instant) -> Vec<FloorNotice> {
        let (last_time, last_sim_s) = *self.last_delivery.get_or_insert((now, sim.t()));
        let gap = now.duration_since(last_time).as_secs_f64().max(sim.t() - last_sim_s);
        if gap >= STABLE_S {
            self.break_continuity();
        }
        let Some(f) = frame.filter(|f| self.last_frame_s.is_none_or(|t| f.t >= t)) else {
            // Switching from 5G to delayed Wi-Fi may replay frames from before the last alert.
            let zones = match self.last_zones {
                Some(previous) => previous.map(|z| z.delayed(gap)),
                None if gap < STALE_S => return Vec::new(),
                None => [ZoneHealth::from_record(None, 0.0, 0.0); 3],
            };
            if zones.iter().any(|z| z.check) {
                self.break_continuity();
                return self.floor_check(&zones, sim, &sim.clock(), true).into_iter().collect();
            }
            return Vec::new();
        };
        if self.last_frame_s.is_some_and(|last| f.t - last > STABLE_S) {
            self.break_continuity();
        }
        self.last_delivery = Some((now, sim.t()));
        self.last_frame_s = Some(f.t);
        // At accelerated playback, ten buffered frames can represent many more scenario seconds.
        let extra_lag = (sim.t() - f.t - f.link.frame_age_s).max(0.0);
        let health =
            |id: &str| ZoneHealth::from_record(f.records.iter().find(|r| r.zone == id), f.link.frame_age_s, extra_lag);
        let queue = health(&sim.layout.queue_zone_id);
        let passage = health(&sim.layout.passage_zone_id);
        let entrance = health(&sim.layout.entry_zone_id);
        let all_fresh = queue.fresh && passage.fresh && entrance.fresh;
        let zones = [queue, passage, entrance];
        self.last_zones = Some(zones);
        self.last_queue = f
            .records
            .iter()
            .find(|r| r.zone == sim.layout.queue_zone_id)
            .and_then(|r| r.waiting_est)
            .map(|waiting| (waiting, f.forecast.clone()));
        let mut messages = self.congestion(f, sim, &zones);
        if stable(&mut self.fresh_since, all_fresh, f.t) {
            self.check_reported = [false; 3];
            self.pending.retain(|n| n.kind != NoticeKind::Check);
        }
        if zones.iter().any(|z| z.check)
            && let Some(check) = self.floor_check(&zones, sim, &sim.clock(), false)
        {
            messages.push(check);
        }
        messages
    }

    fn congestion(&mut self, f: &Frame, sim: &Sim, zones: &[ZoneHealth; 3]) -> Vec<FloorNotice> {
        let [queue, passage, entrance] = zones;
        let all_fresh = zones.iter().all(|z| z.fresh);
        let mut messages = Vec::new();
        let mut notice = |kind, body| {
            messages.push(FloorNotice {
                kind,
                text: format!("Flowline · SCENARIO · {} · {}\n{body}", sim.space.name, f.clock),
            })
        };

        let passage_blocked = queue.fresh && passage.fresh && f.alert.level >= AlertLevel::Alert;
        let entrance_blocked = entrance.fresh && f.entrance.los >= Los::D;
        let new_passage = passage_blocked && !self.passage_reported;
        let new_entrance = entrance_blocked && !self.entrance_reported;
        let mut newly_blocked = Vec::new();
        if new_passage {
            newly_blocked.push(format!(
                "passage beside {} (LOS {}, queue overlap {:.0} s)",
                sim.layout.queue_name,
                f.passage.los.letter(),
                f.alert.overlap_s
            ));
            self.passage_reported = true;
        }
        if new_entrance {
            newly_blocked.push(format!(
                "entrance (LOS {}, {:.2} people/m²)",
                f.entrance.los.letter(),
                f.entrance.density
            ));
            self.entrance_reported = true;
        }
        if !newly_blocked.is_empty() {
            let kind = match (new_passage, new_entrance) {
                (true, true) => NoticeKind::BothBlocked,
                (true, false) => NoticeKind::Passage,
                _ => NoticeKind::Entrance,
            };
            notice(
                kind,
                format!(
                    "Blockage confirmed at the {}. Check the affected area.",
                    newly_blocked.join(" and the ")
                ),
            );
        }

        let incident = self.passage_reported || self.entrance_reported;
        let clear = all_fresh
            && f.alert.level < AlertLevel::Review
            && f.alert.overlap_s == 0.0
            && f.passage.los < Los::D
            && f.entrance.los < Los::D;
        if stable(&mut self.clear_since, incident && clear, f.t) {
            notice(
                NoticeKind::Clear,
                format!(
                    "Passage and entrance clear. Passage LOS {}, entrance LOS {}.",
                    f.passage.los.letter(),
                    f.entrance.los.letter()
                ),
            );
            self.passage_reported = false;
            self.entrance_reported = false;
            self.clear_since = None;
        }

        let spill = f.forecast.spill_in_s.filter(|s| (0.0..180.0).contains(s));
        if !all_fresh || spill.is_none() {
            let pending_count = self.pending.len();
            self.pending.retain(|n| n.kind != NoticeKind::Forecast);
            if self.pending.len() < pending_count {
                self.forecast_reported = false;
            }
        }
        if passage_blocked {
            self.forecast_reported = true;
        } else if let Some(seconds) = spill.filter(|_| all_fresh && !incident && !self.forecast_reported) {
            let outlook = if seconds < 1.0 {
                "was at the edge of the passage at the observation time above".to_owned()
            } else {
                format!("could reach the passage about {seconds:.0} s after this observation")
            };
            notice(
                NoticeKind::Forecast,
                format!(
                    "Queue heads-up. The line at {} {outlook}. {} waiting. Monitor the passage.",
                    sim.layout.queue_name, f.forecast.queue_now
                ),
            );
            self.forecast_reported = true;
        }
        if stable(
            &mut self.forecast_safe_since,
            all_fresh && !passage_blocked && spill.is_none(),
            f.t,
        ) {
            self.forecast_reported = false;
        }

        messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::Controls;
    use space::Space;
    use std::time::Duration;

    fn floor() -> (Sim, Frame, FloorAlerts) {
        let sim = Sim::new(Space::demo_concourse(), Controls::default());
        let frame = Frame::from_sim(&sim, vec![]);
        (sim, frame, FloorAlerts::default())
    }

    fn received(alerts: &mut FloorAlerts, sim: &Sim, f: &mut Frame, t: u32) -> Vec<String> {
        f.t = f64::from(t);
        f.clock = sim::clock_of(f.t);
        alerts
            .observe(Some(f), sim, Instant::now())
            .into_iter()
            .map(|n| n.text)
            .collect()
    }

    #[test]
    fn forecast_once_per_risk_episode_and_only_from_fresh_counts() {
        let (sim, mut f, mut alerts) = floor();
        f.forecast.spill_in_s = Some(180.0);
        assert!(received(&mut alerts, &sim, &mut f, 1).is_empty());
        f.forecast.spill_in_s = Some(179.0);
        f.records[0].status = RecordStatus::Uncertain;
        assert!(received(&mut alerts, &sim, &mut f, 2).is_empty());
        f.records[0].status = RecordStatus::Ok;
        let first = received(&mut alerts, &sim, &mut f, 3);
        assert_eq!(first.len(), 1);
        assert!(first[0].contains("179 s"));
        f.forecast.spill_in_s = None;
        assert!(received(&mut alerts, &sim, &mut f, 4).is_empty());
        f.forecast.spill_in_s = Some(0.0);
        assert!(received(&mut alerts, &sim, &mut f, 5).is_empty());
        f.forecast.spill_in_s = None;
        for t in 6..=16 {
            assert!(received(&mut alerts, &sim, &mut f, t).is_empty());
        }
        f.forecast.spill_in_s = Some(0.0);
        let second = received(&mut alerts, &sim, &mut f, 17);
        assert_eq!(second.len(), 1);
        assert!(second[0].contains("at the edge"));
    }

    #[test]
    fn blockage_can_shift_to_entrance_and_only_fresh_clear_zones_end_the_incident() {
        let (sim, mut f, mut alerts) = floor();
        f.alert.level = AlertLevel::Review;
        f.passage.los = Los::D;
        assert!(received(&mut alerts, &sim, &mut f, 1).is_empty());
        f.alert.level = AlertLevel::Alert;
        f.alert.overlap_s = 12.0;
        f.passage.los = Los::B;
        f.forecast.spill_in_s = Some(0.0);
        let first = received(&mut alerts, &sim, &mut f, 2);
        assert_eq!(first.len(), 1);
        assert!(first[0].contains("Blockage confirmed at the passage") && first[0].contains("12 s"));
        f.alert.level = AlertLevel::Critical;
        assert!(received(&mut alerts, &sim, &mut f, 3).is_empty());
        f.alert.level = AlertLevel::Ok;
        f.alert.overlap_s = 0.0;
        f.forecast.spill_in_s = None;
        f.entrance.los = Los::D;
        f.records[0].status = RecordStatus::Unknown;
        f.records[0].waiting_est = None;
        let next = received(&mut alerts, &sim, &mut f, 4);
        assert_eq!(next.len(), 2);
        assert!(next[0].contains("Blockage confirmed at the entrance"));
        assert!(next[1].contains("Floor check needed") && !next[1].contains("0 waiting"));
        f.entrance.los = Los::C;
        assert!(received(&mut alerts, &sim, &mut f, 25).is_empty());
        f.records[0].status = RecordStatus::Ok;
        f.records[0].waiting_est = Some(0);
        assert!(received(&mut alerts, &sim, &mut f, 26).is_empty());
        // A replayed Wi-Fi frame cannot change the incident.
        f.alert.level = AlertLevel::Alert;
        assert!(received(&mut alerts, &sim, &mut f, 15).is_empty());
        f.alert.level = AlertLevel::Watch;
        for t in 27..36 {
            assert!(received(&mut alerts, &sim, &mut f, t).is_empty());
        }
        let clear = received(&mut alerts, &sim, &mut f, 36);
        assert_eq!(clear.len(), 1);
        assert!(clear[0].contains("Passage and entrance clear. Passage LOS B, entrance LOS C"));
        assert!(received(&mut alerts, &sim, &mut f, 37).is_empty());
        f.entrance.los = Los::E;
        assert!(received(&mut alerts, &sim, &mut f, 38)[0].contains("Blockage confirmed at the entrance"));
    }

    #[test]
    fn link_loss_requests_one_floor_check_and_brief_delays_are_silent() {
        let (sim, mut f, mut alerts) = floor();
        let start = Instant::now();
        f.link.frame_age_s = 3.0; // Routine crowded Wi-Fi.
        assert!(alerts.observe(Some(&f), &sim, start).is_empty());
        for t in [1, 5, 11] {
            assert!(alerts.observe(None, &sim, start + Duration::from_secs(t)).is_empty());
        }
        let check = alerts.observe(None, &sim, start + Duration::from_secs(12));
        assert_eq!(check.len(), 1);
        assert!(check[0].text.contains("15 s") && check[0].text.contains("simulated link"));
        assert!(alerts.observe(None, &sim, start + Duration::from_secs(30)).is_empty());
        for t in 31..=41 {
            f.t = t as f64;
            assert!(
                alerts
                    .observe(Some(&f), &sim, start + Duration::from_secs(t))
                    .is_empty()
            );
        }
        f.t += 1.0;
        f.link.frame_age_s = STALE_S;
        f.forecast.spill_in_s = Some(5.0);
        f.entrance.los = Los::E;
        let stale = alerts.observe(Some(&f), &sim, start + Duration::from_secs(42));
        assert_eq!(stale.len(), 1);
        assert!(stale[0].text.contains("Floor check needed") && stale[0].text.contains("entrance"));
    }

    #[test]
    fn camera_outage_continues_aging_through_dropped_frames_and_can_spread_to_entrance() {
        let (sim, mut f, mut alerts) = floor();
        let start = Instant::now();
        for r in &mut f.records[..2] {
            r.status = RecordStatus::Uncertain;
            r.last_obs_age_s = 14.0;
        }
        assert!(alerts.observe(Some(&f), &sim, start).is_empty());
        let partial = alerts.observe(None, &sim, start + Duration::from_secs(1));
        assert_eq!(partial.len(), 1);
        assert!(partial[0].text.contains("15 s") && !partial[0].text.contains("entrance"));
        let whole = alerts.observe(None, &sim, start + Duration::from_secs(15));
        assert_eq!(whole.len(), 1);
        assert!(whole[0].text.contains("entrance"));
        assert!(alerts.observe(None, &sim, start + Duration::from_secs(16)).is_empty());
    }

    #[test]
    fn an_observation_gap_interrupts_clearance_and_entrance_recovery_allows_a_new_forecast() {
        let (sim, mut f, mut alerts) = floor();
        let start = Instant::now();
        f.entrance.los = Los::D;
        assert_eq!(alerts.observe(Some(&f), &sim, start).len(), 1);
        f.entrance.los = Los::A;
        f.t = 1.0;
        assert!(
            alerts
                .observe(Some(&f), &sim, start + Duration::from_secs(1))
                .is_empty()
        );
        assert!(alerts.observe(None, &sim, start + Duration::from_secs(12)).is_empty());
        for t in 13..23 {
            f.t = t as f64;
            assert!(
                alerts
                    .observe(Some(&f), &sim, start + Duration::from_secs(t))
                    .is_empty()
            );
        }
        f.t = 23.0;
        let clear = alerts.observe(Some(&f), &sim, start + Duration::from_secs(23));
        assert!(matches!(
            clear.as_slice(),
            [FloorNotice {
                kind: NoticeKind::Clear,
                ..
            }]
        ));
        f.t += 1.0;
        f.forecast.spill_in_s = Some(60.0);
        let forecast = alerts.observe(Some(&f), &sim, start + Duration::from_secs(24));
        assert!(matches!(
            forecast.as_slice(),
            [FloorNotice {
                kind: NoticeKind::Forecast,
                ..
            }]
        ));
    }

    #[test]
    fn fast_playback_uses_actual_scenario_lag_on_wifi() {
        let (mut sim, mut f, mut alerts) = floor();
        let action = WhatIfId::OpenLane2;
        let now = Instant::now();
        assert!(alerts.queue_brief(action, sim.t(), now).is_err());
        f.records[0].waiting_est = Some(7);
        alerts.observe(Some(&f), &sim, now);
        assert_eq!(alerts.queue_brief(action, sim.t(), now).unwrap().waiting, 7);
        assert!(
            alerts
                .queue_brief(action, sim.t(), now + Duration::from_secs(16))
                .is_err()
        );
        for _ in 0..500 {
            sim.step(sim::DT);
        }
        f.link.frame_age_s = 3.0;
        f.forecast.spill_in_s = Some(15.0);
        let notices = alerts.observe(Some(&f), &sim, now);
        assert!(matches!(
            notices.as_slice(),
            [FloorNotice {
                kind: NoticeKind::Check,
                ..
            }]
        ));
        assert!(notices[0].text.contains("50 s") && notices[0].text.contains(&sim.clock()));
        assert!(alerts.queue_brief(action, sim.t(), now).is_err());
    }

    #[test]
    fn pending_notices_coalesce_and_cannot_cross_a_reset_or_site_switch() {
        use crate::state::Inner;
        let mut floor = Inner::new(Space::demo_concourse());
        let mut f = floor.frame();
        f.forecast.spill_in_s = Some(60.0);
        assert!(floor.floor_alerts.update(Some(&f), &floor.sim, Instant::now()));
        f.alert.level = AlertLevel::Alert;
        assert!(floor.floor_alerts.update(Some(&f), &floor.sim, Instant::now()));
        let first = floor.floor_alerts.take_next().unwrap();
        assert!(matches!(first.kind, NoticeKind::Passage));
        assert!(floor.floor_alerts.take_next().is_none());
        f.entrance.los = Los::D;
        assert!(floor.floor_alerts.update(Some(&f), &floor.sim, Instant::now()));
        floor.reset();
        assert!(floor.floor_alerts.take_next().is_none());
        assert!(floor.floor_alerts.update(Some(&f), &floor.sim, Instant::now()));
        floor.set_site(Space::by_id("mall-supermarket").unwrap());
        assert!(floor.floor_alerts.take_next().is_none());
        let mut fresh_site = floor.frame();
        fresh_site.entrance.los = Los::D;
        assert!(floor.floor_alerts.update(Some(&fresh_site), &floor.sim, Instant::now()));
        assert!(
            floor
                .floor_alerts
                .take_next()
                .unwrap()
                .text
                .contains(&floor.sim.space.name)
        );
    }
}
