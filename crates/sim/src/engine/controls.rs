//! Controls changes, presets and scenario events.

use super::*;

impl Sim {
    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    /// Keep the open set and its count in step: at least one staffed checkout open, `tills` = how many.
    pub(super) fn normalise_open(c: &mut Controls) {
        if !c.staffed_open.is_empty() && !c.staffed_open.iter().any(|&o| o) {
            c.staffed_open[0] = true;
        }
        let n = c.staffed_open.iter().filter(|&&o| o).count() as u32;
        if !c.staffed_open.is_empty() {
            c.tills = n;
        }
        c.lane2 = c.tills >= 2;
    }

    /// Open the lowest-numbered closed checkouts, or close the highest-numbered open ones, until `want`
    /// are open (1 to all of them).
    pub(super) fn with_open_count(mut mask: Vec<bool>, want: u32) -> Vec<bool> {
        let want = (want as usize).clamp(1, mask.len().max(1));
        let mut open = mask.iter().filter(|&&o| o).count();
        while open < want {
            match mask.iter().position(|&o| !o) {
                Some(i) => mask[i] = true,
                None => break,
            }
            open += 1;
        }
        while open > want {
            match mask.iter().rposition(|&o| o) {
                Some(i) => mask[i] = false,
                None => break,
            }
            open -= 1;
        }
        mask
    }

    pub fn set_controls(&mut self, c: Controls) {
        self.apply_controls(c, true);
    }

    /// `set_controls` that keeps the clock of the next arrivals unless the arrival rates changed, so a
    /// future with a change and a future without it see the same customers arrive (plan panel mode).
    pub fn set_controls_keep_arrivals(&mut self, c: Controls) {
        self.apply_controls(c, false);
    }

    pub(super) fn apply_controls(&mut self, c: Controls, resched: bool) {
        let old = self.controls.clone();
        let mut c = c;
        let n = self.layout.n_staffed;
        // Which staffed checkouts are open: an explicit set wins; otherwise the count (`tills`, or the
        // older `lane2` switch) opens or closes checkouts from the lowest numbers.
        if c.staffed_open.len() != n || c.staffed_open == old.staffed_open {
            let want = if c.tills != old.tills {
                c.tills
            } else if c.lane2 != old.lane2 {
                if c.lane2 { old.tills.max(2) } else { 1 }
            } else {
                old.tills
            };
            c.staffed_open = Sim::with_open_count(old.staffed_open.clone(), want);
        }
        Sim::normalise_open(&mut c);
        c.single_line &= self.layout.single_line;
        c.service_each.resize(self.layout.kinds.len(), None);
        for v in c.service_each.iter_mut() {
            *v = v.filter(|x| x.is_finite()).map(|x| x.clamp(1.0, 900.0));
        }
        if (c.checkout_per_min - old.checkout_per_min).abs() > 1e-9 {
            self.log(
                "scenario",
                format!("Checkout arrivals set to {:.0}/min", c.checkout_per_min),
            );
        }
        if (c.passers_per_min - old.passers_per_min).abs() > 1e-9 {
            self.log("scenario", format!("Passers set to {:.0}/min", c.passers_per_min));
        }
        if (c.service_s - old.service_s).abs() > 1e-9 {
            self.log(
                "scenario",
                format!("Service time set to {:.0} s per customer", c.service_s),
            );
        }
        for (i, (new, was)) in c.service_each.iter().zip(&old.service_each).enumerate() {
            if new != was
                && let (Some(label), Some(v)) = (self.layout.lane_labels.get(i), new)
            {
                self.log("scenario", format!("{label} set to {v:.0} s per customer"));
            }
        }
        if c.link != old.link {
            let text = match c.link {
                Link::FiveG => "Link: 5G (simulated), ~20 ms",
                Link::Wifi => "Link: crowded Wi-Fi (simulated), 2-3 s delay",
            };
            self.log("link", text.to_string());
        }
        let rates_changed = (c.checkout_per_min - old.checkout_per_min).abs() > 1e-9
            || (c.passers_per_min - old.passers_per_min).abs() > 1e-9;
        let open_changed = c.staffed_open != old.staffed_open;
        let layout_changed = c.barrier != old.barrier || c.reroute != old.reroute || c.single_line != old.single_line;
        let reseed = c.seed != old.seed;
        self.controls = c;
        if reseed {
            self.rng = Rng::new(self.controls.seed);
        }
        if self.controls.single_line != old.single_line {
            self.regroup_lines();
        }
        if open_changed {
            // open first, so there is always an anchor checkout for people to line up at
            for pass in [true, false] {
                for i in 0..self.layout.n_staffed {
                    let on = self.controls.staffed_open.get(i).copied().unwrap_or(false);
                    if on == pass && self.tills[i].wanted != on {
                        self.want_lane(i, on);
                    }
                }
            }
        }
        if layout_changed {
            self.rebuild_slots();
            let posts = self.layout.has_barriers;
            let shared = format!("Line merged into one shared line for all {}", self.layout.lane_nouns());
            let what = match (self.controls.single_line, self.controls.barrier, self.controls.reroute) {
                (true, _, _) => shared.as_str(),
                (false, Barrier::Folded, true) if posts => {
                    "Line folded into the barriers and redirected into the store"
                }
                (false, Barrier::Folded, true) => "Staff guide the line back and redirect it into the store",
                (false, Barrier::Folded, false) if posts => "Line folded into the barriers",
                (false, Barrier::Folded, false) => "Staff guide the line to fold back on itself",
                (false, _, true) => "Line redirected into the store aisle",
                (false, Barrier::Straight, false) => "Line back to a straight barrier",
                (false, Barrier::None, false) => "Line back to a single file",
            };
            self.log("dispatch", what.to_string());
            if self.controls.single_line || self.controls.barrier == Barrier::Folded || self.controls.reroute {
                self.schedule_checks(what, Vec::new());
            }
        }
        if resched || rates_changed {
            self.schedule_arrivals();
        }
    }

