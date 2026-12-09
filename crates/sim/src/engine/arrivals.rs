//! Who arrives and where they stand: spawning, the browsing crowd and entrance placement.

use super::*;

impl Sim {
    /// Whether someone arriving at `p` would actually walk in. Real people don't push into a packed
    /// crowd: past Fruin LOS F (> 2.15 people/m², here 7+ people within 1 m) they go round or turn
    /// back, and no floor holds more than 1.5 people/m² overall. Without this, a floor where more
    /// people arrive than can leave grows without limit (2,163 people on 280 m² after 2.75 h).
    pub(super) fn room_at(&self, p: Pt) -> bool {
        const CROWD_R: f64 = 1.0;
        const CROWD_N: usize = 7;
        let cap = (self.space.width_m * self.space.depth_m * 1.5).clamp(50.0, 3000.0) as usize;
        if self.agents.len() >= cap {
            return false;
        }
        self.agents
            .iter()
            .filter(|a| dist(a.pos, p) < CROWD_R)
            .take(CROWD_N)
            .count()
            < CROWD_N
    }

    pub(super) fn spawn(&mut self, pos: Pt, kind: PersonKind, goal: Goal, speed_factor: f64) -> u32 {
        // plans drawn in the editor: nobody appears inside a fixture (they could never get out)
        let pos = if self.layout.robust { self.standable(pos) } else { pos };
        let id = self.next_id;
        self.next_id += 1;
        let v0 = (self.rng.normal(self.controls.walk_speed, 0.12) * speed_factor).clamp(0.6, 1.9);
        self.agents.push(Agent {
            id,
            pos,
            kind,
            goal,
            v0,
            speed: 0.0,
            still_s: 0.0,
            stuck_s: 0.0,
            join_t: 0.0,
            arrived: false,
            service_end: 0.0,
            prev_x: pos[self.layout.passage_axis],
            party: 1,
            items: 0,
            jockeyed: false,
            fast: false,
            pref: None,
        });
        id
    }

    /// Feed in the times (seconds from the start) at which buyers arrive, instead of drawing them:
    /// two floors given the same list see the same customers arrive at the same moments.
    pub fn script_arrivals(&mut self, times: Vec<f64>) {
        self.ext.script = Some(times);
        self.ext.script_idx = 0;
        self.next_shopper = f64::INFINITY;
    }

    pub(super) fn schedule_arrivals(&mut self) {
        let t = self.t;
        let rate = self.sched_rate();
        self.next_shopper = if self.ext.script.is_some() {
            f64::INFINITY
        } else if rate > 0.0 {
            t + self.rng.exp(60.0 / rate)
        } else {
            f64::INFINITY
        };
        let pr = self.controls.passers_per_min;
        self.next_passer = if pr > 0.0 {
            t + self.rng.exp(60.0 / pr)
        } else {
            f64::INFINITY
        };
        self.next_browser = t + self.rng.exp(60.0 / self.browse_rate());
    }

    /// Shoppers who only look around enter at this rate (per min); it follows demand where the
    /// site says so (a busier day fills the store).
    pub(super) fn browse_rate(&self) -> f64 {
        let l = &self.layout;
        if l.browse_ref_demand > 0.0 {
            l.browse_per_min * (self.demand_per_min() / l.browse_ref_demand).clamp(0.4, 2.0)
        } else {
            l.browse_per_min
        }
    }

    /// A browse spot with a little scatter; in a packed store a scatter that lands in a fixture is dropped.
    pub(super) fn scatter(&mut self, spot: Pt) -> Pt {
        let p = [spot[0] + self.rng.range(-0.4, 0.4), spot[1] + self.rng.range(-0.2, 0.2)];
        if self.layout.buyers_in_store && self.space.solid_at(p) {
            spot
        } else {
            p
        }
    }

    /// Shoppers already in the store when the floor starts (sites that have a busy floor).
    pub(super) fn populate(&mut self) {
        if self.layout.initial_browsers == 0 {
            return;
        }
        let ratio = if self.layout.browse_ref_demand > 0.0 {
            self.browse_rate() / self.layout.browse_per_min
        } else {
            1.0
        };
        let n = (self.layout.initial_browsers as f64 * ratio).round() as usize;
        let (_, hi) = self.layout.browse_dwell_s;
        for _ in 0..n {
            let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
            let spot = self.scatter(spot);
            let until = self.t + self.rng.range(1.0, hi);
            let id = self.spawn(
                spot,
                PersonKind::Shopper,
                Goal::Browse {
                    spot,
                    until,
                    buyer: false,
                },
                0.9,
            );
            if let Some(a) = self.agents.iter_mut().find(|a| a.id == id) {
                a.arrived = true;
            }
        }
    }

    /// The nearest place to `p` where a person can stand (itself when it is free).
    pub(super) fn standable(&self, p: Pt) -> Pt {
        if self.nav.grid.free_at(Mode::Queue, p) {
            return p;
        }
        for k in 1..=24 {
            let r = 0.25 * k as f64;
            for step in 0..16 {
                let ang = step as f64 * std::f64::consts::TAU / 16.0;
                let cand = [p[0] + r * libm::cos(ang), p[1] + r * libm::sin(ang)];
                if self.nav.grid.free_at(Mode::Queue, cand) {
                    return cand;
                }
            }
        }
        p
    }

