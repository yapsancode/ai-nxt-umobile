//! What the camera would measure: density, forecast, heat.

use super::*;

impl Sim {
    pub(super) fn measure(&mut self, dt: f64) {
        let t = self.t;
        let gate = self.layout.gate_x;
        let ax = self.layout.passage_axis;
        for a in &self.agents {
            if (a.prev_x - gate) * (a.pos[ax] - gate) < 0.0 && self.layout.in_passage(a.pos) {
                self.passes.push_back(t);
            }
        }
        for q in [&mut self.joins, &mut self.passes, &mut self.entries] {
            while q.front().is_some_and(|&x| x < t - 180.0) {
                q.pop_front();
            }
        }
        // passage: people per m² in 2 × 2 m windows, smoothed over DENSITY_TAU
        let depth = self.layout.passage_across().max(0.5);
        let alpha = (dt / DENSITY_TAU).min(1.0);
        let in_passage: Vec<f64> = self
            .agents
            .iter()
            .filter(|a| self.layout.in_passage(a.pos))
            .map(|a| a.pos[ax])
            .collect();
        for (k, x0) in self.win_x.iter().enumerate() {
            let n = in_passage.iter().filter(|&&x| x >= *x0 && x < x0 + 2.0).count();
            let inst = n as f64 / (2.0 * depth);
            self.win_ema[k] += alpha * (inst - self.win_ema[k]);
        }
        let entry_area = area(&self.layout.entry).max(0.5);
        let n_entry = self.agents.iter().filter(|a| self.layout.in_entry(a.pos)).count();
        self.entrance_ema += alpha * (n_entry as f64 / entry_area - self.entrance_ema);
        let pg = self.passage_grade();
        if pg.los >= Los::D {
            self.blocked_s += dt;
        }
        self.worst_passage = self.worst_passage.max(pg.los);
        self.worst_entrance = self.worst_entrance.max(self.entrance_grade().los);
        // queue ∩ passage overlap: someone standing in the line inside the passage
        let overlapping = self.waiting_ids().any(|id| {
            self.agents
                .iter()
                .any(|a| a.id == *id && a.arrived && self.layout.in_passage(a.pos))
        });
        match (overlapping, self.overlap_since) {
            (true, None) => self.overlap_since = Some(t),
            (false, Some(_)) => self.overlap_since = None,
            _ => {}
        }
        let minute = ((START_CLOCK_S + t) / 60.0).floor() as i64;
        if self.overlap_window.0 != minute {
            self.overlap_window = (minute, 0.0);
        }
        if overlapping {
            self.overlap_window.1 += dt;
        }
        if let Some((_, until)) = self.camera_down
            && t >= until
        {
            self.camera_down = None;
            self.log("scenario", "Camera cam2 frames restored".into());
        }
    }

    pub(super) fn camera_age(&self) -> Option<f64> {
        self.camera_down.map(|(since, _)| self.t - since)
    }

    pub(super) fn update_forecast(&mut self) {
        let lam = count_since(&self.joins, self.t, 120.0).max(0.0) / 2.0;
        let lam = if self.t < 120.0 {
            count_since(&self.joins, self.t, self.t.max(1.0)) / (self.t.max(30.0) / 60.0)
        } else {
            lam
        };
        let mu = self.capacity_per_min();
        let q = self.queue_len() as f64;
        let q3 = (q + (lam - mu) * 3.0).max(0.0);
        let cap = self.line_capacity() as f64;
        let spill_in_s = if self.overlapping() || q >= cap {
            Some(0.0)
        } else if lam > mu + 0.2 {
            Some((cap - q) / (lam - mu) * 60.0)
        } else {
            None
        };
        let spilled = (q3 - cap).max(0.0);
        let base = if self.overlapping() {
            0.12
        } else {
            self.passage_grade().density
        };
        // a person adds less density the wider the walkway (calibrated on the 2 m concourse passage)
        let width_k = 2.0 / self.layout.passage_across().max(0.5);
        let d3 = base + (spilled * width_k).min(3.4) / 4.0 + if spilled > 18.0 { 0.5 } else { 0.0 };
        self.forecast = Forecast {
            arrivals_per_min: (lam * 10.0).round() / 10.0,
            capacity_per_min: (mu * 10.0).round() / 10.0,
            queue_now: q as u32,
            queue_in_3min: (q3 * 10.0).round() / 10.0,
            spill_in_s: spill_in_s.map(|s| s.round()),
            passage_los_in_3min: Los::from_density(d3),
        };
    }

    pub(super) fn stationary_group_in_passage(&self) -> (usize, f64, f64) {
        let in_line: std::collections::HashSet<u32> = self.waiting_ids().copied().collect();
        let still: Vec<&Agent> = self
            .agents
            .iter()
            .filter(|a| !in_line.contains(&a.id) && a.still_s > 8.0 && self.layout.in_passage(a.pos))
            .collect();
        let dur = still.iter().map(|a| a.still_s).fold(0.0, f64::max);
        let x = if still.is_empty() {
            0.0
        } else {
            still.iter().map(|a| a.pos[self.layout.passage_axis]).sum::<f64>() / still.len() as f64
        };
        (still.len(), dur, x)
    }

    pub(super) fn update_heat(&mut self, dt: f64) {
        let sigma = 0.5;
        let norm = 1.0 / (std::f64::consts::TAU * sigma * sigma);
        let mut inst = vec![0.0; self.heat.len()];
        let (cols, rows) = (self.heat_cols, self.heat_rows);
        for a in &self.agents {
            if a.kind == PersonKind::Staff {
                continue;
            }
            let (cx, cy) = ((a.pos[0] / 0.5) as i64, (a.pos[1] / 0.5) as i64);
            for r in (cy - 3).max(0)..=(cy + 3).min(rows as i64 - 1) {
                for c in (cx - 3).max(0)..=(cx + 3).min(cols as i64 - 1) {
                    let px = (c as f64 + 0.5) * 0.5;
                    let py = (r as f64 + 0.5) * 0.5;
                    let d2 = (px - a.pos[0]).powi(2) + (py - a.pos[1]).powi(2);
                    inst[r as usize * cols + c as usize] += norm * libm::exp(-d2 / (2.0 * sigma * sigma));
                }
            }
        }
        let alpha = (dt / 6.0).min(1.0);
        for (h, v) in self.heat.iter_mut().zip(inst) {
            *h += alpha * (v - *h);
        }
    }
}