    pub(super) fn rebuild_slots(&mut self) {
        let (b, r, single) = (self.controls.barrier, self.controls.reroute, self.controls.single_line);
        self.slots = (0..self.layout.n_lines())
            .map(|l| self.layout.lane_slots(l, b, r, single))
            .collect();
        self.spill = self.layout.spill_slots(r);
    }

    /// Switch between one line per till and one shared line: people keep their order.
    pub(super) fn regroup_lines(&mut self) {
        let n = self.layout.n_staffed;
        if self.controls.single_line {
            let mut all: Vec<u32> = (0..n)
                .flat_map(|l| self.lines[l].drain(..).collect::<Vec<_>>())
                .collect();
            let joined: HashMap<u32, f64> = self.agents.iter().map(|a| (a.id, a.join_t)).collect();
            all.sort_by(|a, b| joined[a].partial_cmp(&joined[b]).expect("finite"));
            self.lines[0].extend(all);
            for t in self.tills.iter_mut().filter(|t| t.kind.is_staffed()) {
                t.line = 0;
            }
        } else {
            for (i, t) in self.tills.iter_mut().enumerate().take(n) {
                t.line = i;
            }
            let open: Vec<usize> = (0..n).filter(|&i| self.tills[i].open).collect();
            let all: Vec<u32> = self.lines[0].drain(..).collect();
            for (k, id) in all.into_iter().enumerate() {
                let line = open.get(k % open.len().max(1)).copied().unwrap_or(0);
                self.lines[line].push_back(id);
            }
        }
    }

    pub fn apply_preset(&mut self, p: Preset) {
        let spec = self.layout.presets[match p {
            Preset::Observe => 0,
            Preset::Spot => 1,
            Preset::Respond => 2,
        }]
        .clone();
        let mut c = self.controls.clone();
        c.checkout_per_min = spec.checkout_per_min;
        if let Some(pp) = spec.passers_per_min {
            c.passers_per_min = pp;
        }
        if spec.reset_layout {
            c.barrier = self.default_barrier();
            c.reroute = false;
            c.single_line = false;
            c.tills = spec.tills;
        } else {
            c.tills = c.tills.max(spec.tills);
        }
        c.lane2 = c.tills >= 2;
        c.staffed_open.clear(); // the preset's count decides which checkouts are open
        self.log("scenario", format!("Preset {}", spec.name));
        self.set_controls(c);
    }

    pub fn trigger(&mut self, e: ScenarioEvent) {
        match e {
            ScenarioEvent::Rush => {
                self.rush_until = self.t + 90.0;
                let extra = 8.0 * self.layout.demand_scale;
                self.log("scenario", format!("Event: rush, +{extra:.0}/min to checkout for 90 s"));
                self.schedule_arrivals();
            }
            ScenarioEvent::StationaryGroup => {
                self.group_in_walkway(4, 75.0);
                self.log("scenario", "Event: a group of 4 stops in the passage".into());
            }
            ScenarioEvent::CameraDrop => {
                self.frozen = Frozen {
                    waiting: Some(self.queue_len() as u32),
                    arrivals: Some(count_since(&self.joins, self.t, 60.0)),
                    passing: Some(count_since(&self.passes, self.t, 60.0)),
                };
                self.camera_down = Some((self.t, self.t + 40.0));
                self.log("scenario", "Event: camera cam2 stops sending frames for 40 s".into());
            }
            ScenarioEvent::StaffBreak => {
                if let Some(i) = (0..self.layout.n_staffed).rev().find(|&i| self.tills[i].open) {
                    self.tills[i].break_until = self.t + 120.0;
                    self.log(
                        "scenario",
                        format!("Event: cashier on {} takes a 2 min break", self.layout.lane_label(i)),
                    );
                }
            }
        }
    }

    /// `n` people (up to 6) walk in at the west end of the walkway and stand there for `hold_s`
    /// seconds from the moment they arrive.
    pub fn group_in_walkway(&mut self, n: usize, hold_s: f64) {
        self.group_hold_s = hold_s;
        let spot = self.layout.group_spot;
        let (a, b) = self.layout.west;
        for k in 0..n.min(6) {
            let u = self.rng.f64();
            let start = [a[0] + 0.3 * k as f64 + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
            let off = [
                spot[0] + [0.0, 0.55, 0.1, 0.6, 0.3, 0.85][k],
                spot[1] + [0.0, 0.1, 0.55, 0.6, 0.3, 0.3][k] - 0.3,
            ];
            self.spawn(
                start,
                PersonKind::Group,
                Goal::Group {
                    spot: off,
                    until: f64::INFINITY,
                },
                1.1,
            );
        }
    }

    /// The first staffed checkout that is open goes on a break for `secs` seconds (a cashier break).
    pub fn break_first_open(&mut self, secs: f64) {
        if let Some(i) = (0..self.layout.n_staffed).find(|&i| self.tills[i].open) {
            self.tills[i].break_until = self.t + secs;
            let label = self.layout.lane_label(i);
            self.log(
                "scenario",
                format!("Event: cashier on {label} takes a {:.0} min break", secs / 60.0),
            );
        }
    }
}
