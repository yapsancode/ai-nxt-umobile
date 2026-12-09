//! The checkouts: capacity, service times, calling the next customer.

use super::*;

impl Sim {
    pub(super) fn till_serving(&self, t: &Till) -> bool {
        t.open && self.t >= t.break_until
    }

    pub(super) fn capacity_per_min(&self) -> f64 {
        self.tills
            .iter()
            .enumerate()
            .filter(|(_, t)| self.till_serving(t))
            .map(|(i, _)| 60.0 / self.till_service_s(i).max(1.0))
            .sum()
    }

    /// What the open checkouts could serve per minute if nobody were on a break: the staffed ones open
    /// (at least one) plus the self-checkouts.
    pub fn nominal_capacity_per_min(&self) -> f64 {
        let open: Vec<usize> = (0..self.layout.n_staffed)
            .filter(|&i| self.till_serving(&self.tills[i]))
            .collect();
        let staffed: f64 = if open.is_empty() {
            60.0 / self.till_service_s(0).max(1.0)
        } else {
            open.iter().map(|&i| 60.0 / self.till_service_s(i).max(1.0)).sum()
        };
        let selfs: f64 = (self.layout.n_staffed..self.layout.kinds.len())
            .map(|i| 60.0 / self.till_service_s(i).max(1.0))
            .sum();
        staffed + selfs
    }

    /// What the checkouts the supervisor wants open could serve per minute once their cashiers are at
    /// them (the self-checkouts always count). `nominal_capacity_per_min` counts only those serving now.
    pub fn planned_capacity_per_min(&self) -> f64 {
        (0..self.layout.kinds.len())
            .filter(|&i| {
                self.layout.kinds[i].is_self_service() || self.controls.staffed_open.get(i).copied().unwrap_or(i == 0)
            })
            .map(|i| 60.0 / self.till_service_s(i).max(1.0))
            .sum()
    }

    /// Mean service time of a checkout kind (s): self-checkouts are slower per customer.
    pub(super) fn service_mean(&self, kind: LaneKind) -> f64 {
        if kind.is_self_service() {
            self.controls.service_s * self.layout.self_factor
        } else {
            self.controls.service_s
        }
    }

    /// Average seconds per customer at checkout `i` (its own setting, else the default for its kind).
    pub fn till_service_s(&self, i: usize) -> f64 {
        let own = self.controls.service_each.get(i).copied().flatten();
        own.unwrap_or_else(|| self.service_mean(self.layout.kinds.get(i).copied().unwrap_or(LaneKind::Staffed)))
    }

    pub(super) fn update_tills(&mut self) {
        for i in 0..self.layout.n_staffed {
            // staff arrived → 10 s to log in and open
            if self.tills[i].wanted && !self.tills[i].open {
                if let Some(at) = self.tills[i].opens_at {
                    if self.t >= at {
                        self.tills[i].open = true;
                        self.tills[i].opens_at = None;
                        let moved = if self.controls.single_line {
                            0
                        } else {
                            self.balance_lines(i)
                        };
                        let cap = self.layout.lane_label(i);
                        let text = if self.controls.single_line {
                            format!("{cap} open; it draws from the shared line")
                        } else {
                            format!("{cap} open; {moved} people moved from the back of the line")
                        };
                        self.log("dispatch", text);
                        let task_ids = std::mem::take(&mut self.tills[i].opening_tasks);
                        self.schedule_checks(&format!("Open {cap}"), task_ids);
                    }
                } else if let Some(sid) = self.tills[i].staff {
                    let post = self.layout.staff_posts[i];
                    if self.agents.iter().any(|a| a.id == sid && dist(a.pos, post) < 0.4) {
                        self.tills[i].opens_at = Some(self.t + 10.0);
                    }
                }
            }
            // closed and idle → staff leaves
            if !self.tills[i].wanted
                && !self.tills[i].open
                && self.tills[i].busy.is_none()
                && let Some(sid) = self.tills[i].staff.take()
                && let Some(a) = self.agents.iter_mut().find(|a| a.id == sid)
            {
                a.goal = Goal::StaffLeave;
            }
        }
    }

