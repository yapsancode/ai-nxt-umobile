//! Simulator hints for a space: where each queue line forms (slot paths per barrier mode), the
//! shared overflow route toward the entrance and the walkway, spawn/exit points, browse spots and
//! the site's default rates. One constructor per site id: the pop-up concourse keeps its hand-made
//! paths exactly; any other space (the mall supermarket) gets its paths generated from the till
//! positions, the queue zone and the gates in the `Space`.

use proto::Pt;
use serde::{Deserialize, Serialize};
use space::{FixtureKind, LaneKind, OpeningKind, Space, ZoneKind, bbox, contains};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Barrier {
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
    pub gate_x: f64,    // passers counted when crossing this x inside the passage
    pub passage: Vec<Pt>,
    pub entry: Vec<Pt>,
    pub queue_zone: Vec<Pt>,
    pub store_zone: Vec<Pt>,
    // names used in alerts and the zone records
    pub queue_zone_id: String,
    pub passage_zone_id: String,
    pub entry_zone_id: String,
    pub queue_name: String,
    pub till_word: &'static str,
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

/// Points every `step` metres of arc length along a polyline (corners carry the remainder over).
fn polyline(pts: &[Pt], step: f64) -> Vec<Pt> {
    let Some(&first) = pts.first() else { return vec![] };
    let mut out = vec![first];
    let mut carry = 0.0;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = libm::hypot(b[0] - a[0], b[1] - a[1]);
        if len < 1e-9 {
            continue;
        }
        let mut s = step - carry;
        while s <= len + 1e-9 {
            out.push([a[0] + (b[0] - a[0]) * s / len, a[1] + (b[1] - a[1]) * s / len]);
            s += step;
        }
        carry = len - (s - step);
    }
    out
}

fn double_file(head: Pt, dir: Pt, len: f64) -> Vec<Pt> {
    let perp = [-dir[1], dir[0]];
    let rows = (len / 0.6).floor() as usize;
    let mut out = vec![head];
    for r in 1..=rows {
        let c = [head[0] + dir[0] * 0.6 * r as f64, head[1] + dir[1] * 0.6 * r as f64];
        for side in [-1.0, 1.0] {
            out.push([c[0] + perp[0] * 0.32 * side, c[1] + perp[1] * 0.32 * side]);
        }
    }
    out
}

/// Where the cashier stands: behind the till counter next to the customer's lane (the nearest
/// counter labelled "Till"), or straight behind the customer if the plan has none.
fn staff_post(space: &Space, stand: Pt, dir: Pt) -> Pt {
    let best = space
        .fixtures
        .iter()
        .filter(|f| f.kind == FixtureKind::Counter && f.label.starts_with("Till"))
        .map(|f| bbox(&f.poly))
        .min_by(|a, b| {
            let d = |c: &(f64, f64, f64, f64)| libm::hypot((c.0 + c.2) / 2.0 - stand[0], (c.1 + c.3) / 2.0 - stand[1]);
            d(a).total_cmp(&d(b))
        });
    match best {
        Some((x0, y0, x1, y1)) => {
            let behind = if dir[1] < 0.0 { y1 + 0.7 } else { y0 - 0.7 };
            [(x0 + x1) / 2.0, behind]
        }
        None => [stand[0], stand[1] - dir[1] * 2.1],
    }
}

fn clear(space: &Space, p: Pt, r: f64) -> bool {
    !space.solid_at(p)
        && [[r, 0.0], [-r, 0.0], [0.0, r], [0.0, -r]]
            .iter()
            .all(|o| !space.solid_at([p[0] + o[0], p[1] + o[1]]))
}

impl SimLayout {
    /// The layout for a site: hand-made for the concourse, generated for everything else.
    pub fn for_space(space: &Space) -> SimLayout {
        if space.id == "demo-concourse" {
            SimLayout::concourse(space)
        } else {
            SimLayout::generated(space)
        }
    }

