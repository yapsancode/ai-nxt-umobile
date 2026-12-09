//! The rules: which observations become a floor notice (blockage, forecast, clearance, check).

use super::*;
use crate::staff_brief::{duration_words, forecast_duration, people_waiting};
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
        let names = [sim.layout.queue_name.as_str(), "Walkway", "Entrance"];
        let mut affected = Vec::new();
        for (i, z) in zones.iter().enumerate().filter(|(_, z)| z.check) {
            self.check_reported[i] = true;
            let name = names[i];
            affected.push(match z.age_s {
                Some(age) => format!("{name} — last update {} ago", duration_words(age)),
                None => format!("{name} — no reading available"),
            });
        }
        let cause = if link_gap {
            "The simulated connection hasn’t delivered a fresh count."
        } else {
            "The counts for these areas are missing or out of date."
        };
        Some(FloorNotice::new(
            NoticeKind::Check,
            "Please check the floor in person".into(),
            format!("{cause}\n{}", affected.join("\n")),
            sim,
            clock,
        ))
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
        let mut notice = |kind, lead, details| messages.push(FloorNotice::new(kind, lead, details, sim, &f.clock));

        let passage_blocked = queue.fresh && passage.fresh && f.alert.level >= AlertLevel::Alert;
        let entrance_blocked = entrance.fresh && f.entrance.los >= Los::D;
        let new_passage = passage_blocked && !self.passage_reported;
        let new_entrance = entrance_blocked && !self.entrance_reported;
        if new_passage || new_entrance {
            let (kind, headline, action) = match (new_passage, new_entrance) {
                (true, true) => (
                    NoticeKind::BothBlocked,
                    "The queue is blocking the walkway and the entrance is crowded",
                    "Please check whether people can get through both areas.",
                ),
                (true, false) => (
                    NoticeKind::Passage,
                    "The queue is blocking the walkway",
                    "Please check whether people can get past the end of the line.",
                ),
                _ => (
                    NoticeKind::Entrance,
                    "The entrance is crowded",
                    "Please check whether people can get through the entrance.",
                ),
            };
            let mut body = headline.to_string();
            if new_passage && f.alert.overlap_s > 0.0 {
                body.push_str(&format!(
                    "\nThe line at {} has been in the walkway for {}.",
                    sim.layout.queue_name,
                    duration_words(f.alert.overlap_s)
                ));
            }
            notice(kind, action.into(), body);
            self.passage_reported |= new_passage;
            self.entrance_reported |= new_entrance;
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
                "All clear".into(),
                format!(
                    "The walkway and entrance have both been clear for at least {}.",
                    duration_words(STABLE_S)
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
        } else if let Some(seconds) = spill.filter(|_| all_fresh && !incident && !self.forecast_reported)
            && let Some((waiting, _)) = &self.last_queue
        {
            let outlook = if seconds < 1.0 {
                "The line may already be at the edge of the walkway.".to_owned()
            } else {
                format!(
                    "At this pace, the line could reach the walkway in about {}.",
                    forecast_duration(seconds)
                )
            };
            let open_now = if seconds > 0.0 && clear && f.passage.los <= Los::B && f.entrance.los <= Los::B {
                " The walkway and entrance are clear for now."
            } else {
                ""
            };
            notice(
                NoticeKind::Forecast,
                format!("Keep an eye on the line at {}", sim.layout.queue_name),
                format!("{}{open_now}\n{outlook}", people_waiting(*waiting)),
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
