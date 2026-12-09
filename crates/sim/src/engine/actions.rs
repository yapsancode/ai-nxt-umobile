//! Actions (what-if moves) and the checkout / line-mode edits that build new `Controls`.

use super::*;

impl Sim {
    /// Apply an intervention as the floor team would (used by dispatch and the what-if engine).
    pub fn apply_action(&mut self, a: WhatIfId) {
        if let Some(c) = self.action_controls(a) {
            self.set_controls(c);
        }
    }

    /// Apply the action of a completed staff task and tie the task to the first check of what it
    /// starts. Opening a checkout is asynchronous: the task waits on the till until the cashier is
    /// ready. Monitoring, closing, or an arrangement already in place is checked directly.
    pub fn apply_task(&mut self, id: u32, action: WhatIfId) {
        let pending_before: Vec<bool> = self.tills.iter().map(|t| t.wanted && !t.open).collect();
        let first_new_check = self.checks.len();
        self.apply_action(action);
        if let Some(check) = self.checks.get_mut(first_new_check) {
            check.task_ids.push(id);
            return;
        }
        let waiting = (action == WhatIfId::OpenLane2)
            .then(|| {
                let pending = |i: &usize| self.tills[*i].wanted && !self.tills[*i].open;
                let all = 0..self.tills.len();
                all.clone()
                    .find(|i| pending(i) && !pending_before.get(*i).copied().unwrap_or(false))
                    .or_else(|| all.into_iter().find(pending))
            })
            .flatten();
        if let Some(i) = waiting {
            self.tills[i].opening_tasks.push(id);
        } else {
            let what = self.layout.reword(action.task_title());
            self.schedule_checks(&what, vec![id]);
        }
    }

    /// `apply_action` that keeps the clock of the next arrivals, so the response is compared against
    /// exactly the same customers as the other futures (plan panel mode). Re-drawing arrivals at
    /// near-full load swings a 15-minute result by minutes on luck alone.
    pub fn apply_action_keep_arrivals(&mut self, a: WhatIfId) {
        if let Some(c) = self.action_controls(a) {
            self.set_controls_keep_arrivals(c);
        }
    }

    pub(super) fn action_controls(&self, a: WhatIfId) -> Option<Controls> {
        let mut c = self.controls.clone();
        match a {
            WhatIfId::DoNothing => return None,
            WhatIfId::OpenLane2 => c.tills = (c.tills + 1).min(self.layout.n_staffed.max(1) as u32),
            WhatIfId::FoldLine => c.barrier = Barrier::Folded,
            WhatIfId::Reroute => c.reroute = true,
            WhatIfId::SingleLine => c.single_line = self.layout.single_line,
            WhatIfId::CloseLane => {
                // the least busy open checkout; never the last one open
                let i = self.quietest_open().or_else(|| {
                    let open: Vec<usize> = (0..self.layout.n_staffed).filter(|&i| self.tills[i].wanted).collect();
                    (open.len() >= 2).then(|| open[open.len() - 1])
                })?;
                let n = self.layout.n_staffed;
                if c.staffed_open.len() != n {
                    c.staffed_open = Sim::with_open_count(vec![true; n], c.tills);
                }
                c.staffed_open[i] = false;
                Sim::normalise_open(&mut c);
            }
        }
        Some(c)
    }

    /// The responses this site offers, in display order.
    pub fn actions(&self) -> Vec<WhatIfId> {
        let mut v = WhatIfId::ALL.to_vec();
        if self.layout.single_line {
            v.push(WhatIfId::SingleLine);
        }
        v
    }

    /// Staff a checkout immediately (a plan that starts with several checkouts open).
    pub fn open_lane_now(&mut self, i: usize) {
        if i >= self.layout.n_staffed || self.tills[i].open {
            return;
        }
        let mut c = self.controls.clone();
        if c.staffed_open.len() == self.layout.n_staffed {
            c.staffed_open[i] = true;
            Sim::normalise_open(&mut c);
        } else {
            c.tills = c.tills.max(i as u32 + 1);
            c.lane2 = c.tills >= 2;
        }
        self.controls = c;
        let post = self.layout.staff_posts[i];
        if self.tills[i].staff.is_none() {
            let id = self.spawn(post, PersonKind::Staff, Goal::Staff(i), 1.0);
            self.tills[i].staff = Some(id);
        }
        self.tills[i].wanted = true;
        self.tills[i].open = true;
        self.tills[i].opens_at = None;
    }

    /// Every checkout as the owner controls it: staffed first, then self-checkouts.
    pub fn checkout_states(&self) -> Vec<CheckoutState> {
        (0..self.layout.kinds.len())
            .map(|i| CheckoutState {
                id: self.layout.lane_ids[i].clone(),
                label: self.layout.lane_label(i),
                kind: self.layout.kinds[i],
                open: self.layout.kinds[i].is_self_service()
                    || self.controls.staffed_open.get(i).copied().unwrap_or(i == 0),
                service_s: (self.till_service_s(i) * 10.0).round() / 10.0,
            })
            .collect()
    }

    /// The line layout the controls describe.
    pub fn line_mode(&self) -> LineMode {
        let c = &self.controls;
        if c.single_line {
            LineMode::Shared
        } else if c.barrier == Barrier::Folded {
            LineMode::Folded
        } else if c.reroute {
            LineMode::IntoAisle
        } else {
            LineMode::Normal
        }
    }

    /// The controls after changing some checkouts by id (open/close, seconds per customer). Nothing is
    /// applied; the error is a plain sentence for the owner.
    pub fn controls_with_patches(&self, patches: &[CheckoutPatch]) -> Result<Controls, String> {
        self.apply_patches(self.controls.clone(), patches)
    }