    fn concourse(space: &Space) -> SimLayout {
        let zone = |k: ZoneKind| space.first_zone(k).map(|z| z.poly.clone()).unwrap_or_default();
        let sp = space.service_points.first();
        let lanes: Vec<Pt> = sp.map(|s| s.lanes.iter().map(|l| l.pos).collect()).unwrap_or_default();
        let kinds: Vec<LaneKind> = sp.map(|s| s.lanes.iter().map(|l| l.kind).collect()).unwrap_or_default();
        SimLayout {
            site_id: space.id.clone(),
            n_staffed: lanes.len(),
            staff_posts: lanes.iter().map(|p| [p[0], p[1] - 1.8]).collect(),
            lane_ids: sp
                .map(|s| s.lanes.iter().map(|l| l.id.clone()).collect())
                .unwrap_or_default(),
            lanes,
            kinds,
            staff_home: [19.3, 5.0],
            entrance: [3.5, 13.6],
            entrance_out: [3.5, 13.95],
            exit_out: [3.5, 13.95],
            exit_p_main: 0.7,
            exit_p_west: 0.15,
            browse_exit: [3.5, 13.95],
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
            queue_zone_id: "checkout_a".into(),
            passage_zone_id: "passage".into(),
            entry_zone_id: "entry".into(),
            queue_name: "Checkout A".into(),
            till_word: "lane",
            buyers_in_store: false,
            buyer_dwell_s: (4.0, 12.0),
            browse_dwell_s: (20.0, 60.0),
            browse_per_min: 3.0,
            browse_ref_demand: 0.0,
            browse_hop_p: 0.0,
            initial_browsers: 0,
            self_share: 0.0,
            self_factor: 1.0,
            abandon_fixed: Some(14),
            defaults: SiteDefaults {
                checkout_per_min: 6.0,
                passers_per_min: 18.0,
                service_s: 10.0,
                tills: 1,
            },
            presets: [
                PresetSpec {
                    name: "1 Observe flow: 6/min to checkout, one lane",
                    checkout_per_min: 6.0,
                    passers_per_min: Some(18.0),
                    tills: 1,
                    reset_layout: true,
                },
                PresetSpec {
                    name: "2 Spot a queue: 12/min to checkout, one lane serving 6/min",
                    checkout_per_min: 12.0,
                    passers_per_min: Some(18.0),
                    tills: 1,
                    reset_layout: true,
                },
                PresetSpec {
                    name: "3 Respond: lane 2 opens; rush easing to 8/min",
                    checkout_per_min: 8.0,
                    passers_per_min: None,
                    tills: 2,
                    reset_layout: false,
                },
            ],
            demand_scale: 1.0,
            single_line: false,
            generated: None,
        }
    }

