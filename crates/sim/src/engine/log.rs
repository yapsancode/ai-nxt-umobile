//! History log and the scheduled before/after checks.

use super::*;

impl Sim {
    pub(super) fn log(&mut self, kind: &str, text: String) {
        let (p, e) = (self.passage_grade().los, self.entrance_grade().los);
        self.history.push(HistoryEvent {
            clock: self.clock(),
            t: self.t,
            kind: kind.into(),
            text,
            passage_los: Some(p),
            entrance_los: Some(e),
            task_check: None,
        });
    }

    pub(super) fn schedule_checks(&mut self, what: &str, mut task_ids: Vec<u32>) {
        let (p, e) = (self.passage_grade().los, self.entrance_grade().los);
        for dt in [60.0, 180.0] {
            self.checks.push(ScheduledCheck {
                at: self.t + dt,
                action: what.to_string(),
                passage_before: p,
                entrance_before: e,
                // The task keeps the one-minute result; the three-minute follow-up stays in history.
                task_ids: std::mem::take(&mut task_ids),
            });
        }
    }

    pub(super) fn run_checks(&mut self) {
        let due: Vec<_> = self.checks.extract_if(.., |c| c.at <= self.t).collect();
        for check in due {
            let (what, p0, e0) = (check.action, check.passage_before, check.entrance_before);
            let records = self.records();
            let usable = |id: &str| {
                records
                    .iter()
                    .any(|r| r.zone == id && r.status == RecordStatus::Ok && r.last_obs_age_s <= 30.0)
            };
            let passage = usable(&self.layout.passage_zone_id).then(|| self.passage_grade());
            let entrance = usable(&self.layout.entry_zone_id).then(|| self.entrance_grade());
            let (p, e) = (passage.as_ref().map(|g| g.los), entrance.as_ref().map(|g| g.los));
            let passage_text = passage.as_ref().map_or_else(
                || "passage reading unavailable".to_string(),
                |g| {
                    format!(
                        "passage LOS {} ({:.2} p/m², was {})",
                        g.los.letter(),
                        g.density,
                        p0.letter()
                    )
                },
            );
            let entrance_text = e.map_or_else(
                || "entrance reading unavailable".to_string(),
                |los| format!("entrance LOS {} (was {})", los.letter(), e0.letter()),
            );
            let mut text = format!("Check after \"{what}\": {passage_text} · {entrance_text}");
            if let (Some(p), Some(e)) = (p, e) {
                if e > e0 && e >= Los::C {
                    text.push_str(". Blockage has shifted toward the entrance");
                } else if p < Los::D && e < Los::D {
                    text.push_str(". Passage and entrance clear");
                }
            }
            let clock = self.clock();
            self.history.push(HistoryEvent {
                task_check: (!check.task_ids.is_empty()).then(|| TaskRouteCheck {
                    task_ids: check.task_ids,
                    checked_at: clock.clone(),
                    passage,
                    entrance,
                }),
                t: self.t,
                clock,
                kind: "check".into(),
                text,
                passage_los: p,
                entrance_los: e,
            });
        }
    }
}