    /// `controls_with_patches` on a given set of controls (a request in the middle of being merged).
    pub fn apply_patches(&self, c: Controls, patches: &[CheckoutPatch]) -> Result<Controls, String> {
        let mut c = c;
        let n = self.layout.n_staffed;
        if c.staffed_open.len() != n {
            c.staffed_open = Sim::with_open_count(vec![true; n], c.tills);
        }
        c.service_each.resize(self.layout.kinds.len(), None);
        for p in patches {
            let i = self.layout.lane_ids.iter().position(|id| *id == p.id).ok_or_else(|| {
                self.layout
                    .reword(&format!("There is no checkout with id \"{}\" on this floor.", p.id))
            })?;
            if let Some(v) = p.service_s {
                if !v.is_finite() || v <= 0.0 {
                    return Err(format!(
                        "Seconds per customer for {} must be above 0.",
                        self.layout.lane_label(i)
                    ));
                }
                c.service_each[i] = Some(v.clamp(1.0, 900.0));
            }
            if let Some(open) = p.open
                && i < n
            {
                c.staffed_open[i] = open;
            }
        }
        if !c.staffed_open.iter().any(|&o| o) {
            return Err(self.layout.reword("At least one staffed checkout has to stay open."));
        }
        Sim::normalise_open(&mut c);
        Ok(c)
    }

    /// The controls for a line mode (normal = straight, no aisle, no shared line).
    pub fn controls_with_line(&self, mode: LineMode) -> Result<Controls, String> {
        self.apply_line(self.controls.clone(), mode)
    }

    /// `controls_with_line` on a given set of controls.
    pub fn apply_line(&self, c: Controls, mode: LineMode) -> Result<Controls, String> {
        let mut c = c;
        match mode {
            LineMode::Normal => (c.barrier, c.reroute, c.single_line) = (self.default_barrier(), false, false),
            LineMode::Folded => (c.barrier, c.reroute, c.single_line) = (Barrier::Folded, false, false),
            LineMode::IntoAisle => (c.barrier, c.reroute, c.single_line) = (Barrier::Straight, true, false),
            LineMode::Shared => {
                if !self.layout.single_line {
                    return Err(self.layout.reword(&format!(
                        "One shared line needs 3 or more checkouts with at least 2 staffed; this floor has {} ({} staffed).",
                        self.layout.kinds.len(),
                        self.layout.n_staffed
                    )));
                }
                (c.barrier, c.reroute, c.single_line) = (Barrier::Straight, false, true);
            }
        }
        Ok(c)
    }

    /// The barrier setting of a floor with nothing folded: a straight barrier where the plan has
    /// posts, none where it does not.
    pub fn default_barrier(&self) -> Barrier {
        if self.layout.has_barriers {
            Barrier::Straight
        } else {
            Barrier::None
        }
    }

    /// People one line holds in its own queue zone before it reaches the walkway, for a line layout
    /// and the staffed checkouts (by index) that are open: the number of queue slots the layout
    /// builds for that line before the first slot inside the passage (the smallest of the open
    /// lines; the one shared line has its own snake). Always at least 1. Not a control of the
    /// engine: it is the capacity the staff would keep each line to.
    pub fn line_limit(&self, mode: LineMode, open_lines: &[usize]) -> u32 {
        let Ok(c) = self.apply_line(self.controls.clone(), mode) else {
            return 1;
        };
        let l = &self.layout;
        let before = |slots: Vec<_>| l.slots_before_passage(&slots);
        let n = if c.single_line {
            before(l.lane_slots(0, c.barrier, c.reroute, true))
        } else {
            open_lines
                .iter()
                .filter(|&&i| i < l.n_staffed)
                .map(|&i| before(l.slots(i, c.barrier, c.reroute)))
                .min()
                .unwrap_or(0)
        };
        n.max(1) as u32
    }

    /// Does the plan have queue barriers (posts)? Without them, "fold the line" is staff guiding it.
    pub fn has_barriers(&self) -> bool {
        self.layout.has_barriers
    }

    /// The staffed checkout that anchors the lines: the lowest-numbered one wanted open.
    pub(super) fn anchor(&self) -> usize {
        (0..self.layout.n_staffed).find(|&i| self.tills[i].wanted).unwrap_or(0)
    }

    pub(super) fn want_lane(&mut self, i: usize, on: bool) {
        if i >= self.layout.n_staffed {
            return;
        }
        let cap = self.layout.lane_label(i);
        self.tills[i].wanted = on;
        if on && !self.tills[i].open && self.tills[i].staff.is_none() {
            let home = self.layout.staff_home;
            let id = self.spawn(home, PersonKind::Staff, Goal::Staff(i), 1.0);
            self.tills[i].staff = Some(id);
            self.log("dispatch", format!("{cap} requested: staff on the way"));
        } else if !on && (self.tills[i].open || self.tills[i].opens_at.is_some() || self.tills[i].staff.is_some()) {
            self.tills[i].open = false;
            self.tills[i].opens_at = None;
            self.tills[i].opening_tasks.clear();
            if i != self.anchor() && !self.controls.single_line {
                // the line merges into the shortest line that stays open
                let line = self.tills[i].line;
                let back: Vec<u32> = self.lines[line].drain(..).collect();
                let dst = self.shortest_open_line().unwrap_or(0);
                self.lines[dst].extend(back);
            }
            self.log("dispatch", format!("{cap} closing after the current customer"));
        }
    }
}
