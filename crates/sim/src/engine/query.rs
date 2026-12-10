//! Read-only accessors on the running floor.

use super::*;

impl Sim {
    pub fn take_history(&mut self) -> Vec<HistoryEvent> {
        std::mem::take(&mut self.history)
    }

    pub fn alert_level(&self) -> AlertLevel {
        self.level
    }

    pub fn forecast(&self) -> &Forecast {
        &self.forecast
    }

    pub fn queue_len(&self) -> usize {
        self.lines.iter().map(|l| l.len()).sum()
    }

    /// Everyone waiting, in every line.
    pub(super) fn waiting_ids(&self) -> impl Iterator<Item = &u32> {
        self.lines.iter().flat_map(|l| l.iter())
    }

    /// Seconds the tills have spent serving so far (summed over tills): customer called to done.
    pub fn busy_s(&self) -> f64 {
        self.busy_s
    }

    /// Staffed checkouts open and serving (self-checkouts are always open and not counted here).
    pub fn lanes_open(&self) -> u32 {
        self.tills
            .iter()
            .filter(|t| t.kind.is_staffed() && self.till_serving(t))
            .count() as u32
    }

    /// Staffed checkouts this site has (the most a plan can staff).
    /// Staffed lanes set open, including one whose cashier is still walking to it.
    pub fn staffed_set_open(&self) -> u32 {
        self.tills.iter().filter(|t| t.kind.is_staffed() && t.open).count() as u32
    }

    pub fn max_tills(&self) -> u32 {
        self.layout.n_staffed.max(1) as u32
    }

    pub fn single_line(&self) -> bool {
        self.controls.single_line
    }

    pub fn site_id(&self) -> &str {
        &self.space.id
    }

    pub fn overlapping(&self) -> bool {
        self.overlap_since.is_some()
    }

    pub fn passage_grade(&self) -> Grade {
        let (i, d) = self
            .win_ema
            .iter()
            .enumerate()
            .fold((0, 0.0), |b, (i, &d)| if d > b.1 { (i, d) } else { b });
        Grade {
            density: d,
            los: Los::from_density(d),
            worst_x: self.win_x.get(i).map(|x| x + 1.0),
        }
    }

    pub fn entrance_grade(&self) -> Grade {
        Grade {
            density: self.entrance_ema,
            los: Los::from_density(self.entrance_ema),
            worst_x: None,
        }
    }

    pub fn worst(&self) -> (Los, Los) {
        (self.worst_passage, self.worst_entrance)
    }

    pub fn waits(&self) -> &[f64] {
        &self.waits
    }

    pub fn abandoned(&self) -> u32 {
        self.abandoned
    }

    /// Wait of everyone still in line right now (for averaging at the end of a horizon).
    pub fn current_waits(&self) -> Vec<f64> {
        self.waiting_ids()
            .filter_map(|id| self.agents.iter().find(|a| a.id == *id))
            .map(|a| self.t - a.join_t)
            .collect()
    }

    /// Compact positions for replays: [x, y, code] with 0 shopper, 1 passer-by, 2 staff, 3 group,
    /// 4 waiting in line.
    pub fn people_codes(&self) -> Vec<[f64; 3]> {
        self.agents
            .iter()
            .map(|a| {
                let code = match (a.kind, a.goal) {
                    (_, Goal::Queue) => 4.0,
                    (PersonKind::Staff, _) => 2.0,
                    (PersonKind::Group, _) => 3.0,
                    (PersonKind::Passer, _) => 1.0,
                    _ => 0.0,
                };
                [
                    (a.pos[0] * 100.0).round() / 100.0,
                    (a.pos[1] * 100.0).round() / 100.0,
                    code,
                ]
            })
            .collect()
    }

    /// Waits of people who joined the line at or after `t0`: served ones plus those still waiting
    /// (time so far). This is the fair comparison between responses; averaging only the people
    /// served would reward a slow till for serving fewer of the long-waiting backlog.
    pub fn waits_of_joiners_since(&self, t0: f64) -> Vec<f64> {
        let mut out: Vec<f64> = self
            .wait_log
            .iter()
            .filter(|(j, _)| *j >= t0)
            .map(|(_, w)| *w)
            .collect();
        out.extend(
            self.waiting_ids()
                .filter_map(|id| self.agents.iter().find(|a| a.id == *id))
                .filter(|a| a.join_t >= t0)
                .map(|a| self.t - a.join_t),
        );
        out
    }

    /// Arrival rate the scenario is generating right now (per min).
    pub fn demand_per_min(&self) -> f64 {
        self.demand_at(self.t)
    }

    /// One line per till: state, who it is serving and how far they are from the till (debugging aid).
    pub fn debug_tills(&self) -> String {
        let mut out = String::new();
        for (i, t) in self.tills.iter().enumerate() {
            let who = t.busy.and_then(|id| self.agents.iter().find(|a| a.id == id));
            out += &format!(
                "checkout {} open={} serving={} line={} busy={}\n",
                i + 1,
                t.open,
                self.till_serving(t),
                self.lines[t.line].len(),
                who.map(|a| format!(
                    "{:?} d={:.2} stuck={:.1} end_in={:.1}",
                    a.goal,
                    dist(a.pos, self.layout.lanes[i]),
                    a.stuck_s,
                    a.service_end - self.t
                ))
                .unwrap_or("-".into())
            );
        }
        out
    }
}
