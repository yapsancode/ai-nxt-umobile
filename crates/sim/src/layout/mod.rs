//! Simulator hints for a space: where each queue line forms (slot paths per barrier mode), the
//! shared overflow route toward the entrance and the walkway, spawn/exit points, browse spots and
//! the site's default rates. One constructor per site id: the pop-up concourse keeps its hand-made
//! paths exactly; any other space (the mall supermarket) gets its paths generated from the till
//! positions, the queue zone and the gates in the `Space`.

use proto::Pt;
use serde::{Deserialize, Serialize};
use space::{FixtureKind, LaneKind, LaneOpts, OpeningKind, Space, ZoneKind, area, bbox, contains};

mod generate;
mod geometry;
mod presets;
mod sites;
mod venues;

use geometry::path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Barrier {
    /// No barriers (the default for new plans): staff guide the line; it forms like `Straight`.
    None,
    Straight,
    Folded,
}

/// One of the three scenario presets for a site.
#[derive(Clone, Debug)]
pub struct PresetSpec {
    pub name: &'static str,
    pub checkout_per_min: f64,
    pub passers_per_min: Option<f64>,
    pub tills: u32,
    /// Observe and Spot start from a plain floor (straight barrier, no reroute, no shared line).
    pub reset_layout: bool,
}

/// Default controls of a site.
#[derive(Clone, Debug)]
pub struct SiteDefaults {
    pub checkout_per_min: f64,
    pub passers_per_min: f64,
    pub service_s: f64,
    pub tills: u32,
}

#[derive(Clone, Debug)]
struct Generated {
    /// `[line][folded]` lane slots: 0 = single file, 1 = double file.
    lane: Vec<[Vec<Pt>; 2]>,
    /// The shared snake line used when every till is fed from one line.
    snake: Vec<Pt>,
    /// Overflow beyond the lanes: `[reroute]` 0 = toward the entrance and walkway, 1 = into a store aisle.
    spill: [Vec<Pt>; 2],
}

#[derive(Clone, Debug)]
pub struct SimLayout {
    pub site_id: String,
    pub lanes: Vec<Pt>, // where the customer stands at each till (staffed first, then self-checkouts)
    pub kinds: Vec<LaneKind>, // per till
    pub lane_ids: Vec<String>,
    pub lane_labels: Vec<String>, // "Checkout 1", "Self-checkout 2": what people read
    /// Per lane: kiosk help, pickup wait, appointments (all off by default).
    pub lane_opts: Vec<LaneOpts>,
    /// The plan has queue barriers (posts). Built-in sites count as having them.
    pub has_barriers: bool,
    pub n_staffed: usize,
    pub staff_posts: Vec<Pt>, // where the cashier stands for each staffed till
    pub staff_home: Pt,       // where extra staff come from
    pub entrance: Pt,         // just inside the main entrance
    pub entrance_out: Pt,     // just outside (despawn)
    pub exit_out: Pt,         // where people who paid leave
    pub exit_p_main: f64,     // share of paid customers leaving by `exit_out`
    pub exit_p_west: f64,     // ... by the west end (the rest by the east end)
    pub browse_exit: Pt,      // where people leave who only looked around
    pub west: (Pt, Pt),       // spawn/despawn segment for the walkway west end
    pub east: (Pt, Pt),
    pub browse: Vec<Pt>,
    pub group_spot: Pt, // where a stationary group gathers (passage, away from the queue)
    pub gate_x: f64,    // passers counted when crossing this coordinate (along the walkway)
    /// Which coordinate runs along the walkway: 0 = x (the usual), 1 = y (a walkway along a side wall).
    pub passage_axis: usize,
    /// Which coordinate people spread along when they appear at the entrance.
    pub entrance_axis: usize,
    /// Built from an editor plan: people are never placed inside a fixture.
    pub robust: bool,
    pub passage: Vec<Pt>,
    pub entry: Vec<Pt>,
    pub queue_zone: Vec<Pt>,
    pub store_zone: Vec<Pt>,
    // names used in alerts and the zone records
    pub queue_zone_id: String,
    pub passage_zone_id: String,
    pub entry_zone_id: String,
    pub queue_name: String,
    // behaviour
    /// Buyers appear at a browse spot inside the store instead of at the entrance.
    pub buyers_in_store: bool,
    pub buyer_dwell_s: (f64, f64),
    pub browse_dwell_s: (f64, f64),
    /// Shoppers who only look around, entering per minute at the reference demand.
    pub browse_per_min: f64,
    /// Checkout demand (per min) at which `browse_per_min` applies; 0 = the browse rate is fixed.
    pub browse_ref_demand: f64,
    /// Chance a browser moves on to another spot instead of leaving.
    pub browse_hop_p: f64,
    /// Shoppers already in the store when the floor starts, spread over their dwell.
    pub initial_browsers: usize,
    /// Share of buyers who pick a self-checkout.
    pub self_share: f64,
    /// Self-checkout service time as a multiple of the staffed one.
    pub self_factor: f64,
    /// Queue length above which newcomers may walk out; `None` = line capacity + 6.
    pub abandon_fixed: Option<usize>,
    pub defaults: SiteDefaults,
    pub presets: [PresetSpec; 3],
    /// Situation demand is written for the concourse; this scales it to the site.
    pub demand_scale: f64,
    /// Offers the "one shared line" response.
    pub single_line: bool,
    generated: Option<Generated>,
}

