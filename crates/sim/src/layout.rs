//! Simulator hints for a space: where each queue line forms (slot paths per barrier mode), the
//! shared overflow route toward the entrance and the walkway, spawn/exit points, browse spots and
//! the site's default rates. One constructor per site id: the pop-up concourse keeps its hand-made
//! paths exactly; any other space (the mall supermarket) gets its paths generated from the till
//! positions, the queue zone and the gates in the `Space`.

use proto::Pt;
use serde::{Deserialize, Serialize};
use space::{FixtureKind, LaneKind, OpeningKind, Space, ZoneKind, area, bbox, contains};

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
    pub lane_labels: Vec<String>, // "Checkout 1", "Self-checkout 2": what people read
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
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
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

/// Where the cashier stands: behind the checkout counter next to the customer's lane (the nearest
/// counter labelled "Checkout"), or straight behind the customer if the plan has none.
fn staff_post(space: &Space, stand: Pt, dir: Pt) -> Pt {
    let best = space
        .fixtures
        .iter()
        .filter(|f| f.kind == FixtureKind::Counter && f.label.starts_with("Checkout") && f.poly.len() >= 3)
        .map(|f| bbox(&f.poly))
        .min_by(|a, b| {
            let d = |c: &(f64, f64, f64, f64)| ((c.0 + c.2) / 2.0 - stand[0]).hypot((c.1 + c.3) / 2.0 - stand[1]);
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

#[derive(Clone, Copy)]
struct Gate {
    /// Centre of the opening.
    c: Pt,
    /// Unit axis vector pointing out of the shop (away from the queue area).
    n: Pt,
}

/// Which way the lines run: along y or x, away from the row of checkouts toward the queue area.
/// The row is the direction the checkouts are spread along; lines run across it. With one checkout
/// (or a square spread) the queue area's centre decides, on its dominant axis.
fn line_dir(space: &Space) -> Pt {
    let pos: Vec<Pt> = space.checkouts().iter().map(|c| c.pos).collect();
    let Some(&first) = pos.first() else { return [0.0, -1.0] };
    let Some(q) = space.first_zone(ZoneKind::Queue).filter(|z| z.poly.len() >= 3) else {
        return [0.0, -1.0];
    };
    let (qx0, qy0, qx1, qy1) = bbox(&q.poly);
    let (qc_x, qc_y) = ((qx0 + qx1) / 2.0, (qy0 + qy1) / 2.0);
    let (b0, b1) = (
        pos.iter()
            .fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p[0]), a.1.min(p[1]))),
        pos.iter()
            .fold((f64::MIN, f64::MIN), |a, p| (a.0.max(p[0]), a.1.max(p[1]))),
    );
    let (sx, sy) = (b1.0 - b0.0, b1.1 - b0.1);
    let vertical = if sx > sy + 1e-9 {
        true
    } else if sy > sx + 1e-9 {
        false
    } else {
        (qc_x - first[0]).abs() <= (qc_y - first[1]).abs()
    };
    if vertical {
        [0.0, if qc_y < first[1] { -1.0 } else { 1.0 }]
    } else {
        [if qc_x < first[0] { -1.0 } else { 1.0 }, 0.0]
    }
}

/// The plan with x and y swapped (a mirror image), so lines that run along x can be built with the
/// rules for lines along y.
fn transposed(space: &Space) -> Space {
    let sw = |p: Pt| [p[1], p[0]];
    let mut t = space.clone();
    t.width_m = space.depth_m;
    t.depth_m = space.width_m;
    for w in &mut t.walls {
        (w.a, w.b) = (sw(w.a), sw(w.b));
    }
    for o in &mut t.openings {
        (o.a, o.b) = (sw(o.a), sw(o.b));
    }
    for f in &mut t.fixtures {
        f.poly = f.poly.iter().map(|&p| sw(p)).collect();
    }
    for z in &mut t.zones {
        z.poly = z.poly.iter().map(|&p| sw(p)).collect();
    }
    for sp in &mut t.service_points {
        for l in &mut sp.lanes {
            l.pos = sw(l.pos);
        }
    }
    for c in &mut t.cameras {
        c.pos = sw(c.pos);
    }
    t
}