    /// Build a layout from the space: slot paths for N lines from each till's position and the
    /// direction of the queue zone, the overflow routes from the entry gate and the walkway.
    fn generated(space: &Space) -> SimLayout {
        let zone = |k: ZoneKind| space.first_zone(k).map(|z| z.poly.clone()).unwrap_or_default();
        let sp = space.service_points.first().expect("a service point");
        // staffed tills first, then self-checkouts (their lines are numbered the same way)
        let mut order: Vec<&space::Lane> = sp.lanes.iter().filter(|l| l.kind == LaneKind::Staffed).collect();
        let n_staffed = order.len();
        order.extend(sp.lanes.iter().filter(|l| l.kind == LaneKind::SelfCheckout));
        let lanes: Vec<Pt> = order.iter().map(|l| l.pos).collect();
        let kinds: Vec<LaneKind> = order.iter().map(|l| l.kind).collect();
        let lane_ids: Vec<String> = order.iter().map(|l| l.id.clone()).collect();
        let passage = zone(ZoneKind::Passage);
        let (px0, py0, px1, py1) = bbox(&passage);
        let queue_zone = zone(ZoneKind::Queue);
        let (_, qy0, _, qy1) = bbox(&queue_zone);
        // the line extends from the till toward the queue zone's far edge ("back": smaller y here)
        let dir: Pt = if qy0 + (qy1 - qy0) / 2.0 < lanes.first().map_or(0.0, |p| p[1]) {
            [0.0, -1.0]
        } else {
            [0.0, 1.0]
        };
        let staffed: Vec<Pt> = lanes[..n_staffed].to_vec();
        let selfs: Vec<Pt> = lanes[n_staffed..].to_vec();
        let back_y = if dir[1] < 0.0 { qy0 + 0.1 } else { qy1 - 0.1 };
        let lane_len = |p: Pt| ((back_y - p[1]).abs()).max(0.6);
        // gates
        let gate = |word: &str| {
            space
                .openings
                .iter()
                .find(|o| o.kind == OpeningKind::Door && o.label.as_deref().is_some_and(|l| l.contains(word)))
                .map(|o| [(o.a[0] + o.b[0]) / 2.0, (o.a[1] + o.b[1]) / 2.0])
        };
        let entry_c = gate("Entry").expect("an entry gate");
        let exit_c = gate("Exit").expect("an exit gate");
        let fy = entry_c[1];
        // lines
        let mut lane: Vec<[Vec<Pt>; 2]> = vec![];
        for &p in &staffed {
            let len = lane_len(p);
            lane.push([
                polyline(&[p, [p[0] + dir[0] * len, p[1] + dir[1] * len]], 0.6),
                double_file(p, dir, len),
            ]);
        }
        if !selfs.is_empty() {
            let cx = selfs.iter().map(|p| p[0]).sum::<f64>() / selfs.len() as f64;
            let head = [cx, selfs[0][1] + dir[1] * 3.0];
            lane.push([
                polyline(&[head, [head[0], head[1] + dir[1] * 8.0]], 0.6),
                double_file(head, dir, 8.0),
            ]);
        }
        // overflow, first toward the entrance gate and out into the walkway
        let first_x = staffed.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        let start = [first_x - 1.9, back_y + dir[1] * 0.7];
        let (rx0, rx1) = (entry_c[0] - 3.0, entry_c[0] + 10.5);
        let rows = [py0 + 0.9, py0 + 1.7, py0 + 2.5];
        let to_walkway = polyline(
            &[
                start,
                [entry_c[0], start[1]],
                [entry_c[0], fy - 0.2],
                [entry_c[0], rows[0]],
                [rx1, rows[0]],
                [rx1, rows[1]],
                [rx0, rows[1]],
                [rx0, rows[2]],
                [rx1, rows[2]],
            ],
            0.6,
        );
        // ... or into a store aisle: find the free corridor nearest the entrance, then the back aisle
        let cross_y = back_y + dir[1] * 3.6;
        let mut cx = start[0];
        // an aisle: a straight run of at least 8 m of clear floor north of the cross aisle
        while cx > 1.0 && !(0..32).all(|k| clear(space, [cx, cross_y - k as f64 * 0.25], 0.7)) {
            cx -= 0.25;
        }
        let mut ty = cross_y;
        while ty > 1.0 && clear(space, [cx, ty - 0.25], 0.7) {
            ty -= 0.25;
        }
        let aisle = polyline(
            &[start, [start[0], cross_y], [cx, cross_y], [cx, ty], [px1 * 0.7, ty]],
            0.6,
        );
        // one shared snake line across the cross aisle feeding every staffed till
        let (sx0, sx1) = (
            first_x - 0.6,
            staffed.iter().map(|p| p[0]).fold(f64::MIN, f64::max) + 0.6,
        );
        let (hx, y0) = ((sx0 + sx1) / 2.0, back_y + dir[1] * 0.2);
        let ys: Vec<f64> = (0..4).map(|k| y0 + dir[1] * 0.8 * k as f64).collect();
        let snake = polyline(
            &[
                [hx, ys[0]],
                [sx0, ys[0]],
                [sx0, ys[1]],
                [sx1, ys[1]],
                [sx1, ys[2]],
                [sx0, ys[2]],
                [sx0, ys[3]],
                [sx1, ys[3]],
            ],
            0.6,
        );
        // browse spots: a 2 m grid of clear floor in the open zone, plus a spot beside each display
        let store_zone = zone(ZoneKind::Open);
        let (ox0, oy0, ox1, oy1) = bbox(&store_zone);
        let mut browse: Vec<Pt> = vec![];
        let mut y = oy0 + 1.0;
        while y < oy1 {
            let mut x = ox0 + 1.0;
            while x < ox1 {
                if contains(&store_zone, [x, y]) && clear(space, [x, y], 0.55) {
                    browse.push([x, y]);
                }
                x += 2.0;
            }
            y += 2.0;
        }
        for f in &space.fixtures {
            let shop = matches!(f.kind, FixtureKind::Table | FixtureKind::Counter)
                && !f.label.starts_with("Till")
                && !f.label.starts_with("Self");
            if shop {
                let (a, b, c, d) = bbox(&f.poly);
                for p in [
                    [(a + c) / 2.0, d + 0.9],
                    [c + 0.9, (b + d) / 2.0],
                    [a - 0.9, (b + d) / 2.0],
                ] {
                    if clear(space, p, 0.45) {
                        browse.push(p);
                    }
                }
            }
        }
        let staff_x = staffed.iter().map(|p| p[0]).sum::<f64>() / staffed.len().max(1) as f64;
        SimLayout {
            site_id: space.id.clone(),
            n_staffed,
            staff_posts: staffed.iter().map(|p| staff_post(space, *p, dir)).collect(),
            staff_home: [staff_x, lanes[0][1] - dir[1] * 3.5],
            entrance: [entry_c[0], fy - 0.9],
            entrance_out: [entry_c[0], fy + 0.7],
            exit_out: [exit_c[0], fy + 0.7],
            exit_p_main: 0.9,
            exit_p_west: 0.05,
            browse_exit: [entry_c[0], fy + 0.7],
            west: ([px0 + 0.15, py0 + 0.5], [px0 + 0.15, py1 - 0.5]),
            east: ([px1 - 0.15, py0 + 0.5], [px1 - 0.15, py1 - 0.5]),
            browse,
            group_spot: [px0 + (px1 - px0) * 0.55, py0 + 2.4],
            gate_x: (px0 + px1) / 2.0,
            passage,
            entry: zone(ZoneKind::Entry),
            queue_zone,
            store_zone,
            queue_zone_id: "checkout_a".into(),
            passage_zone_id: "passage".into(),
            entry_zone_id: "entry".into(),
            queue_name: "Checkout".into(),
            till_word: "till",
            buyers_in_store: true,
            buyer_dwell_s: (1.0, 4.0),
            browse_dwell_s: (25.0, 70.0),
            browse_per_min: 5.0,
            browse_ref_demand: 4.0,
            browse_hop_p: 0.93,
            initial_browsers: 55,
            self_share: 0.25,
            self_factor: 2.0,
            abandon_fixed: None,
            defaults: SiteDefaults {
                checkout_per_min: 4.0,
                passers_per_min: 30.0,
                service_s: 45.0,
                tills: 3,
            },
            presets: [
                PresetSpec {
                    name: "1 Observe flow: 4/min to checkout, 3 tills open",
                    checkout_per_min: 4.0,
                    passers_per_min: Some(30.0),
                    tills: 3,
                    reset_layout: true,
                },
                PresetSpec {
                    name: "2 Spot a queue: 13/min to checkout, 3 tills open (~4/min) plus the self-checkouts (~2.7/min)",
                    checkout_per_min: 13.0,
                    passers_per_min: Some(30.0),
                    tills: 3,
                    reset_layout: true,
                },
                PresetSpec {
                    name: "3 Respond: 5 tills open; rush easing to 5.5/min",
                    checkout_per_min: 5.5,
                    passers_per_min: None,
                    tills: 5,
                    reset_layout: false,
                },
            ],
            demand_scale: 1.0,
            single_line: true,
            lanes,
            kinds,
            lane_ids,
            generated: Some(Generated {
                lane,
                snake,
                spill: [to_walkway, aisle],
            }),
        }
    }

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