    pub(super) fn random_on(&mut self, seg: (Pt, Pt)) -> Pt {
        let u = self.rng.f64();
        [
            seg.0[0] + (seg.1[0] - seg.0[0]) * u,
            seg.0[1] + (seg.1[1] - seg.0[1]) * u,
        ]
    }

    pub(super) fn entrance_spawn(&mut self) -> Pt {
        let e = self.layout.entrance;
        let j = self.rng.range(-1.0, 1.0);
        if self.layout.entrance_axis == 0 {
            [e[0] + j, e[1]]
        } else {
            [e[0], e[1] + j]
        }
    }

    pub(super) fn spawn_arrivals(&mut self) {
        // shoppers who will check out (rate = the organisers' arrivals slider)
        if self.ext.script.is_some() {
            // arrival times fed in from outside
            while self
                .ext
                .script
                .as_ref()
                .is_some_and(|s| self.ext.script_idx < s.len() && self.t >= s[self.ext.script_idx])
            {
                self.ext.script_idx += 1;
                self.try_spawn_buyer(None);
            }
        } else {
            while self.t >= self.next_shopper {
                let rate = self.sched_rate();
                self.next_shopper += if rate > 0.0 {
                    self.rng.exp(60.0 / rate)
                } else {
                    f64::INFINITY
                };
                // an arrival curve is drawn at its peak rate and thinned to the curve
                if self.uses_curve() {
                    let keep = self.demand_per_min() / rate.max(1e-9);
                    if !self.rng.chance(keep) {
                        continue;
                    }
                }
                self.try_spawn_buyer(None);
            }
        }
        self.spawn_appointments();
        // shoppers who only browse
        while self.t >= self.next_browser {
            self.next_browser += self.rng.exp(60.0 / self.browse_rate());
            if self.entry_gate() != EntryGate::Open {
                continue;
            }
            let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
            let until = self
                .rng
                .range(self.layout.browse_dwell_s.0, self.layout.browse_dwell_s.1);
            let p = self.entrance_spawn();
            if !self.room_at(p) {
                continue;
            }
            self.spawn(
                p,
                PersonKind::Shopper,
                Goal::Browse {
                    spot,
                    until,
                    buyer: false,
                },
                0.9,
            );
            self.entries.push_back(self.t);
        }
        // passers on the concourse
        while self.t >= self.next_passer {
            let pr = self.controls.passers_per_min;
            self.next_passer += if pr > 0.0 {
                self.rng.exp(60.0 / pr)
            } else {
                f64::INFINITY
            };
            let r = self.rng.f64();
            let via_entrance = r >= 0.85;
            let (from, to) = if r < 0.35 {
                (self.random_on(self.layout.west), self.random_on(self.layout.east))
            } else if r < 0.7 {
                (self.random_on(self.layout.east), self.random_on(self.layout.west))
            } else if r < 0.85 {
                let side = if self.rng.chance(0.5) {
                    self.layout.west
                } else {
                    self.layout.east
                };
                let f = self.random_on(side);
                (f, self.layout.entrance_out)
            } else {
                let side = if self.rng.chance(0.5) {
                    self.layout.west
                } else {
                    self.layout.east
                };
                let to = self.random_on(side);
                (self.entrance_spawn(), to)
            };
            if !self.room_at(from) {
                continue;
            }
            if via_entrance {
                self.entries.push_back(self.t);
            }
            self.spawn(from, PersonKind::Passer, Goal::Exit(to), 1.0);
        }
    }

    /// A buyer arrives, if the doors are open to them (hours and cut-off).
    pub(super) fn try_spawn_buyer(&mut self, pref: Option<usize>) {
        match self.entry_gate() {
            EntryGate::Open => self.spawn_buyer(pref),
            EntryGate::NotYet => {}
            EntryGate::TurnedAway => self.ext.turned_away += 1,
        }
    }

    /// One shopper who will check out appears (`pref` = booked for that checkout).
    pub(super) fn spawn_buyer(&mut self, pref: Option<usize>) {
        // Browse briefly so the arrival rate at the queue follows the slider within ~20 s.
        let spot = self.layout.browse[self.rng.below(self.layout.browse.len())];
        let spot = self.scatter(spot);
        let (lo, hi) = self.controls.behaviour.browse_s.unwrap_or(self.layout.buyer_dwell_s);
        let until = self.rng.range(lo, hi);
        // buyers who are already shopping appear in the store; at the concourse they walk in
        let p = if self.layout.buyers_in_store {
            spot
        } else {
            self.entrance_spawn()
        };
        if !self.room_at(p) {
            return;
        }
        if !self.layout.buyers_in_store {
            self.entries.push_back(self.t);
        }
        let id = self.spawn(
            p,
            PersonKind::Shopper,
            Goal::Browse {
                spot,
                until,
                buyer: true,
            },
            1.0,
        );
        if pref.is_some()
            && let Some(a) = self.agents.iter_mut().find(|a| a.id == id)
        {
            a.pref = pref;
        }
        self.after_buyer_spawn(id, p, spot, until);
    }
}
