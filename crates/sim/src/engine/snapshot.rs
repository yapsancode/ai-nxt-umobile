//! Snapshot and zone records for the dashboard and the API.

use super::*;

impl Sim {
    pub fn snapshot(&self) -> Snapshot {
        let people = self
            .agents
            .iter()
            .map(|a| Person {
                id: a.id,
                x: (a.pos[0] * 100.0).round() / 100.0,
                y: (a.pos[1] * 100.0).round() / 100.0,
                kind: a.kind,
                state: match a.goal {
                    Goal::Queue if a.arrived => PersonState::Queuing,
                    Goal::Queue => PersonState::Walking,
                    Goal::Serving(_) => PersonState::Serving,
                    _ if a.speed < 0.1 => PersonState::Standing,
                    _ => PersonState::Walking,
                },
            })
            .collect();
        let q = self.queue_len() as u32;
        let cap = self.capacity_per_min().max(0.1);
        let lanes = self
            .tills
            .iter()
            .enumerate()
            .map(|(i, t)| LaneInfo {
                id: self.layout.lane_ids[i].clone(),
                label: self.layout.lane_label(i),
                kind: t.kind,
                open: t.open,
                serving: self.till_serving(t),
                busy: t.busy.is_some(),
                queue: self.lines[t.line].len() as u32,
                service_s: (self.till_service_s(i) * 10.0).round() / 10.0,
                busy_pct: if self.till_serving(t) {
                    self.busy_pct(i).round()
                } else {
                    0.0
                },
            })
            .collect();
        Snapshot {
            site_id: self.space.id.clone(),
            t: self.t,
            clock: self.clock(),
            people,
            lanes_open: self.lanes_open(),
            lanes,
            barrier: self.controls.barrier,
            reroute: self.controls.reroute,
            records: self.records(),
            passage: self.passage_grade(),
            entrance: self.entrance_grade(),
            alert: self.alert.clone(),
            forecast: self.forecast.clone(),
            queue: QueueInfo {
                length: q,
                est_wait_s: (q as f64 / cap * 60.0).round(),
                abandoned: self.abandoned,
            },
            trend: self.trend.iter().cloned().collect(),
            heat: Heat {
                cell_m: 0.5,
                cols: self.heat_cols,
                rows: self.heat_rows,
                values: self.heat.iter().map(|v| (v * 100.0).round() / 100.0).collect(),
            },
            staffing: self.staffing_advice().cloned(),
        }
    }

    // ----- internals --------------------------------------------------------------------------

    pub(super) fn records(&self) -> Vec<ZoneRecord> {
        let t = self.t;
        let m0 = clock_hm(t);
        let m1 = clock_hm(t + 60.0 - (START_CLOCK_S + t) % 60.0);
        let window = format!("{m0}-{m1}");
        let frame_ts = format!("{}.{}", self.clock(), ((t * 10.0) as i64 % 10).abs());
        let joins =
            count_since(&self.joins, t, 60.0_f64.min(t.max(1.0))) * if t < 60.0 { 60.0 / t.max(1.0) } else { 1.0 };
        let passes =
            count_since(&self.passes, t, 60.0_f64.min(t.max(1.0))) * if t < 60.0 { 60.0 / t.max(1.0) } else { 1.0 };
        let entries =
            count_since(&self.entries, t, 60.0_f64.min(t.max(1.0))) * if t < 60.0 { 60.0 / t.max(1.0) } else { 1.0 };
        let (group_n, _, _) = self.stationary_group_in_passage();
        let in_entry_still = self
            .agents
            .iter()
            .filter(|a| self.layout.in_entry(a.pos) && a.still_s > 3.0)
            .count();
        let overlap_win = self.overlap_window.1.round();
        let q = self.queue_len();
        let base_conf = (0.95 - 0.01 * (q as f64 - 8.0).max(0.0)).max(0.7);
        let round1 = |v: f64| (v * 10.0).round() / 10.0;
        let (status, age, conf, waiting, arrivals, passing) = match self.camera_age() {
            Some(age) if age < 15.0 => (
                RecordStatus::Uncertain,
                age,
                0.5,
                self.frozen.waiting,
                self.frozen.arrivals,
                self.frozen.passing,
            ),
            Some(age) => (RecordStatus::Unknown, age, 0.2, None, None, None),
            None => (
                RecordStatus::Ok,
                0.3,
                base_conf,
                Some(q as u32),
                Some(round1(joins)),
                Some(round1(passes)),
            ),
        };
        let spilled = self
            .waiting_ids()
            .filter(|id| {
                self.agents
                    .iter()
                    .any(|a| a.id == **id && self.layout.in_passage(a.pos))
            })
            .count();
        vec![
            ZoneRecord {
                window: window.clone(),
                zone: self.layout.queue_zone_id.clone(),
                waiting_est: waiting,
                arrivals_per_min: arrivals,
                passing_per_min: passing,
                passage_overlap_s: overlap_win,
                frame_ts: frame_ts.clone(),
                confidence: (conf * 100.0_f64).round() / 100.0,
                status,
                last_obs_age_s: (age * 10.0).round() / 10.0,
            },
            ZoneRecord {
                window: window.clone(),
                zone: self.layout.passage_zone_id.clone(),
                waiting_est: if status == RecordStatus::Unknown {
                    None
                } else {
                    Some((group_n + spilled) as u32)
                },
                arrivals_per_min: if status == RecordStatus::Unknown {
                    None
                } else {
                    Some(round1(passes))
                },
                passing_per_min: if status == RecordStatus::Unknown {
                    None
                } else {
                    Some(round1(passes))
                },
                passage_overlap_s: overlap_win,
                frame_ts: frame_ts.clone(),
                confidence: (conf * 100.0_f64).round() / 100.0,
                status,
                last_obs_age_s: (age * 10.0).round() / 10.0,
            },
            ZoneRecord {
                window,
                zone: self.layout.entry_zone_id.clone(),
                waiting_est: Some(in_entry_still as u32),
                arrivals_per_min: Some(round1(entries)),
                passing_per_min: Some(round1(entries)),
                passage_overlap_s: 0.0,
                frame_ts,
                confidence: 0.93,
                status: RecordStatus::Ok,
                last_obs_age_s: 0.3,
            },
        ]
    }
}
