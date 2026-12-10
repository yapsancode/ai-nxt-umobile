//! The automated line barrier on the simulated floor: how many people the line may hold before it
//! reaches the walkway, holding newcomers back at that number, and letting one checked-in
//! customer join the back of the line. Off by default; with it off nothing here runs.

use super::*;

/// What the barrier needs to know about the line right now.
#[derive(Clone, Debug, PartialEq)]
pub struct GateView {
    /// People standing in any line.
    pub in_line: u32,
    /// People one line holds before it reaches the walkway ([`Sim::line_limit`]).
    pub per_line: u32,
    /// What all open lines hold together: the number the barrier holds at.
    pub hold_at: u32,
    /// Where the barrier stands (the back of the allowed first open line, metres); `None` with no line.
    pub pos: Option<Pt>,
    /// Average seconds one customer takes at the open staffed checkouts.
    pub secs_per_customer: f64,
    /// Staffed checkouts serving now (at least 1).
    pub lanes_open: u32,
}

impl Sim {
    /// Hold newcomers back once the line has `hold` people (`Some(0)` = shut, `None` = no barrier).
    pub fn set_gate_hold(&mut self, hold: Option<u32>) {
        self.ext.gate_hold = hold;
    }

    pub fn gate_hold(&self) -> Option<u32> {
        self.ext.gate_hold
    }

    /// People the barrier has held back so far (they are also in `balked`).
    pub fn gate_held(&self) -> u32 {
        self.ext.gate_held
    }

    /// Staffed checkout indices whose line is in use, one per distinct line.
    fn open_line_tills(&self) -> Vec<usize> {
        let anchor = self.anchor();
        let mut seen: Vec<usize> = vec![];
        let mut out = vec![];
        for (i, till) in self.tills.iter().take(self.layout.n_staffed).enumerate() {
            if (i == anchor || till.open) && !seen.contains(&till.line) {
                seen.push(till.line);
                out.push(i);
            }
        }
        out
    }

    pub fn gate_view(&self) -> GateView {
        let open = self.open_line_tills();
        let per_line = self.line_limit(self.line_mode(), &open);
        let lines = if self.controls.single_line {
            1
        } else {
            open.len().max(1) as u32
        };
        let c = &self.controls;
        let slots = match open.first() {
            Some(_) if c.single_line => self.layout.lane_slots(0, c.barrier, c.reroute, true),
            Some(&i) => self.layout.slots(self.tills[i].line, c.barrier, c.reroute),
            None => vec![],
        };
        let pos = slots.get(per_line.saturating_sub(1) as usize).copied();
        let staffed: Vec<usize> = (0..self.layout.n_staffed)
            .filter(|&i| i == self.anchor() || self.tills[i].open)
            .collect();
        let secs = if staffed.is_empty() {
            self.controls.service_s
        } else {
            staffed.iter().map(|&i| self.till_service_s(i)).sum::<f64>() / staffed.len() as f64
        };
        GateView {
            in_line: self.queue_len() as u32,
            per_line,
            hold_at: per_line * lines,
            pos,
            secs_per_customer: secs,
            lanes_open: self.lanes_open().max(1),
        }
    }

    /// One customer who checked in arrives and goes straight to the back of a line. The barrier's
    /// own hold and the walk-away chance do not apply to them: they were let in.
    pub fn join_line_now(&mut self) -> bool {
        let p = self.entrance_spawn();
        let id = self.spawn(
            p,
            PersonKind::Shopper,
            Goal::Browse {
                spot: p,
                until: 0.0,
                buyer: true,
            },
            1.0,
        );
        self.ext.buyers += 1;
        let Some(idx) = self.agents.iter().position(|a| a.id == id) else {
            return false;
        };
        let line = self.pick_line(idx);
        self.agents[idx].arrived = false;
        if self.layout.buyers_in_store {
            self.agents[idx].goal = Goal::Heading(line);
        } else {
            self.entries.push_back(self.t);
            self.agents[idx].goal = Goal::Queue;
            self.agents[idx].join_t = self.t;
            self.lines[line].push_back(id);
            self.joins.push_back(self.t);
            self.peak_queue = self.peak_queue.max(self.queue_len() as u32);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sim() -> Sim {
        Sim::new(
            Space::demo_concourse(),
            Controls {
                seed: 7,
                ..Controls::default()
            },
        )
    }

    #[test]
    fn the_barrier_is_off_by_default_and_changes_nothing() {
        let (mut a, mut b) = (sim(), sim());
        b.set_gate_hold(None);
        for _ in 0..3000 {
            a.step(DT);
            b.step(DT);
        }
        assert_eq!(a.queue_len(), b.queue_len());
        assert_eq!(a.run_stats().served, b.run_stats().served);
        assert_eq!(a.gate_held(), 0);
    }

    #[test]
    fn a_shut_barrier_holds_every_newcomer() {
        let mut s = sim();
        s.set_gate_hold(Some(0));
        for _ in 0..6000 {
            s.step(DT);
        }
        assert_eq!(s.queue_len(), 0);
        assert!(s.gate_held() > 0);
    }

    #[test]
    fn join_line_now_adds_exactly_one_person_to_the_line_and_ignores_the_hold() {
        let mut s = sim();
        s.set_gate_hold(Some(0));
        let before = s.queue_len();
        assert!(s.join_line_now());
        assert_eq!(s.queue_len(), before + 1);
        assert_eq!(s.gate_held(), 0);
    }

    #[test]
    fn the_view_reports_the_line_limit_and_where_the_barrier_stands() {
        let s = sim();
        let v = s.gate_view();
        assert!(v.hold_at >= 1 && v.per_line >= 1 && v.lanes_open >= 1);
        assert!(v.pos.is_some() && v.secs_per_customer > 0.0);
    }
}
