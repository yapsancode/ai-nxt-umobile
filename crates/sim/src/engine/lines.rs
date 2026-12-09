//! Queue lines: which line a customer picks, slots in the line, giving up.

use super::*;

impl Sim {
    /// The shortest line among the open staffed checkouts (ties: the lowest-numbered).
    pub(super) fn shortest_open_line(&self) -> Option<usize> {
        self.shortest_open_line_for(0)
    }

    /// The shortest open line a person with `items` in the basket may join (express lanes take
    /// small baskets only; when none is allowed, any open line).
    pub(super) fn shortest_open_line_for(&self, items: u32) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        let anchor = self.anchor();
        let express = self.controls.behaviour.express_on();
        for i in 0..self.layout.n_staffed {
            if (i == anchor || self.tills[i].open) && (!express || self.lane_allowed(i, items)) {
                let line = self.tills[i].line;
                let len = self.lines[line].len();
                if best.is_none_or(|(_, l)| len < l) {
                    best = Some((line, len));
                }
            }
        }
        if best.is_none() && express {
            return self.shortest_open_line_any();
        }
        best.map(|(line, _)| line)
    }

    fn shortest_open_line_any(&self) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        let anchor = self.anchor();
        for i in 0..self.layout.n_staffed {
            if i == anchor || self.tills[i].open {
                let line = self.tills[i].line;
                let len = self.lines[line].len();
                if best.is_none_or(|(_, l)| len < l) {
                    best = Some((line, len));
                }
            }
        }
        best.map(|(line, _)| line)
    }

    /// Queue length above which newcomers may walk out instead of joining.
    pub(super) fn abandon_limit(&self) -> usize {
        self.layout.abandon_fixed.unwrap_or_else(|| self.line_capacity() + 14)
    }

    /// Pick a line for a shopper who is ready to pay: some choose a self-checkout, the rest the
    /// shortest open staffed line.
    pub(super) fn pick_line(&mut self, idx: usize) -> usize {
        let (items, pref) = (self.agents[idx].items, self.agents[idx].pref);
        // booked at a desk: that desk's line
        if let Some(i) = pref
            && self.line_usable(self.tills[i].line)
        {
            return self.tills[i].line;
        }
        let self_line = self.layout.n_staffed;
        if self.layout.has_self()
            && self.rng.chance(self.self_share_now())
            && self.lines[self_line].len() < 12
            && self.self_serving()
        {
            self_line
        } else {
            self.shortest_open_line_for(items).unwrap_or(0)
        }
    }

    /// Does a line still have an open till drawing from it?
    pub(super) fn line_usable(&self, line: usize) -> bool {
        let anchor = self.anchor();
        self.tills
            .iter()
            .enumerate()
            .any(|(i, t)| t.line == line && (t.open || i == anchor || t.kind.is_self_service()))
    }

    /// A shopper is ready to pay: join the line now, or head for the back of it.
    pub(super) fn start_queueing(&mut self, idx: usize) {
        if self.balks(idx) {
            return;
        }
        if self.layout.buyers_in_store {
            let line = self.pick_line(idx);
            self.agents[idx].goal = Goal::Heading(line);
            self.agents[idx].arrived = false;
        } else {
            self.join_queue(idx, None);
        }
    }

    pub(super) fn join_queue(&mut self, idx: usize, preferred: Option<usize>) {
        if self.queue_len() > self.abandon_limit() && self.rng.chance(ABANDON_P) {
            self.abandoned += 1;
            let to = self.layout.entrance_out;
            self.agents[idx].goal = Goal::Exit(to);
            return;
        }
        self.agents[idx].goal = Goal::Queue;
        self.agents[idx].join_t = self.t;
        self.agents[idx].arrived = false;
        let line = match preferred {
            Some(l) if self.line_usable(l) => l,
            Some(_) => self.shortest_open_line().unwrap_or(0),
            None => self.pick_line(idx),
        };
        self.lines[line].push_back(self.agents[idx].id);
        self.joins.push_back(self.t);
        self.peak_queue = self.peak_queue.max(self.queue_len() as u32);
    }

    /// When another till opens, people at the back of the longest lines move to the new one.
    pub(super) fn balance_lines(&mut self, new: usize) -> usize {
        let nl = self.tills[new].line;
        let anchor = self.anchor();
        let mut moved = 0;
        loop {
            let mut src: Option<(usize, usize)> = None;
            for j in 0..self.layout.n_staffed {
                let line = self.tills[j].line;
                if j == new || line == nl || !(j == anchor || self.tills[j].open) {
                    continue;
                }
                let len = self.lines[line].len();
                if src.is_none_or(|(_, l)| len > l) {
                    src = Some((line, len));
                }
            }
            let Some((line, len)) = src else { break };
            if len <= self.lines[nl].len() + 1 {
                break;
            }
            let Some(id) = self.lines[line].pop_back() else { break };
            self.lines[nl].push_back(id);
            moved += 1;
        }
        moved
    }

    pub(super) fn slot_for(&self, line: usize, rank: usize) -> Pt {
        let lane = &self.slots[line];
        if rank < lane.len() {
            return lane[rank];
        }
        if self.layout.shares_spill(line) && !self.spill.is_empty() {
            // beyond the lane: the staffed lines share one overflow route, in line order
            let before: usize = (0..line)
                .filter(|&j| self.layout.shares_spill(j))
                .map(|j| self.lines[j].len().saturating_sub(self.slots[j].len()))
                .sum();
            let k = rank - lane.len() + before;
            return match self.spill.get(k) {
                Some(p) => *p,
                None => {
                    let last = self.spill[self.spill.len() - 1];
                    let e = (k - self.spill.len()) as f64;
                    [last[0] + 0.5 * (e % 6.0), last[1] + 0.5 * (e / 6.0).floor()]
                }
            };
        }
        // beyond the drawn line: bunch up at the end of the overflow
        let last = *lane.last().unwrap_or(&[10.0, 11.5]);
        let k = (rank - lane.len()) as f64;
        [last[0] - 0.5 * (k % 6.0), last[1] - 0.5 * (k / 6.0).floor()]
    }

    pub(super) fn exit_choice(&mut self) -> Pt {
        let r = self.rng.f64();
        if r < self.layout.exit_p_main {
            self.layout.exit_out
        } else if r < self.layout.exit_p_main + self.layout.exit_p_west {
            self.random_on(self.layout.west)
        } else {
            self.random_on(self.layout.east)
        }
    }

    /// How many can wait before a line reaches the passage: the lanes of the open staffed tills
    /// (one line each, or the shared line) plus the overflow route they share.
    pub(super) fn line_capacity(&self) -> usize {
        let mut seen: Vec<usize> = vec![];
        let mut cap = 0;
        let anchor = self.anchor();
        for i in 0..self.layout.n_staffed {
            if i == anchor || self.tills[i].open {
                let line = self.tills[i].line;
                if !seen.contains(&line) {
                    seen.push(line);
                    cap += self.layout.slots_before_passage(&self.slots[line]);
                }
            }
        }
        if !seen.is_empty() && self.layout.shares_spill(seen[0]) {
            cap += self.layout.slots_before_passage(&self.spill);
        }
        cap
    }
}