impl SimLayout {
    /// Number of separate lines: one per staffed till, plus one shared line for the self-checkouts.
    pub fn n_lines(&self) -> usize {
        self.n_staffed + usize::from(self.kinds.len() > self.n_staffed)
    }

    pub fn has_self(&self) -> bool {
        self.kinds.len() > self.n_staffed
    }

    /// The slots of one line before any shared overflow: where the line forms in the lane, and
    /// (concourse) the whole hand-made path including its own overflow.
    pub fn lane_slots(&self, line: usize, barrier: Barrier, reroute: bool, single_line: bool) -> Vec<Pt> {
        match &self.generated {
            None => self.slots(line, barrier, reroute),
            Some(g) => {
                if line < self.n_staffed && single_line {
                    return if line == 0 { g.snake.clone() } else { vec![] };
                }
                g.lane
                    .get(line)
                    .map(|l| l[usize::from(barrier == Barrier::Folded)].clone())
                    .unwrap_or_default()
            }
        }
    }

    /// The overflow route the staffed lines share once their lanes are full (empty on the concourse).
    pub fn spill_slots(&self, reroute: bool) -> Vec<Pt> {
        self.generated
            .as_ref()
            .map(|g| g.spill[usize::from(reroute)].clone())
            .unwrap_or_default()
    }

    /// Does this line continue into the shared overflow route?
    pub fn shares_spill(&self, line: usize) -> bool {
        self.generated.is_some() && line < self.n_staffed
    }

    /// Ordered queue slots for a line: index 0 is the head (next to be served).
    /// Concourse: line 0 forms in the stanchions in front of Checkout A; line 1 is the second
    /// lane's own line, which forms on the entrance side, so a long lane-2 line spills toward the
    /// entrance. Generated sites: the lane followed by the shared overflow route.
    pub fn slots(&self, line: usize, barrier: Barrier, reroute: bool) -> Vec<Pt> {
        if self.generated.is_some() {
            let mut v = self.lane_slots(line, barrier, reroute, false);
            if self.shares_spill(line) {
                v.extend(self.spill_slots(reroute));
            }
            return v;
        }
        if line == 1 {
            return path(&[
                ([8.5, 9.35], [8.5, 9.95]),
                ([7.9, 10.15], [6.7, 10.15]),
                ([6.1, 10.8], [3.6, 13.3]),
                ([3.0, 13.5], [2.4, 13.3]),
                ([1.8, 12.9], [0.6, 11.2]),
                ([5.4, 10.9], [3.0, 11.0]),
            ]);
        }
        let barrier = if barrier == Barrier::None {
            Barrier::Straight
        } else {
            barrier
        };
        let row1 = ([17.4, 8.35], [13.6, 8.35]);
        let row2 = ([13.6, 9.15], [17.9, 9.15]);
        let row3 = ([17.9, 9.75], [13.6, 9.75]);
        // spill toward the entrance: along the passage, then into the entry zone
        let to_entrance = [
            ([12.2, 11.65], [6.2, 11.65]),
            ([5.6, 12.15], [3.8, 13.3]),
            ([3.1, 13.3], [1.0, 12.4]),
            ([1.0, 11.4], [0.6, 11.0]),
            ([11.6, 11.0], [6.2, 11.0]),
        ];
        // reroute: back into the shop along the aisle by the shelves, then along the back wall
        let into_store = [
            ([12.9, 7.5], [12.0, 6.6]),
            ([12.0, 6.0], [12.0, 1.2]),
            ([11.4, 1.0], [1.4, 1.0]),
        ];
        let column = [([12.9, 8.9], [12.9, 10.1]), ([12.6, 10.9], [12.6, 10.9])];
        let mut segs: Vec<(Pt, Pt)> = vec![row1];
        match (barrier, reroute) {
            (Barrier::Straight, false) => {
                segs.extend(column);
                segs.extend(to_entrance);
            }
            (Barrier::Folded, false) => {
                segs.push(row2);
                segs.extend([
                    ([18.6, 9.7], [18.4, 10.3]),
                    ([17.8, 10.9], [17.2, 11.5]),
                    ([16.6, 11.65], [12.8, 11.65]),
                ]);
                segs.extend(to_entrance);
            }
            (Barrier::Straight, true) => {
                segs.extend(into_store);
                segs.extend(column);
                segs.extend(to_entrance);
            }
            (Barrier::Folded, true) => {
                segs.extend([row2, row3, ([12.9, 9.3], [12.9, 8.1])]);
                segs.extend(into_store);
                segs.extend([([12.6, 10.9], [12.6, 10.9])]);
                segs.extend(to_entrance);
            }
            (Barrier::None, _) => unreachable!("mapped to Straight above"),
        }
        path(&segs)
    }