/// Starting rates for a plan drawn in the editor, from its size (a small shop is not a supermarket).
fn custom_defaults(n_staffed: usize, passage_len: f64) -> SiteDefaults {
    let service_s = 20.0;
    let tills = n_staffed.div_ceil(2).max(1) as u32;
    let cap = tills as f64 * 60.0 / service_s;
    SiteDefaults {
        checkout_per_min: ((cap * 0.8 * 10.0).round() / 10.0).max(1.0),
        passers_per_min: (30.0 * passage_len / 40.0).clamp(6.0, 60.0).round(),
        service_s,
        tills,
    }
}

fn builtin_presets() -> [PresetSpec; 3] {
    [
        PresetSpec {
            name: "1 Observe flow: 4/min to checkout, 3 checkouts open",
            checkout_per_min: 4.0,
            passers_per_min: Some(30.0),
            tills: 3,
            reset_layout: true,
        },
        PresetSpec {
            name: "2 Spot a queue: 13/min to checkout, 3 checkouts open (~4/min) plus the self-checkouts (~2.7/min)",
            checkout_per_min: 13.0,
            passers_per_min: Some(30.0),
            tills: 3,
            reset_layout: true,
        },
        PresetSpec {
            name: "3 Respond: 5 checkouts open; rush easing to 5.5/min",
            checkout_per_min: 5.5,
            passers_per_min: None,
            tills: 5,
            reset_layout: false,
        },
    ]
}

fn custom_presets(d: &SiteDefaults, n_staffed: usize) -> [PresetSpec; 3] {
    let per = 60.0 / d.service_s;
    let more = (d.tills as usize + 2).min(n_staffed).max(1) as u32;
    [
        PresetSpec {
            name: "1 Observe flow: a normal day, a few checkouts open",
            checkout_per_min: d.checkout_per_min,
            passers_per_min: Some(d.passers_per_min),
            tills: d.tills,
            reset_layout: true,
        },
        PresetSpec {
            name: "2 Spot a queue: more customers than the open checkouts can serve",
            checkout_per_min: ((d.tills as f64 * per * 1.6 * 10.0).round() / 10.0).max(2.0),
            passers_per_min: Some(d.passers_per_min),
            tills: d.tills,
            reset_layout: true,
        },
        PresetSpec {
            name: "3 Respond: more checkouts open; the rush eases",
            checkout_per_min: ((more as f64 * per * 0.9 * 10.0).round() / 10.0).max(2.0),
            passers_per_min: None,
            tills: more,
            reset_layout: false,
        },
    ]
}

