//! The alert state machine (watch / review / alert / cleared).

use super::*;

impl Sim {
    pub(super) fn update_alert(&mut self) {
        let pg = self.passage_grade();
        let q = self.queue_len();
        let streak = self.overlap_since.map(|s| self.t - s).unwrap_or(0.0);
        let growth = self.forecast.arrivals_per_min - self.forecast.capacity_per_min;
        let (group_n, group_s, group_x) = self.stationary_group_in_passage();
        let cam_age = self.camera_age();
        let los_txt = format!("LOS {} ({:.2} p/m²)", pg.los.letter(), pg.density);
        let trend = if growth > 0.5 {
            format!("growing +{growth:.0}/min")
        } else if growth < -0.5 {
            format!("shrinking {growth:.0}/min")
        } else {
            "steady".into()
        };
        let (level, title, reason, confidence): (AlertLevel, String, String, f64) = if let Some(age) = cam_age {
            let lvl = if pg.los >= Los::D || self.overlapping() {
                AlertLevel::Review
            } else {
                AlertLevel::Watch
            };
            (
                lvl,
                format!("Data uncertain at {}", self.layout.queue_name),
                format!(
                    "Camera cam2 has sent no fresh frames for {age:.0} s. Last count: {} waiting. Ask the floor team to confirm before acting.",
                    self.frozen.waiting.map(|w| w.to_string()).unwrap_or("unknown".into())
                ),
                if age < 15.0 { 0.5 } else { 0.2 },
            )
        } else if self.overlapping() && (pg.los >= Los::D || streak >= 10.0) {
            let lvl = if pg.los >= Los::E {
                AlertLevel::Critical
            } else {
                AlertLevel::Alert
            };
            (
                lvl,
                "Queue is blocking the passage".into(),
                format!(
                    "The {} line crossed into the passage {streak:.0} s ago. Passage {los_txt}; {q} waiting, {trend}.",
                    self.layout.queue_name
                ),
                (0.95 - 0.01 * (q as f64 - 8.0).max(0.0)).max(0.7),
            )
        } else if group_n >= 3 && group_s > 10.0 {
            (
                AlertLevel::Review,
                "Stationary group in the passage".into(),
                format!(
                    "{group_n} people standing still near x = {group_x:.0} m for {group_s:.0} s, not connected to the {} line. Check on site before acting.",
                    self.layout.lane_noun()
                ),
                0.7,
            )
        } else if self.overlapping() {
            (
                AlertLevel::Watch,
                "Queue reaching the passage".into(),
                format!("The line touched the passage {streak:.0} s ago. Passage {los_txt}; {q} waiting, {trend}."),
                0.85,
            )
        } else if let Some(s) = self.forecast.spill_in_s.filter(|s| *s < 180.0) {
            (
                AlertLevel::Watch,
                if s < 1.0 {
                    "Queue at the edge of the passage".to_string()
                } else {
                    format!("Queue forecast to reach the passage in ~{}", mmss(s))
                },
                format!(
                    "Arrivals {:.0}/min vs capacity {:.0}/min; {q} waiting. Passage forecast LOS {} in 3 min.",
                    self.forecast.arrivals_per_min,
                    self.forecast.capacity_per_min,
                    self.forecast.passage_los_in_3min.letter()
                ),
                0.8,
            )
        } else if pg.los >= Los::C {
            (
                AlertLevel::Watch,
                "Passage busy".into(),
                format!(
                    "Passage {los_txt}; the {} line is inside its zone, so this is through-traffic.",
                    self.layout.lane_noun()
                ),
                0.85,
            )
        } else {
            (
                AlertLevel::Ok,
                "Flow normal".into(),
                format!("Line inside its zone ({q} waiting); passage {los_txt}."),
                0.92,
            )
        };
        // upgrade at once; downgrade only after 10 s at the lower level (no flapping)
        let switch = if level > self.level {
            true
        } else if level < self.level {
            let since = *self.lower_since.get_or_insert(self.t);
            self.t - since >= 10.0
        } else {
            self.lower_since = None;
            false
        };
        if switch {
            let old = self.level;
            self.level = level;
            self.lower_since = None;
            self.level_since = if level == AlertLevel::Ok { None } else { Some(self.t) };
            let kind = match level {
                AlertLevel::Review => "review",
                AlertLevel::Ok => "check",
                _ => "alert",
            };
            // log category changes only (Alert <-> Critical is the same story)
            let cat = |l: AlertLevel| if l >= AlertLevel::Alert { AlertLevel::Alert } else { l };
            if cat(old) != cat(level) {
                let text = if level == AlertLevel::Ok {
                    format!("Cleared: {reason}")
                } else {
                    format!("{title}: {reason}")
                };
                self.log(kind, text);
            }
        }
        if level == self.level || switch {
            self.alert.title = title;
            self.alert.reason = reason;
        }
        self.alert.level = self.level;
        self.alert.since = self.level_since.map(clock_of);
        self.alert.overlap_s = streak.round();
        self.alert.confidence = confidence;
        self.alert.frame_age_s = cam_age.unwrap_or(0.3);
    }
}