    /// How many slots before the line first enters the passage.
    pub fn slots_before_passage(&self, slots: &[Pt]) -> usize {
        slots.iter().position(|p| self.in_passage(*p)).unwrap_or(slots.len())
    }

    pub fn in_passage(&self, p: Pt) -> bool {
        contains(&self.passage, p)
    }

    pub fn in_entry(&self, p: Pt) -> bool {
        contains(&self.entry, p)
    }

    /// The walkway's extent along its long axis (`passage_axis`).
    pub fn passage_along(&self) -> (f64, f64) {
        let (x0, y0, x1, y1) = bbox(&self.passage);
        if self.passage_axis == 0 { (x0, x1) } else { (y0, y1) }
    }

    /// How wide the walkway is, across its long axis.
    pub fn passage_across(&self) -> f64 {
        let (x0, y0, x1, y1) = bbox(&self.passage);
        if self.passage_axis == 0 { y1 - y0 } else { x1 - x0 }
    }

    /// What people read for checkout `i` ("Checkout 2").
    pub fn lane_label(&self, i: usize) -> String {
        self.lane_labels
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Checkout {}", i + 1))
    }
}

/// Can the simulator run this floor plan? The plan's own check (`space::check`) plus building the
/// layout the simulator uses; a failure there becomes an error message, never a panic.
pub fn check_space(space: &Space) -> space::SpaceCheck {
    let mut c = space::check(space);
    if c.ok {
        match SimLayout::try_for_space(space) {
            Ok(l) => c.lines = l.n_lines(),
            Err(e) => {
                c.errors
                    .push(format!("Flowline could not lay out the lines for this plan ({e})."));
                c.ok = false;
            }
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_and_reroute_hold_more_before_the_passage() {
        let l = SimLayout::for_space(&Space::demo_concourse());
        let straight = l.slots_before_passage(&l.slots(0, Barrier::Straight, false));
        let folded = l.slots_before_passage(&l.slots(0, Barrier::Folded, false));
        let reroute = l.slots_before_passage(&l.slots(0, Barrier::Straight, true));
        let lane2 = l.slots_before_passage(&l.slots(1, Barrier::Straight, false));
        assert!((8..=12).contains(&straight), "straight holds {straight}");
        assert!(folded >= straight + 5, "folded holds {folded}");
        assert!(reroute >= straight + 15, "reroute holds {reroute}");
        assert!((3..=7).contains(&lane2), "lane 2 holds {lane2}");
        assert!(l.slots(0, Barrier::Straight, false).len() > 40);
    }

    #[test]
    fn slots_are_walkable() {
        let space = Space::demo_concourse();
        let l = SimLayout::for_space(&space);
        for b in [Barrier::Straight, Barrier::Folded] {
            for r in [false, true] {
                for p in l.slots(0, b, r).into_iter().chain(l.slots(1, b, r)) {
                    assert!(
                        !space.solid_at(p),
                        "slot {p:?} is inside a fixture ({b:?}, reroute {r})"
                    );
                }
            }
        }
    }

    #[test]
    fn supermarket_has_ten_tills_and_seven_lines() {
        let space = Space::demo_supermarket();
        let l = SimLayout::for_space(&space);
        assert_eq!((l.n_staffed, l.lanes.len(), l.n_lines()), (6, 10, 7));
        assert_eq!(l.staff_posts.len(), 6);
        assert!(l.browse.len() >= 25, "{} browse spots", l.browse.len());
        for p in &l.browse {
            assert!(!space.solid_at(*p), "browse spot {p:?}");
        }
    }

    #[test]
    fn supermarket_paths_are_walkable_and_spill_into_the_walkway() {
        let space = Space::demo_supermarket();
        let l = SimLayout::for_space(&space);
        for single in [false, true] {
            for b in [Barrier::Straight, Barrier::Folded] {
                for r in [false, true] {
                    for line in 0..l.n_lines() {
                        let lane = l.lane_slots(line, b, r, single);
                        for p in lane.iter().chain(l.spill_slots(r).iter()) {
                            assert!(!space.solid_at(*p), "slot {p:?} (line {line}, {b:?}, reroute {r})");
                        }
                    }
                }
            }
        }
        let lane = l.lane_slots(0, Barrier::Straight, false, false);
        let spill = l.spill_slots(false);
        let before = lane.len() + l.slots_before_passage(&spill);
        assert!(
            (10..=30).contains(&before),
            "first line holds {before} before the walkway"
        );
        let folded = l.lane_slots(0, Barrier::Folded, false, false).len();
        assert!(
            folded >= lane.len() + 3,
            "double file {folded} vs single {}",
            lane.len()
        );
        // reroute keeps the line inside the store
        let aisle = l.spill_slots(true);
        assert_eq!(l.slots_before_passage(&aisle), aisle.len());
        assert!(aisle.len() > 40);
        // the shared snake holds far more than one lane
        assert!(l.lane_slots(0, Barrier::Straight, false, true).len() > 60);
    }
}
