//! Simulator hints for a space: where the queue line forms (slot paths for each barrier mode),
//! spawn/exit points and browse spots. For now only the demo concourse is described; other spaces
//! get a generic layout derived from their zones.

use proto::Pt;
use serde::{Deserialize, Serialize};
use space::{Space, ZoneKind, bbox, contains};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Barrier {
    Straight,
    Folded,
}

#[derive(Clone, Debug)]
pub struct SimLayout {
    pub lanes: Vec<Pt>,       // where the customer stands at each till
    pub staff_posts: Vec<Pt>, // where the cashier stands for each till
    pub staff_home: Pt,       // where extra staff come from
    pub entrance: Pt,         // just inside the main entrance
    pub entrance_out: Pt,     // just outside (despawn)
    pub west: (Pt, Pt),       // spawn/despawn segment for the concourse west end
    pub east: (Pt, Pt),
    pub browse: Vec<Pt>,
    pub group_spot: Pt, // where a stationary group gathers (passage, away from the queue)
    pub gate_x: f64,    // passers counted when crossing this x inside the passage
    pub passage: Vec<Pt>,
    pub entry: Vec<Pt>,
    pub queue_zone: Vec<Pt>,
    pub store_zone: Vec<Pt>,
}

fn seg(a: Pt, b: Pt, step: f64) -> Vec<Pt> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    let n = (len / step).round().max(1.0) as usize;
    (0..=n)
        .map(|i| [a[0] + dx * i as f64 / n as f64, a[1] + dy * i as f64 / n as f64])
        .collect()
}

fn path(segments: &[(Pt, Pt)]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::new();
    for &(a, b) in segments {
        for p in seg(a, b, 0.6) {
            if out
                .last()
                .is_none_or(|l| ((l[0] - p[0]).powi(2) + (l[1] - p[1]).powi(2)).sqrt() > 0.3)
            {
                out.push(p);
            }
        }
    }
    out
}

impl SimLayout {
    pub fn for_space(space: &Space) -> SimLayout {
        let zone = |k: ZoneKind| space.first_zone(k).map(|z| z.poly.clone()).unwrap_or_default();
        let lanes: Vec<Pt> = space
            .service_points
            .first()
            .map(|s| s.lanes.iter().map(|l| l.pos).collect())
            .unwrap_or_default();
        SimLayout {
            staff_posts: lanes.iter().map(|p| [p[0], p[1] - 1.8]).collect(),
            lanes,
            staff_home: [19.3, 5.0],
            entrance: [3.5, 13.6],
            entrance_out: [3.5, 13.95],
            west: ([0.15, 10.8], [0.15, 12.2]),
            east: ([19.85, 10.8], [19.85, 12.2]),
            browse: vec![
                [4.3, 4.0],
                [9.0, 4.0],
                [4.3, 7.0],
                [11.0, 7.2],
                [4.6, 9.7],
                [1.4, 4.0],
                [11.8, 3.6],
                [1.4, 8.5],
                [9.0, 1.2],
                [4.3, 1.2],
            ],
            group_spot: [7.0, 11.4],
            gate_x: 9.0,
            passage: zone(ZoneKind::Passage),
            entry: zone(ZoneKind::Entry),
            queue_zone: zone(ZoneKind::Queue),
            store_zone: zone(ZoneKind::Open),
        }
    }

    /// Ordered queue slots for a line: index 0 is the head (next to be served).
    /// Line 0 forms in the stanchions in front of Checkout A; line 1 is the second lane's own line,
    /// which forms on the entrance side, so a long lane-2 line spills toward the entrance.
    pub fn slots(&self, line: usize, barrier: Barrier, reroute: bool) -> Vec<Pt> {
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

    pub fn passage_bbox(&self) -> (f64, f64, f64, f64) {
        bbox(&self.passage)
    }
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
}
