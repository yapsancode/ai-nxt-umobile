//! How people behave (opt-in): patience, balking, jockeying, parties, baskets, express lanes,
//! browsing time, self-checkout share and an arrival curve over the day. With every setting at its
//! default the floor behaves exactly as before.

use super::assumptions::GROUP_SERVICE_FACTOR;
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Behaviour {
    /// A person in line leaves after this many minutes of waiting. `None` = only today's rule
    /// (long lines turn newcomers away).
    pub patience_min: Option<f64>,
    /// A buyer who sees more than N people in the shortest line leaves (counted as `balked`).
    pub balk_at: Option<u32>,
    /// A person at the back of a line moves to another open line that is 3 or more shorter (once).
    pub jockey: bool,
    /// People per arriving party, uniform range. A party walks together and pays as one.
    pub group_size: (f64, f64),
    /// Items per basket, uniform range; service time scales with items around the mean.
    pub basket: Option<(f64, f64)>,
    /// Express lane: most items allowed. Active when `express_lanes` is not empty.
    pub express_max_items: Option<u32>,
    /// Ids of the checkouts that are express lanes.
    pub express_lanes: Vec<String>,
    /// Browsing time of people who will pay, seconds (min, max). `None` = the floor's own.
    pub browse_s: Option<(f64, f64)>,
    /// Share of buyers who pick self-service when it is open. `None` = the floor's own.
    pub self_share: Option<f64>,
    /// Arrivals over the run: (minutes from the start, buyers per minute), linear in between.
    /// When set it replaces `checkout_per_min`.
    pub arrival_curve: Option<Vec<(f64, f64)>>,
}

impl Default for Behaviour {
    fn default() -> Self {
        Behaviour {
            patience_min: None,
            balk_at: None,
            jockey: false,
            group_size: (1.0, 1.0),
            basket: None,
            express_max_items: None,
            express_lanes: vec![],
            browse_s: None,
            self_share: None,
            arrival_curve: None,
        }
    }
}

impl Behaviour {
    /// Linear interpolation of the arrival curve at `min` minutes from the start; flat beyond the ends.
    pub fn curve_at(&self, min: f64) -> Option<f64> {
        let c = self.arrival_curve.as_ref().filter(|c| !c.is_empty())?;
        let first = c[0];
        if min <= first.0 {
            return Some(first.1.max(0.0));
        }
        for w in c.windows(2) {
            let ((t0, v0), (t1, v1)) = (w[0], w[1]);
            if min <= t1 {
                let f = if t1 > t0 { (min - t0) / (t1 - t0) } else { 1.0 };
                return Some((v0 + (v1 - v0) * f).max(0.0));
            }
        }
        Some(c[c.len() - 1].1.max(0.0))
    }

    /// The highest arrival rate on the curve (for thinning).
    pub fn curve_max(&self) -> Option<f64> {
        self.arrival_curve
            .as_ref()
            .filter(|c| !c.is_empty())
            .map(|c| c.iter().map(|p| p.1).fold(0.0, f64::max))
    }

    fn parties(&self) -> bool {
        self.group_size != (1.0, 1.0)
    }

    /// Is the express lane switched on?
    pub fn express_on(&self) -> bool {
        self.express_max_items.is_some() && !self.express_lanes.is_empty()
    }
}

/// A named bundle of behaviour settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BehaviourPreset {
    WeekdayLunch,
    FamilyWeekend,
    ElderlyMorning,
    EventBurst,
}

/// A preset as the UI lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BehaviourPresetInfo {
    pub id: BehaviourPreset,
    pub label: String,
    pub description: String,
    pub behaviour: Behaviour,
    /// Walking speed this preset sets (m/s), if it changes it.
    pub walk_speed: Option<f64>,
}

impl BehaviourPreset {
    pub const ALL: [BehaviourPreset; 4] = [
        BehaviourPreset::WeekdayLunch,
        BehaviourPreset::FamilyWeekend,
        BehaviourPreset::ElderlyMorning,
        BehaviourPreset::EventBurst,
    ];