    /// Next customer for a free till: its own line, else the head of another staffed line whose
    /// till is away or whose line has more than one waiting.
    pub(super) fn steal_from(&mut self, i: usize) -> Option<u32> {
        if !self.tills[i].kind.is_staffed() {
            return None;
        }
        let own = self.tills[i].line;
        let mut best: Option<(usize, usize)> = None;
        let express = self.controls.behaviour.express_on();
        for j in 0..self.layout.n_staffed {
            let line = self.tills[j].line;
            if line == own {
                continue;
            }
            let len = self.lines[line].len();
            if len == 0 || (self.till_serving(&self.tills[j]) && len <= 1) {
                continue;
            }
            // an express lane only takes small baskets from the front of another line
            if express
                && let Some(&front) = self.lines[line].front()
                && let Some(a) = self.agents.iter().find(|a| a.id == front)
                && !self.lane_allowed(i, a.items)
            {
                continue;
            }
            if best.is_none_or(|(_, l)| len > l) {
                best = Some((line, len));
            }
        }
        best.and_then(|(line, _)| self.lines[line].pop_front())
    }

    /// A called customer who still hasn't reached the checkout two minutes after their service
    /// should have ended is wedged (they shuffle in the crowd, so they never count as stuck, and the
    /// checkout waits for them forever). Free the checkout and put them at the front of another open
    /// line. Never fires in a normal run, so seeded results only change where a checkout froze.
    fn release_wedged(&mut self) {
        const OVERDUE_S: f64 = 120.0;
        for i in 0..self.tills.len() {
            let Some(id) = self.tills[i].busy else { continue };
            let Some(k) = self.agents.iter().position(|a| a.id == id) else {
                // the customer left the floor: nobody to wait for
                self.tills[i].busy = None;
                continue;
            };
            let a = &self.agents[k];
            if a.goal != Goal::ToTill(i) || self.t < a.service_end + OVERDUE_S {
                continue;
            }
            self.tills[i].busy = None;
            let own = self.tills[i].line;
            let line = (0..self.layout.n_staffed)
                .filter(|&j| j != i && self.till_serving(&self.tills[j]))
                .map(|j| self.tills[j].line)
                .min_by_key(|&l| self.lines[l].len())
                .unwrap_or(own);
            self.lines[line].push_front(id);
            let a = &mut self.agents[k];
            a.goal = Goal::Queue;
            a.arrived = false;
            a.stuck_s = 0.0;
        }
    }

    pub(super) fn assign_tills(&mut self) {
        self.release_wedged();
        for i in 0..self.tills.len() {
            if !self.till_serving(&self.tills[i]) || self.tills[i].busy.is_some() {
                continue;
            }
            if let Some(id) = self.tills[i].clearing {
                let at_till = self
                    .agents
                    .iter()
                    .any(|a| a.id == id && dist(a.pos, self.layout.lanes[i]) < 0.9);
                if at_till {
                    continue;
                }
                self.tills[i].clearing = None;
            }
            let own = self.tills[i].line;
            let id = match self.lines[own].pop_front() {
                Some(id) => id,
                None => match self.steal_from(i) {
                    Some(id) => id,
                    None => continue,
                },
            };
            self.tills[i].busy = Some(id);
            let t = self.t;
            // the service clock starts when the till calls the customer (walking up is part of it)
            let mean = self.till_service_s(i) * self.service_factor(id, i);
            let mut service = self.rng.gamma_int(4, mean).max(2.0);
            service += self.assist_extra(i);
            self.busy_s += service;
            if let Some(a) = self.agents.iter_mut().find(|a| a.id == id) {
                self.waits.push(t - a.join_t);
                self.wait_log.push((a.join_t, t - a.join_t));
                a.goal = Goal::ToTill(i);
                a.arrived = false;
                a.service_end = t + service;
            }
        }
    }
}