impl SimLayout {
    /// The layout for a site: hand-made for the concourse, generated for everything else. The plan
    /// must pass `crate::check_space` (the servers only simulate plans that did).
    pub fn for_space(space: &Space) -> SimLayout {
        match SimLayout::try_for_space(space) {
            Ok(l) => l,
            Err(e) => panic!("floor plan {} cannot be simulated: {e}", space.id),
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
            lane_labels: space.checkouts().into_iter().map(|c| c.label).collect(),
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
            passage_axis: 0,
            entrance_axis: 0,
            robust: false,
            passage: zone(ZoneKind::Passage),
            entry: zone(ZoneKind::Entry),
            queue_zone: zone(ZoneKind::Queue),
            store_zone: zone(ZoneKind::Open),
            queue_zone_id: "checkout_a".into(),
            passage_zone_id: "passage".into(),
            entry_zone_id: "entry".into(),
            queue_name: "Checkout A".into(),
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
                    name: "1 Observe flow: 6/min to checkout, one checkout",
                    checkout_per_min: 6.0,
                    passers_per_min: Some(18.0),
                    tills: 1,
                    reset_layout: true,
                },
                PresetSpec {
                    name: "2 Spot a queue: 12/min to checkout, one checkout serving 6/min",
                    checkout_per_min: 12.0,
                    passers_per_min: Some(18.0),
                    tills: 1,
                    reset_layout: true,
                },
                PresetSpec {
                    name: "3 Respond: checkout 2 opens; rush easing to 8/min",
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

    /// The layout for a site, or why this plan cannot be simulated. Plans that pass `check_space`
    /// always succeed; nothing here panics on editor input.
    pub fn try_for_space(space: &Space) -> Result<SimLayout, String> {
        if space.id == "demo-concourse" {
            Ok(SimLayout::concourse(space))
        } else {
            SimLayout::try_generated(space)
        }
    }

    /// Build a layout from the space: slot paths for N lines from each checkout's position toward
    /// the queue area, the overflow routes from the entrance and along the walkway. Lines run along
    /// one axis (perpendicular to the row of checkouts); a plan whose lines run left or right is
    /// built on the transposed plan and turned back, so there is one set of path rules.
    fn try_generated(space: &Space) -> Result<SimLayout, String> {
        let checkouts = space.checkouts();
        if !checkouts.iter().any(|c| c.kind == LaneKind::Staffed) {
            return Err("the plan needs at least one staffed checkout".into());
        }
        let passage = space
            .first_zone(ZoneKind::Passage)
            .filter(|z| z.poly.len() >= 3)
            .ok_or("the plan needs a walkway")?;
        let queue = space
            .first_zone(ZoneKind::Queue)
            .filter(|z| z.poly.len() >= 3)
            .ok_or("the plan needs a queue area")?;
        if !(space.width_m.is_finite() && space.depth_m.is_finite()) || space.width_m < 4.0 || space.depth_m < 4.0 {
            return Err("the plan is too small".into());
        }
        let _ = (passage, queue);
        let horizontal = line_dir(space)[0] != 0.0;
        let mut layout = if horizontal {
            let mut l = SimLayout::build(&transposed(space))?;
            l.transpose();
            l
        } else {
            SimLayout::build(space)?
        };
        layout.site_id = space.id.clone();
        Ok(layout)
    }

    /// The layout for a plan whose lines run along y (the checkouts form a row along x).
    fn build(space: &Space) -> Result<SimLayout, String> {
        let zone = |k: ZoneKind| space.first_zone(k).map(|z| z.poly.clone()).unwrap_or_default();
        let builtin = Space::is_builtin(&space.id);
        let order = space.checkouts();
        let n_staffed = order.iter().filter(|c| c.kind == LaneKind::Staffed).count();
        let lanes: Vec<Pt> = order.iter().map(|c| c.pos).collect();
        let kinds: Vec<LaneKind> = order.iter().map(|c| c.kind).collect();
        let lane_ids: Vec<String> = order.iter().map(|c| c.id.clone()).collect();
        let lane_labels: Vec<String> = order.iter().map(|c| c.label.clone()).collect();
        if n_staffed == 0 {
            return Err("the plan needs at least one staffed checkout".into());
        }
        let (w, d) = (space.width_m, space.depth_m);
        let in_plan = |p: Pt| [p[0].clamp(0.15, w - 0.15), p[1].clamp(0.15, d - 0.15)];
        let passage = zone(ZoneKind::Passage);
        let (px0, py0, px1, py1) = bbox(&passage);
        let passage_axis = usize::from(py1 - py0 > px1 - px0);
        let queue_zone = zone(ZoneKind::Queue);
        let (qx0, qy0, qx1, qy1) = bbox(&queue_zone);
        let q_c = [(qx0 + qx1) / 2.0, (qy0 + qy1) / 2.0];
        let dir: Pt = line_dir(space);
        if dir[0] != 0.0 {
            return Err("the lines must run along y here".into());
        }
        let staffed: Vec<Pt> = lanes[..n_staffed].to_vec();
        let selfs: Vec<Pt> = lanes[n_staffed..].to_vec();
        let back_y = if dir[1] < 0.0 { qy0 + 0.1 } else { qy1 - 0.1 };
        let lane_len = |p: Pt| ((back_y - p[1]).abs()).clamp(0.6, 40.0);
        // gates: where people come in and go out
        let entry_zone = zone(ZoneKind::Entry);
        let entry_c = if entry_zone.len() >= 3 {
            let (a, b, c, e) = bbox(&entry_zone);
            Some([(a + c) / 2.0, (b + e) / 2.0])
        } else {
            None
        };
        let door_gate = |o: &space::Opening| {
            let c = [(o.a[0] + o.b[0]) / 2.0, (o.a[1] + o.b[1]) / 2.0];
            // the wall runs along x → people cross along y; "out" is away from the queue area
            let n = if (o.a[1] - o.b[1]).abs() <= (o.a[0] - o.b[0]).abs() {
                [0.0, if c[1] >= q_c[1] { 1.0 } else { -1.0 }]
            } else {
                [if c[0] >= q_c[0] { 1.0 } else { -1.0 }, 0.0]
            };
            Gate { c, n }
        };
        let doors: Vec<&space::Opening> = space.openings.iter().filter(|o| o.kind == OpeningKind::Door).collect();
        let labelled = |pred: fn(&str) -> bool| {
            doors
                .iter()
                .find(|o| o.label.as_deref().is_some_and(pred))
                .map(|o| door_gate(o))
        };
        let near = |p: Pt| {
            doors
                .iter()
                .min_by(|a, b| {
                    let dist =
                        |o: &&&space::Opening| ((o.a[0] + o.b[0]) / 2.0 - p[0]).hypot((o.a[1] + o.b[1]) / 2.0 - p[1]);
                    dist(a).total_cmp(&dist(b))
                })
                .map(|o| door_gate(o))
        };
        let pass_c = [(px0 + px1) / 2.0, (py0 + py1) / 2.0];
        let entrance_gate = labelled(space::is_entry_label)
            .or_else(|| near(entry_c.unwrap_or(pass_c)))
            .or_else(|| {
                // no door at all: the entrance area itself, "out" is away from the queue area
                entry_c.map(|c| {
                    let (dx, dy) = (c[0] - q_c[0], c[1] - q_c[1]);
                    let n = if dx.abs() > dy.abs() {
                        [dx.signum(), 0.0]
                    } else {
                        [0.0, if dy >= 0.0 { 1.0 } else { -1.0 }]
                    };
                    Gate { c, n }
                })
            })
            .ok_or("the plan needs an entrance")?;
        let exit_gate = labelled(space::is_exit_label).unwrap_or(entrance_gate);
        let entry_c = entrance_gate.c;
        let mid_in = |g: Gate, back: f64| [g.c[0] - g.n[0] * back, g.c[1] - g.n[1] * back];
        let out_of = |g: Gate, ahead: f64| in_plan([g.c[0] + g.n[0] * ahead, g.c[1] + g.n[1] * ahead]);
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
        // overflow, first toward the entrance and out into the walkway
        let first_x = staffed.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        let start = [first_x - 1.9, back_y + dir[1] * 0.7];
        let to_walkway = {
            // the walkway's rows run along its long axis; start on the side the door is on
            let (a0, a1, c0, c1) = if passage_axis == 0 {
                (px0, px1, py0, py1)
            } else {
                (py0, py1, px0, px1)
            };
            let door_a = if passage_axis == 0 { entry_c[0] } else { entry_c[1] };
            let door_c = if passage_axis == 0 { entry_c[1] } else { entry_c[0] };
            let from_low = (door_c - c0).abs() <= (door_c - c1).abs();
            let row = |k: f64| {
                let v = if from_low { c0 + k } else { c1 - k };
                v.clamp(c0 + 0.3_f64.min((c1 - c0) / 2.0), c1 - 0.3_f64.min((c1 - c0) / 2.0))
            };
            let rows = [row(0.9), row(1.7), row(2.5)];
            let (r0, r1) = (
                (door_a - 3.0).clamp(a0 + 0.3, (a1 - 0.3).max(a0 + 0.3)),
                (door_a + 10.5).clamp(a0 + 0.3, (a1 - 0.3).max(a0 + 0.3)),
            );
            let at = |a: f64, c: f64| if passage_axis == 0 { [a, c] } else { [c, a] };
            let mut pts = vec![start];
            if entrance_gate.n[0] == 0.0 {
                // classic: the door is in a wall along x; go across to it and out
                let inner = [entry_c[0], mid_in(entrance_gate, 0.2)[1]];
                pts.extend([[entry_c[0], start[1]], inner]);
            } else {
                let inner = [mid_in(entrance_gate, 0.2)[0], entry_c[1]];
                pts.extend([[start[0], entry_c[1]], inner]);
            }
            pts.extend([
                at(door_a, rows[0]),
                at(r1, rows[0]),
                at(r1, rows[1]),
                at(r0, rows[1]),
                at(r0, rows[2]),
                at(r1, rows[2]),
            ]);
            polyline(&pts, 0.6)
        };
        // ... or into a store aisle: find the free corridor nearest the entrance, then the back aisle
        let cross_y = back_y + dir[1] * 3.6;
        let in_range = |y: f64| y > 1.0 && y < d - 1.0;
        let mut cx = start[0];
        // an aisle: a straight run of at least 8 m of clear floor beyond the cross aisle
        while cx > 1.0 && !(0..32).all(|k| clear(space, [cx, cross_y + dir[1] * k as f64 * 0.25], 0.7)) {
            cx -= 0.25;
        }
        let mut ty = cross_y;
        while in_range(ty) && clear(space, [cx, ty + dir[1] * 0.25], 0.7) {
            ty += dir[1] * 0.25;
        }
        let aisle = polyline(
            &[
                start,
                [start[0], cross_y],
                [cx, cross_y],
                [cx, ty],
                [(px1 * 0.7).min(w - 1.0), ty],
            ],
            0.6,
        );
        // one shared snake line across the cross aisle feeding every staffed checkout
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
        // browse spots: a 2 m grid of clear floor in the open zone (or the whole plan when none is
        // marked), plus a spot beside each display
        let marked = zone(ZoneKind::Open);
        let store_zone = if marked.len() >= 3 {
            marked
        } else {
            space::rect(0.0, 0.0, w, d)
        };
        let (ox0, oy0, ox1, oy1) = bbox(&store_zone);
        let mut browse: Vec<Pt> = vec![];
        let mut y = oy0 + 1.0;
        while y < oy1 {
            let mut x = ox0 + 1.0;
            while x < ox1 {
                if contains(&store_zone, [x, y])
                    && clear(space, [x, y], 0.55)
                    && (builtin || !contains(&passage, [x, y]))
                {
                    browse.push([x, y]);
                }
                x += 2.0;
            }
            y += 2.0;
        }
        for f in &space.fixtures {
            let shop = matches!(f.kind, FixtureKind::Table | FixtureKind::Counter)
                && !f.label.starts_with("Checkout")
                && !f.label.starts_with("Self")
                && f.poly.len() >= 3;
            if shop {
                let (a, b, c, e) = bbox(&f.poly);
                for p in [
                    [(a + c) / 2.0, e + 0.9],
                    [c + 0.9, (b + e) / 2.0],
                    [a - 0.9, (b + e) / 2.0],
                ] {
                    if clear(space, p, 0.45) {
                        browse.push(p);
                    }
                }
            }
        }
        if browse.is_empty() {
            // a cramped plan: any clear floor on a finer grid, then the middle of the queue area
            let mut y = 0.5;
            while y < d {
                let mut x = 0.5;
                while x < w {
                    if clear(space, [x, y], 0.4) {
                        browse.push([x, y]);
                    }
                    x += 1.0;
                }
                y += 1.0;
            }
            if browse.is_empty() {
                browse.push(in_plan(q_c));
            }
        }
        let staff_x = staffed.iter().map(|p| p[0]).sum::<f64>() / staffed.len().max(1) as f64;
        // cashier posts and the staff room must be standable places (a post inside a fixture would
        // never let its checkout open)
        let standable = |p: Pt| {
            let p = in_plan(p);
            if !space.solid_at(p) {
                return p;
            }
            let mut best = p;
            'search: for k in 1..=40 {
                let r = 0.25 * k as f64;
                for step in 0..16 {
                    let ang = step as f64 * std::f64::consts::TAU / 16.0;
                    let cand = in_plan([p[0] + r * ang.cos(), p[1] + r * ang.sin()]);
                    if !space.solid_at(cand) {
                        best = cand;
                        break 'search;
                    }
                }
            }
            best
        };
        let own_defaults = if builtin {
            SiteDefaults {
                checkout_per_min: 4.0,
                passers_per_min: 30.0,
                service_s: 45.0,
                tills: 3,
            }
        } else {
            custom_defaults(n_staffed, (px1 - px0).max(py1 - py0))
        };
        let shop_area = area(&store_zone);
        let crowd = if builtin {
            (55, 5.0)
        } else {
            // a small shop holds fewer browsers
            let k = (shop_area / 660.0).min(1.0);
            (
                ((shop_area / 12.0).round() as usize).clamp(2, 55),
                (5.0_f64 * k).max(1.0),
            )
        };
        let tills = own_defaults.tills;
        let presets = if builtin {
            builtin_presets()
        } else {
            custom_presets(&own_defaults, n_staffed)
        };
        let ids = |k: ZoneKind, fallback: &str| {
            space
                .first_zone(k)
                .map(|z| z.id.clone())
                .unwrap_or_else(|| fallback.to_string())
        };
        let single_line = n_staffed >= 2 && kinds.len() >= 3;
        let (wa, wb) = {
            let inset = |ext: f64| 0.5_f64.min(ext * 0.25);
            if passage_axis == 0 {
                let i = inset(py1 - py0);
                (
                    ([px0 + 0.15, py0 + i], [px0 + 0.15, py1 - i]),
                    ([px1 - 0.15, py0 + i], [px1 - 0.15, py1 - i]),
                )
            } else {
                let i = inset(px1 - px0);
                (
                    ([px0 + i, py0 + 0.15], [px1 - i, py0 + 0.15]),
                    ([px0 + i, py1 - 0.15], [px1 - i, py1 - 0.15]),
                )
            }
        };
        let (pa0, pa1, pc0, pc1) = if passage_axis == 0 {
            (px0, px1, py0, py1)
        } else {
            (py0, py1, px0, px1)
        };
        let group_at = |a: f64, c: f64| if passage_axis == 0 { [a, c] } else { [c, a] };
        // route points inside fixtures or outside the plan are dropped (built-in sites are untouched)
        let keep = |v: Vec<Pt>| -> Vec<Pt> {
            if builtin {
                v
            } else {
                v.into_iter().filter(|p| !space.solid_at(*p)).collect()
            }
        };
        let mut generated = Generated {
            lane: lane.into_iter().map(|[a, b]| [keep(a), keep(b)]).collect(),
            snake: keep(snake),
            spill: [keep(to_walkway), keep(aisle)],
        };
        // a line that lost every point still has its head: the checkout's own spot
        for (i, l) in generated.lane.iter_mut().enumerate() {
            let own = lanes.get(i.min(n_staffed)).copied();
            for v in l.iter_mut() {
                if v.is_empty() {
                    v.extend(own);
                }
            }
        }
        if generated.snake.is_empty() {
            generated.snake.push(staffed[0]);
        }
        Ok(SimLayout {
            site_id: space.id.clone(),
            n_staffed,
            staff_posts: staffed.iter().map(|p| standable(staff_post(space, *p, dir))).collect(),
            staff_home: standable([staff_x, lanes[0][1] - dir[1] * 3.5]),
            entrance: in_plan(mid_in(entrance_gate, 0.9)),
            entrance_out: out_of(entrance_gate, 0.7),
            exit_out: out_of(exit_gate, 0.7),
            exit_p_main: 0.9,
            exit_p_west: 0.05,
            browse_exit: out_of(entrance_gate, 0.7),
            west: wa,
            east: wb,
            browse,
            group_spot: group_at(pa0 + (pa1 - pa0) * 0.55, pc0 + 2.4_f64.min((pc1 - pc0 - 0.5).max(0.5))),
            gate_x: (pa0 + pa1) / 2.0,
            passage_axis,
            entrance_axis: usize::from(entrance_gate.n[0] != 0.0),
            robust: !builtin,
            passage,
            entry: zone(ZoneKind::Entry),
            queue_zone,
            store_zone,
            queue_zone_id: ids(ZoneKind::Queue, "checkout_a"),
            passage_zone_id: ids(ZoneKind::Passage, "passage"),
            entry_zone_id: ids(ZoneKind::Entry, "entry"),
            queue_name: "Checkout".into(),
            buyers_in_store: true,
            buyer_dwell_s: (1.0, 4.0),
            browse_dwell_s: (25.0, 70.0),
            browse_per_min: crowd.1,
            browse_ref_demand: 4.0,
            browse_hop_p: 0.93,
            initial_browsers: crowd.0,
            self_share: 0.25,
            self_factor: 2.0,
            abandon_fixed: None,
            defaults: SiteDefaults { tills, ..own_defaults },
            presets,
            demand_scale: 1.0,
            single_line,
            lanes,
            kinds,
            lane_ids,
            lane_labels,
            generated: Some(generated),
        })
    }

    /// Turn a layout built on the transposed plan back into the real plan's coordinates.
    fn transpose(&mut self) {
        let sw = |p: &mut Pt| p.swap(0, 1);
        let sw_all = |v: &mut Vec<Pt>| v.iter_mut().for_each(|p| p.swap(0, 1));
        sw_all(&mut self.lanes);
        sw_all(&mut self.staff_posts);
        for p in [
            &mut self.staff_home,
            &mut self.entrance,
            &mut self.entrance_out,
            &mut self.exit_out,
            &mut self.browse_exit,
            &mut self.group_spot,
        ] {
            sw(p);
        }
        for seg in [&mut self.west, &mut self.east] {
            sw(&mut seg.0);
            sw(&mut seg.1);
        }
        for v in [
            &mut self.browse,
            &mut self.passage,
            &mut self.entry,
            &mut self.queue_zone,
            &mut self.store_zone,
        ] {
            sw_all(v);
        }
        if let Some(g) = self.generated.as_mut() {
            for l in &mut g.lane {
                for v in l.iter_mut() {
                    sw_all(v);
                }
            }
            sw_all(&mut g.snake);
            for v in g.spill.iter_mut() {
                sw_all(v);
            }
        }
        self.passage_axis = 1 - self.passage_axis;
        self.entrance_axis = 1 - self.entrance_axis;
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