    pub fn id_str(self) -> &'static str {
        match self {
            BehaviourPreset::WeekdayLunch => "weekday_lunch",
            BehaviourPreset::FamilyWeekend => "family_weekend",
            BehaviourPreset::ElderlyMorning => "elderly_morning",
            BehaviourPreset::EventBurst => "event_burst",
        }
    }

    pub fn parse(s: &str) -> Option<BehaviourPreset> {
        BehaviourPreset::ALL
            .into_iter()
            .find(|p| p.id_str() == s || p.id_str().replace('_', "-") == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            BehaviourPreset::WeekdayLunch => "Weekday lunch",
            BehaviourPreset::FamilyWeekend => "Family weekend",
            BehaviourPreset::ElderlyMorning => "Elderly morning",
            BehaviourPreset::EventBurst => "Event burst",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            BehaviourPreset::WeekdayLunch => {
                "Office workers in a hurry: small baskets, short patience, a lunch peak around 12:25."
            }
            BehaviourPreset::FamilyWeekend => {
                "Parties of 2 to 4 with big baskets, patient, browsing longer, steady arrivals."
            }
            BehaviourPreset::ElderlyMorning => {
                "Slower walking, medium baskets, very patient, prefer staffed checkouts."
            }
            BehaviourPreset::EventBurst => {
                "A sudden surge when a show ends: parties, a spike at 12:08 to 12:20, quick to give up."
            }
        }
    }

    /// The behaviour settings and the walking speed (m/s) of this preset (assumed values).
    pub fn settings(self) -> (Behaviour, Option<f64>) {
        let base = Behaviour::default();
        match self {
            BehaviourPreset::WeekdayLunch => (
                Behaviour {
                    patience_min: Some(8.0),
                    balk_at: Some(8),
                    jockey: true,
                    basket: Some((3.0, 12.0)),
                    browse_s: Some((3.0, 10.0)),
                    self_share: Some(0.35),
                    arrival_curve: Some(vec![(0.0, 3.0), (10.0, 9.0), (25.0, 12.0), (40.0, 8.0), (60.0, 4.0)]),
                    ..base
                },
                None,
            ),
            BehaviourPreset::FamilyWeekend => (
                Behaviour {
                    patience_min: Some(15.0),
                    group_size: (2.0, 4.0),
                    basket: Some((10.0, 30.0)),
                    browse_s: Some((20.0, 60.0)),
                    self_share: Some(0.15),
                    arrival_curve: Some(vec![(0.0, 4.0), (60.0, 5.0)]),
                    ..base
                },
                None,
            ),
            BehaviourPreset::ElderlyMorning => (
                Behaviour {
                    patience_min: Some(20.0),
                    group_size: (1.0, 2.0),
                    basket: Some((5.0, 15.0)),
                    browse_s: Some((15.0, 45.0)),
                    self_share: Some(0.05),
                    arrival_curve: Some(vec![(0.0, 2.0), (60.0, 3.0)]),
                    ..base
                },
                Some(0.9),
            ),
            BehaviourPreset::EventBurst => (
                Behaviour {
                    patience_min: Some(6.0),
                    balk_at: Some(10),
                    jockey: true,
                    group_size: (1.0, 3.0),
                    self_share: Some(0.4),
                    arrival_curve: Some(vec![(0.0, 2.0), (5.0, 2.0), (8.0, 18.0), (20.0, 18.0), (25.0, 3.0)]),
                    ..base
                },
                None,
            ),
        }
    }

    /// Put this preset into the controls (behaviour and walking speed).
    pub fn apply(self, c: &mut Controls) {
        let (b, walk) = self.settings();
        c.behaviour = b;
        if let Some(w) = walk {
            c.walk_speed = w;
        }
    }

    pub fn info(self) -> BehaviourPresetInfo {
        let (behaviour, walk_speed) = self.settings();
        BehaviourPresetInfo {
            id: self,
            label: self.label().into(),
            description: self.description().into(),
            behaviour,
            walk_speed,
        }
    }
}

/// Every behaviour preset with its label, for the UI.
pub fn behaviour_presets() -> Vec<BehaviourPresetInfo> {
    BehaviourPreset::ALL.into_iter().map(BehaviourPreset::info).collect()
}

impl Sim {
    /// Arrival rate the scenario generates at sim time `t` (per min): the arrival curve when set,
    /// else the slider, plus a rush event.
    pub fn demand_at(&self, t: f64) -> f64 {
        let base = self
            .controls
            .behaviour
            .curve_at(t / 60.0)
            .unwrap_or(self.controls.checkout_per_min);
        base + if t < self.rush_until {
            8.0 * self.layout.demand_scale
        } else {
            0.0
        }
    }

