//! The rules: which observations become a floor notice (blockage, forecast, clearance, check).

use super::*;
use crate::state::Frame;
use proto::{AlertLevel, Los};

impl FloorAlerts {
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

    pub(super) fn observe(&mut self, frame: Option<&Frame>, sim: &Sim, now: Instant) -> Vec<FloorNotice> {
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
