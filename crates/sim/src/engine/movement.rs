//! Pedestrian movement: the collision-free speed model, squeeze and stuck handling.

use super::*;

impl Sim {
    pub(super) fn move_agents(&mut self, dt: f64) {
        let ranks: HashMap<u32, (usize, usize)> = (0..self.lines.len())
            .flat_map(|l| self.lines[l].iter().enumerate().map(move |(r, id)| (*id, (l, r))))
            .collect();
        // spatial hash, 1 m buckets
        let bw = self.space.width_m.ceil() as usize + 1;
        let bh = self.space.depth_m.ceil() as usize + 1;
        let mut buckets: Vec<Vec<usize>> = vec![vec![]; bw * bh];
        for (i, a) in self.agents.iter().enumerate() {
            let bx = (a.pos[0].max(0.0) as usize).min(bw - 1);
            let by = (a.pos[1].max(0.0) as usize).min(bh - 1);
            buckets[by * bw + bx].push(i);
        }
        let mut moves: Vec<(Pt, f64)> = Vec::with_capacity(self.agents.len());
        let mut heading_done: Vec<(usize, usize)> = vec![];
        let soft_browsers = self.layout.buyers_in_store;
        for (i, a) in self.agents.iter().enumerate() {
            let (target, mode, standing) = match a.goal {
                Goal::Browse { spot, .. } => (spot, Mode::Walk, a.arrived),
                Goal::Queue => {
                    let (l, r) = *ranks.get(&a.id).unwrap_or(&(0, 0));
                    (self.slot_for(l, r), Mode::Queue, false)
                }
                Goal::Heading(l) => {
                    let l = if self.line_usable(l) {
                        l
                    } else {
                        self.shortest_open_line().unwrap_or(0)
                    };
                    (self.slot_for(l, self.lines[l].len()), Mode::Queue, false)
                }
                Goal::ToTill(t) => (self.layout.lanes[t], Mode::Queue, false),
                Goal::Serving(t) => (self.layout.lanes[t], Mode::Queue, true),
                Goal::Exit(p) => (p, Mode::Walk, false),
                Goal::Group { spot, .. } => (spot, Mode::Walk, a.arrived),
                Goal::Pickup { spot, .. } => (spot, Mode::Queue, a.arrived),
                Goal::Staff(t) => (self.layout.staff_posts[t], Mode::Queue, a.arrived),
                Goal::StaffLeave => (self.layout.staff_home, Mode::Queue, false),
            };
            if standing {
                moves.push((a.pos, 0.0));
                continue;
            }
            // leaving the stanchion lane needs the queue grid
            let mode = if mode == Mode::Walk && !self.nav.grid.free_at(Mode::Walk, a.pos) {
                Mode::Queue
            } else {
                mode
            };
            let (mut e, remaining) = self.nav.direction(mode, a.pos, target);
            let near_goal = remaining < 0.9;
            if let Goal::Heading(l) = a.goal
                && remaining < 1.5
            {
                heading_done.push((i, l));
            }
            // neighbour repulsion
            let (bx, by) = (
                (a.pos[0].max(0.0) as usize).min(bw - 1),
                (a.pos[1].max(0.0) as usize).min(bh - 1),
            );
            let mut rep = [0.0, 0.0];
            let mut gap = f64::INFINITY;
            // Squeeze through: staff move behind counters and through their own colleagues, and anyone
            // stuck for more than 3 s edges past (people do in real crowds). Without this, a called
            // customer wedged in the line holds the till forever and the run is meaningless.
            let ghost = a.kind == PersonKind::Staff || a.stuck_s > 3.0;
            let ghost_k = if ghost { 0.0 } else { 1.0 };
            for yy in by.saturating_sub(1)..=(by + 1).min(bh - 1) {
                for xx in bx.saturating_sub(1)..=(bx + 1).min(bw - 1) {
                    for &j in &buckets[yy * bw + xx] {
                        if j == i {
                            continue;
                        }
                        let b = &self.agents[j];
                        let dx = a.pos[0] - b.pos[0];
                        let dy = a.pos[1] - b.pos[1];
                        let d = (dx * dx + dy * dy).sqrt().max(1e-3);
                        if d > 1.5 {
                            continue;
                        }
                        // in a packed store people step round those who stand and browse
                        let soft = if soft_browsers && b.arrived && matches!(b.goal, Goal::Browse { .. }) {
                            0.3
                        } else {
                            1.0
                        };
                        let k = ghost_k
                            * soft
                            * if near_goal { 0.25 } else { 1.0 }
                            * REP_A
                            * crate::replay_math::repulsion_exp((L - d) / REP_D);
                        rep[0] += k * dx / d;
                        rep[1] += k * dy / d;
                    }
                }
            }
            e = [e[0] + rep[0].clamp(-3.0, 3.0), e[1] + rep[1].clamp(-3.0, 3.0)];
            let n = (e[0] * e[0] + e[1] * e[1]).sqrt();
            if n < 1e-6 {
                moves.push((a.pos, 0.0));
                continue;
            }
            e = [e[0] / n, e[1] / n];
            if a.stuck_s > 2.0 {
                // sidestep to break deadlocks
                let s = if a.id % 2 == 0 { 1.0 } else { -1.0 };
                e = [e[0] * 0.5 - s * e[1] * 0.866, e[1] * 0.5 + s * e[0] * 0.866];
            }
            // gap ahead along the heading
            for yy in by.saturating_sub(1)..=(by + 1).min(bh - 1) {
                for xx in bx.saturating_sub(1)..=(bx + 1).min(bw - 1) {
                    for &j in &buckets[yy * bw + xx] {
                        if j == i {
                            continue;
                        }
                        if ghost {
                            continue;
                        }
                        let b = &self.agents[j];
                        if soft_browsers && b.arrived && matches!(b.goal, Goal::Browse { .. }) {
                            continue;
                        }
                        let dx = b.pos[0] - a.pos[0];
                        let dy = b.pos[1] - a.pos[1];
                        let along = dx * e[0] + dy * e[1];
                        if along <= 0.0 {
                            continue;
                        }
                        let perp = (dx * e[1] - dy * e[0]).abs();
                        if perp < L {
                            gap = gap.min((dx * dx + dy * dy).sqrt());
                        }
                    }
                }
            }
            let v0 = match a.goal {
                Goal::Queue | Goal::ToTill(_) => a.v0.min(1.0),
                _ => a.v0,
            };
            let mut v = v0.min(((gap - L) / T_GAP).max(0.0));
            if near_goal {
                v = v.min(remaining / dt).max(if remaining > 0.05 { 0.15 } else { 0.0 });
            }
            let mut np = [a.pos[0] + e[0] * v * dt, a.pos[1] + e[1] * v * dt];
            if !self.nav.grid.free_at(mode, np) {
                let tx = [np[0], a.pos[1]];
                let ty = [a.pos[0], np[1]];
                np = if self.nav.grid.free_at(mode, tx) {
                    tx
                } else if self.nav.grid.free_at(mode, ty) {
                    ty
                } else {
                    a.pos
                };
            }
            // wedged against a corner (every slide blocked): try turning away, left or right first
            // by the way the agent was already sidestepping (packed stores only)
            if np == a.pos && v > 0.0 && a.stuck_s > 1.0 && soft_browsers {
                let first = if a.id % 2 == 0 { 1.0 } else { -1.0 };
                'turn: for k in 1..=4 {
                    for side in [first, -first] {
                        let ang = side * 0.5 * k as f64;
                        let (sn, cs) = libm::sincos(ang);
                        let t = [e[0] * cs - e[1] * sn, e[0] * sn + e[1] * cs];
                        let cand = [a.pos[0] + t[0] * v * dt, a.pos[1] + t[1] * v * dt];
                        if self.nav.grid.free_at(mode, cand) {
                            np = cand;
                            break 'turn;
                        }
                    }
                }
            }
            let moved = dist(np, a.pos) / dt;
            moves.push((np, moved));
        }
        // apply moves and goal transitions
        let mut joiners = vec![];
        let mut hops = vec![];
        let mut remove = vec![];
        let mut pickups_done: Vec<usize> = vec![];
        let ax = self.layout.passage_axis;
        let hold = self.group_hold_s;
        for (i, (np, v)) in moves.into_iter().enumerate() {
            let t = self.t;
            let a = &mut self.agents[i];
            a.prev_x = a.pos[ax];
            a.pos = np;
            a.speed = v;
            a.still_s = if v < 0.15 { a.still_s + dt } else { 0.0 };
            let trying = !matches!(a.goal, Goal::Serving(_)) && !a.arrived;
            a.stuck_s = if trying && v < 0.05 {
                a.stuck_s + dt
            } else {
                (a.stuck_s - dt).max(0.0)
            };
            match a.goal {
                Goal::Browse { spot, until, buyer } => {
                    if !a.arrived && dist(a.pos, spot) < 0.35 {
                        a.arrived = true;
                        a.goal = Goal::Browse {
                            spot,
                            until: t + until,
                            buyer,
                        };
                    } else if a.arrived && t >= until {
                        a.arrived = false;
                        if buyer {
                            joiners.push(i);
                        } else {
                            hops.push(i);
                        }
                    }
                }
                Goal::Queue => {
                    // `arrived` = standing in line at (or very near) the slot
                    a.arrived = v < 0.2 && a.stuck_s < 0.5;
                }
                Goal::ToTill(k) => {
                    if dist(a.pos, self.layout.lanes[k]) < 0.35 {
                        a.goal = Goal::Serving(k);
                        a.arrived = true;
                        a.service_end = a.service_end.max(t + 2.0);
                    }
                }
                Goal::Exit(p) => {
                    if dist(a.pos, p) < 0.45 {
                        remove.push(a.id);
                    }
                }
                Goal::Group { spot, until } => {
                    if !a.arrived && dist(a.pos, spot) < 0.35 {
                        a.arrived = true;
                        a.goal = Goal::Group { spot, until: t + hold };
                    } else if a.arrived && t >= until {
                        a.arrived = false;
                        a.goal = Goal::Exit(self.layout.east.0);
                    }
                }
                Goal::Pickup { spot, until } => {
                    if !a.arrived && dist(a.pos, spot) < 0.35 {
                        a.arrived = true;
                        a.goal = Goal::Pickup { spot, until: t + until };
                    } else if a.arrived && t >= until {
                        a.arrived = false;
                        pickups_done.push(i);
                    }
                }
                Goal::Staff(k) => {
                    if dist(a.pos, self.layout.staff_posts[k]) < 0.4 {
                        a.arrived = true;
                    }
                }
                Goal::StaffLeave => {
                    if dist(a.pos, self.layout.staff_home) < 0.5 {
                        remove.push(a.id);
                    }
                }
                Goal::Serving(_) | Goal::Heading(_) => {}
            }
        }
        for i in joiners {
            self.start_queueing(i);
        }
        for (i, l) in heading_done {
            if matches!(self.agents[i].goal, Goal::Heading(_)) {
                self.join_queue(i, Some(l));
            }
        }
        // browsers move on to another spot (busy stores) or head out
        for i in hops {
            let go_on = self.layout.browse_hop_p > 0.0 && self.rng.chance(self.layout.browse_hop_p);
            if go_on {
                let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
                let spot = self.scatter(spot);
                let until = self
                    .rng
                    .range(self.layout.browse_dwell_s.0, self.layout.browse_dwell_s.1);
                self.agents[i].goal = Goal::Browse {
                    spot,
                    until,
                    buyer: false,
                };
            } else {
                self.agents[i].goal = Goal::Exit(self.layout.browse_exit);
            }
        }
        for i in pickups_done {
            let to = self.exit_choice();
            self.agents[i].goal = Goal::Exit(to);
        }
        // service times and service completion
        for i in 0..self.agents.len() {
            if let Goal::Serving(k) = self.agents[i].goal
                && self.t >= self.agents[i].service_end
            {
                self.tills[k].busy = None;
                if self.layout.buyers_in_store {
                    self.tills[k].clearing = Some(self.agents[i].id);
                }
                self.record_service(i, k);
                if self.start_pickup(i, k) {
                    continue;
                }
                let to = self.exit_choice();
                self.agents[i].goal = Goal::Exit(to);
                self.agents[i].arrived = false;
            }
        }
        if !remove.is_empty() {
            self.agents.retain(|a| !remove.contains(&a.id));
        }
    }
}