    /// The rate arrivals are drawn at: the curve's peak when there is a curve (arrivals are thinned
    /// to the curve), else the current demand.
    pub(super) fn sched_rate(&self) -> f64 {
        match self.controls.behaviour.curve_max() {
            Some(m) => {
                m + if self.t < self.rush_until {
                    8.0 * self.layout.demand_scale
                } else {
                    0.0
                }
            }
            None => self.demand_per_min(),
        }
    }

    pub(super) fn uses_curve(&self) -> bool {
        self.controls
            .behaviour
            .arrival_curve
            .as_ref()
            .is_some_and(|c| !c.is_empty())
    }

    /// Is the person with this id at a lane that its basket allows? (Express lanes take small baskets only.)
    pub(super) fn lane_allowed(&self, till: usize, items: u32) -> bool {
        let b = &self.controls.behaviour;
        if !b.express_on() {
            return true;
        }
        let express = self
            .layout
            .lane_ids
            .get(till)
            .is_some_and(|id| b.express_lanes.contains(id));
        !express || items <= b.express_max_items.unwrap_or(u32::MAX)
    }

    /// Share of buyers who choose self-service now.
    pub(super) fn self_share_now(&self) -> f64 {
        let base = self.controls.behaviour.self_share.unwrap_or(self.layout.self_share);
        (base + self.self_boost()).clamp(0.0, 1.0)
    }

    /// The buyer `id` has just appeared: give it a party, a basket and companions when those are on.
    pub(super) fn after_buyer_spawn(&mut self, id: u32, p: Pt, spot: Pt, until: f64) {
        self.ext.buyers += 1;
        let b = self.controls.behaviour.clone();
        if !b.parties() && b.basket.is_none() {
            return;
        }
        let party = if b.parties() {
            let (lo, hi) = b.group_size;
            self.rng.range(lo.min(hi), hi.max(lo)).round().max(1.0) as u32
        } else {
            1
        };
        let items = match b.basket {
            Some((lo, hi)) => self.rng.range(lo.min(hi), hi.max(lo)).round().max(1.0) as u32,
            None => 0,
        };
        if let Some(a) = self.agents.iter_mut().find(|a| a.id == id) {
            a.party = party;
            a.items = items;
        }
        self.ext.party_people += party;
        for k in 1..party {
            // companions walk in with the buyer, browse beside them and leave when they leave
            let off = [p[0] + 0.35 * k as f64, p[1]];
            self.spawn(
                off,
                PersonKind::Shopper,
                Goal::Browse {
                    spot,
                    until,
                    buyer: false,
                },
                1.0,
            );
        }
    }

    /// Service time multiplier for the person `id` at checkout `i` (1.0 when nothing applies).
    pub(super) fn service_factor(&self, id: u32, i: usize) -> f64 {
        let Some(a) = self.agents.iter().find(|a| a.id == id) else {
            return 1.0;
        };
        let mut f = 1.0;
        if a.party > 1 {
            f *= GROUP_SERVICE_FACTOR;
        }
        if let Some((lo, hi)) = self.controls.behaviour.basket
            && a.items > 0
        {
            let mean = ((lo + hi) / 2.0).max(1.0);
            f *= (a.items as f64 / mean).clamp(0.3, 3.0);
        }
        f * self.lane_factor(i)
            * if a.fast {
                super::assumptions::LINE_BUSTER_SERVICE_FACTOR
            } else {
                1.0
            }
    }

    /// Patience and jockeying, checked once a second.
    pub(super) fn behaviour_tick(&mut self) {
        let (patience, jockey) = {
            let b = &self.controls.behaviour;
            (b.patience_min, b.jockey)
        };
        if patience.is_none() && !jockey {
            return;
        }
        if self.t < self.ext.next_behaviour {
            return;
        }
        self.ext.next_behaviour = self.t + 1.0;
        if let Some(p) = patience {
            self.renege(p * 60.0);
        }
        if jockey && !self.controls.single_line {
            self.jockey_pass();
        }
    }

    fn renege(&mut self, limit_s: f64) {
        let idx: HashMap<u32, usize> = self.agents.iter().enumerate().map(|(i, a)| (a.id, i)).collect();
        let mut gone: Vec<u32> = vec![];
        for line in &self.lines {
            for id in line {
                if let Some(&i) = idx.get(id)
                    && matches!(self.agents[i].goal, Goal::Queue)
                    && self.t - self.agents[i].join_t > limit_s
                {
                    gone.push(*id);
                }
            }
        }
        let to = self.layout.entrance_out;
        for id in gone {
            for line in self.lines.iter_mut() {
                line.retain(|x| *x != id);
            }
            if let Some(a) = self.agents.iter_mut().find(|a| a.id == id) {
                a.goal = Goal::Exit(to);
                a.arrived = false;
            }
            self.ext.reneged += 1;
        }
    }

    /// The person at the back of a line moves to an open line that is 3 or more shorter (once).
    fn jockey_pass(&mut self) {
        let anchor = self.anchor();
        let mut lines: Vec<(usize, usize)> = vec![]; // (till index, line index)
        for (i, till) in self.tills.iter().take(self.layout.n_staffed).enumerate() {
            if (i == anchor || till.open) && !lines.iter().any(|&(_, l)| l == till.line) {
                lines.push((i, till.line));
            }
        }
        if lines.len() < 2 {
            return;
        }
        for &(_, from) in &lines {
            let len = self.lines[from].len();
            if len < 4 {
                continue;
            }
            let Some(&back) = self.lines[from].back() else { continue };
            let Some(ai) = self.agents.iter().position(|a| a.id == back) else {
                continue;
            };
            if self.agents[ai].jockeyed || !matches!(self.agents[ai].goal, Goal::Queue) {
                continue;
            }
            let items = self.agents[ai].items;
            let target = lines
                .iter()
                .filter(|&&(i, l)| l != from && self.lines[l].len() + 3 <= len && self.lane_allowed(i, items))
                .min_by_key(|&&(_, l)| self.lines[l].len())
                .map(|&(_, l)| l);
            if let Some(to) = target {
                self.lines[from].pop_back();
                self.lines[to].push_back(back);
                self.agents[ai].jockeyed = true;
                self.ext.jockeyed += 1;
            }
        }
    }

    /// A buyer who is ready to pay sees a long line and leaves (`balk_at`).
    pub(super) fn balks(&mut self, idx: usize) -> bool {
        // a timed cut-off in a plan run: nobody joins (they are asked to come back later)
        if self.ext.queue_closed {
            self.ext.balked += 1;
            self.agents[idx].goal = Goal::Exit(self.layout.entrance_out);
            return true;
        }
        // the automated line barrier (off unless the server switches it on)
        if let Some(h) = self.ext.gate_hold
            && self.queue_len() as u32 >= h
        {
            self.ext.balked += 1;
            self.ext.gate_held += 1;
            self.agents[idx].goal = Goal::Exit(self.layout.entrance_out);
            return true;
        }
        let Some(n) = self.controls.behaviour.balk_at else {
            return false;
        };
        let items = self.agents[idx].items;
        let shortest = self
            .shortest_open_line_for(items)
            .map(|l| self.lines[l].len())
            .unwrap_or(0);
        if shortest as u32 > n {
            self.ext.balked += 1;
            self.agents[idx].goal = Goal::Exit(self.layout.entrance_out);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_piecewise_linear_and_flat_at_the_ends() {
        let b = Behaviour {
            arrival_curve: Some(vec![(0.0, 2.0), (10.0, 12.0)]),
            ..Behaviour::default()
        };
        assert_eq!(b.curve_at(-5.0), Some(2.0));
        assert_eq!(b.curve_at(5.0), Some(7.0));
        assert_eq!(b.curve_at(30.0), Some(12.0));
        assert_eq!(Behaviour::default().curve_at(5.0), None);
    }

    #[test]
    fn presets_are_listed_with_labels_and_parse() {
        let all = behaviour_presets();
        assert_eq!(all.len(), 4);
        assert!(
            all.iter()
                .all(|p| !p.label.is_empty() && p.behaviour.arrival_curve.is_some())
        );
        assert_eq!(
            BehaviourPreset::parse("weekday_lunch"),
            Some(BehaviourPreset::WeekdayLunch)
        );
        assert_eq!(BehaviourPreset::parse("event-burst"), Some(BehaviourPreset::EventBurst));
        assert!(BehaviourPreset::parse("nope").is_none());
        let mut c = Controls::default();
        BehaviourPreset::ElderlyMorning.apply(&mut c);
        assert!((c.walk_speed - 0.9).abs() < 1e-9);
        assert_eq!(c.behaviour.patience_min, Some(20.0));
    }
}
