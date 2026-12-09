//! Generic floor layout in metres. Origin = inside back-left corner, x → right, y → front.
//! Serialises to the `Space` shape in `web/src/api/types.ts`.

mod check;
mod kiosk_field;
mod lane;
mod network;
mod registry;
mod supermarket;
mod templates;

pub use lane::{Checkout, Hours, Lane, LaneKind, LaneOpts, owner_word, parse_clock};
pub use network::{DeviceKind, LinkKind, NetDevice, Network, Uplink};

pub use check::{SpaceCheck, check, is_entry_label, is_exit_label};
pub use registry::{custom_ids, custom_space, delete_custom, load_custom, save_custom};

use proto::Pt;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Wall {
    pub a: Pt,
    pub b: Pt,
    pub thickness_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Door,
    Window,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opening {
    pub kind: OpeningKind,
    pub a: Pt,
    pub b: Pt,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureKind {
    Shelf,
    Table,
    Counter,
    Store,
    Barrier,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fixture {
    pub id: String,
    pub kind: FixtureKind,
    pub label: String,
    pub poly: Vec<Pt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneKind {
    Entry,
    Queue,
    Passage,
    Service,
    Open,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Zone {
    pub id: String,
    pub kind: ZoneKind,
    pub label: String,
    pub poly: Vec<Pt>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServicePoint {
    pub id: String,
    pub label: String,
    pub lanes: Vec<Lane>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Camera {
    pub id: String,
    pub pos: Pt,
    pub dir_deg: f64,
    pub fov_deg: f64,
    pub range_m: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub width_m: f64,
    pub depth_m: f64,
    pub assumed_dimensions: bool,
    pub walls: Vec<Wall>,
    pub openings: Vec<Opening>,
    pub fixtures: Vec<Fixture>,
    pub zones: Vec<Zone>,
    pub service_points: Vec<ServicePoint>,
    pub cameras: Vec<Camera>,
    /// Opening hours (optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<Hours>,
    /// How the space is connected: sensors, edge box and uplink (optional; old plans have none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<Network>,
}

pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Pt> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// Even-odd point-in-polygon test.
pub fn contains(poly: &[Pt], p: Pt) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (xi, yi) = (poly[i][0], poly[i][1]);
        let (xj, yj) = (poly[j][0], poly[j][1]);
        if (yi > p[1]) != (yj > p[1]) && p[0] < (xj - xi) * (p[1] - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Is `p` within `r` metres of the wall's centre line (end-capped)?
pub fn near_wall(w: &Wall, p: Pt, r: f64) -> bool {
    let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
    let l2 = (dx * dx + dy * dy).max(1e-12);
    let t = (((p[0] - w.a[0]) * dx + (p[1] - w.a[1]) * dy) / l2).clamp(0.0, 1.0);
    let (cx, cy) = (w.a[0] + t * dx, w.a[1] + t * dy);
    (p[0] - cx).hypot(p[1] - cy) <= r
}

/// Shoelace area in m².
pub fn area(poly: &[Pt]) -> f64 {
    let n = poly.len();
    let mut s = 0.0;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        s += a[0] * b[1] - b[0] * a[1];
    }
    (s / 2.0).abs()
}

pub fn bbox(poly: &[Pt]) -> (f64, f64, f64, f64) {
    let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in poly {
        b.0 = b.0.min(p[0]);
        b.1 = b.1.min(p[1]);
        b.2 = b.2.max(p[0]);
        b.3 = b.3.max(p[1]);
    }
    b
}

impl Space {
    pub fn zone(&self, id: &str) -> Option<&Zone> {
        self.zones.iter().find(|z| z.id == id)
    }

    pub fn first_zone(&self, kind: ZoneKind) -> Option<&Zone> {
        self.zones.iter().find(|z| z.kind == kind)
    }

    /// Is the point blocked by a solid fixture (shelf, table, counter, store) or an interior wall?
    /// Barriers are not solid.
    pub fn solid_at(&self, p: Pt) -> bool {
        if p[0] < 0.0 || p[1] < 0.0 || p[0] > self.width_m || p[1] > self.depth_m {
            return true;
        }
        self.fixtures
            .iter()
            .any(|f| f.kind != FixtureKind::Barrier && contains(&f.poly, p))
            || self.interior_walls().any(|w| near_wall(w, p, w.thickness_m / 2.0))
    }

    /// Walls that are not on the outer boundary of the plan (a storefront between shop and
    /// walkway). Boundary walls only mark the edge of the plan, which the grid already closes.
    pub fn interior_walls(&self) -> impl Iterator<Item = &Wall> {
        let (w, d) = (self.width_m, self.depth_m);
        let on = |a: f64, b: f64, v: f64| (a - v).abs() < 1e-9 && (b - v).abs() < 1e-9;
        self.walls.iter().filter(move |wl| {
            let (a, b) = (wl.a, wl.b);
            !(on(a[0], b[0], 0.0) || on(a[0], b[0], w) || on(a[1], b[1], 0.0) || on(a[1], b[1], d))
        })
    }

    /// Every checkout in display order: the ones staff open first (checkouts, desks, stalls), then the
    /// self-service ones (self-checkouts, kiosks), each group in plan order. Unlabelled lanes are
    /// numbered by kind in the owner's word: "Checkout 1", "Self-checkout 1", "Kiosk 2".
    pub fn checkouts(&self) -> Vec<Checkout> {
        let all: Vec<&Lane> = self.service_points.iter().flat_map(|s| s.lanes.iter()).collect();
        let mut out = vec![];
        for self_service in [false, true] {
            let group: Vec<&&Lane> = all
                .iter()
                .filter(|l| l.kind.is_self_service() == self_service)
                .collect();
            for (i, l) in group.iter().enumerate() {
                let k = group[..i].iter().filter(|o| o.kind == l.kind).count();
                out.push(Checkout {
                    id: l.id.clone(),
                    label: l
                        .label
                        .clone()
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| format!("{} {}", owner_word(l.kind), k + 1)),
                    kind: l.kind,
                    pos: l.pos,
                    opts: l.opts.clone(),
                });
            }
        }
        out
    }

    /// Lanes staff open (checkouts, desks, stalls) and self-service ones (self-checkouts, kiosks)
    /// across all service points.
    pub fn till_counts(&self) -> (usize, usize) {
        let all = self.service_points.iter().flat_map(|s| s.lanes.iter());
        let (mut staffed, mut selfs) = (0, 0);
        for l in all {
            if l.kind.is_self_service() {
                selfs += 1;
            } else {
                staffed += 1;
            }
        }
        (staffed, selfs)
    }

    /// Does the plan have queue barriers (posts and tape)? Without them "fold the line" means staff
    /// guide the line, and a shared snake line is not offered.
    pub fn has_barriers(&self) -> bool {
        self.fixtures.iter().any(|f| f.kind == FixtureKind::Barrier)
    }

    /// An open-air space: no walls (the plan rectangle is the boundary).
    pub fn is_open_air(&self) -> bool {
        self.walls.is_empty()
    }

    /// Ids of the built-in sites; the first is the default.
    pub const SITE_IDS: [&'static str; 6] = [
        "demo-concourse",
        "mall-supermarket",
        "restaurant-qsr",
        "clinic-outpatient",
        "kiosk-hall",
        "event-entry",
    ];

    /// A site by id: a built-in one, or a custom floor plan from the registry.
    pub fn by_id(id: &str) -> Option<Space> {
        match id {
            "demo-concourse" => Some(Space::demo_concourse()),
            "mall-supermarket" => Some(Space::demo_supermarket()),
            "restaurant-qsr" => Some(Space::restaurant_qsr()),
            "clinic-outpatient" => Some(Space::clinic_outpatient()),
            "kiosk-hall" => Some(Space::kiosk_hall()),
            "event-entry" => Some(Space::event_entry()),
            "kiosk-field" => Some(Space::kiosk_field()),
            _ => custom_space(id),
        }
    }

    /// Is this one of the built-in templates (not a custom floor plan)?
    pub fn is_builtin(id: &str) -> bool {
        Space::SITE_IDS.contains(&id)
    }

    /// The organisers' scene: a shop unit on a mall concourse with a checkout near the entrance.
    /// The through-passage runs across the front of the unit, open at both ends; the mall
    /// entrance is in the front wall. Dimensions are ASSUMED (the brief gives a layout, not sizes).
    pub fn demo_concourse() -> Space {
        let (w, d, t) = (20.0, 14.0, 0.25);
        let s = |v: &str| v.to_string();
        Space {
            id: s("demo-concourse"),
            name: s("Concourse pop-up · Checkout A"),
            width_m: w,
            depth_m: d,
            assumed_dimensions: true,
            walls: vec![
                Wall {
                    a: [0.0, 0.0],
                    b: [w, 0.0],
                    thickness_m: t,
                },
                Wall {
                    a: [0.0, 0.0],
                    b: [0.0, 10.5],
                    thickness_m: t,
                },
                Wall {
                    a: [0.0, 12.5],
                    b: [0.0, d],
                    thickness_m: t,
                },
                Wall {
                    a: [w, 0.0],
                    b: [w, 10.5],
                    thickness_m: t,
                },
                Wall {
                    a: [w, 12.5],
                    b: [w, d],
                    thickness_m: t,
                },
                Wall {
                    a: [0.0, d],
                    b: [2.0, d],
                    thickness_m: t,
                },
                Wall {
                    a: [5.0, d],
                    b: [w, d],
                    thickness_m: t,
                },
            ],
            openings: vec![
                Opening {
                    kind: OpeningKind::Door,
                    a: [2.0, d],
                    b: [5.0, d],
                    label: Some(s("Main entrance")),
                },
                Opening {
                    kind: OpeningKind::Door,
                    a: [0.0, 10.5],
                    b: [0.0, 12.5],
                    label: Some(s("Concourse west")),
                },
                Opening {
                    kind: OpeningKind::Door,
                    a: [w, 10.5],
                    b: [w, 12.5],
                    label: Some(s("Concourse east")),
                },
                Opening {
                    kind: OpeningKind::Window,
                    a: [3.0, 0.0],
                    b: [6.0, 0.0],
                    label: None,
                },
                Opening {
                    kind: OpeningKind::Window,
                    a: [7.5, 0.0],
                    b: [10.5, 0.0],
                    label: None,
                },
            ],
            fixtures: vec![
                Fixture {
                    id: s("s1"),
                    kind: FixtureKind::Shelf,
                    label: s("Shelf S1"),
                    poly: rect(2.5, 2.0, 6.1, 3.0),
                },
                Fixture {
                    id: s("s2"),
                    kind: FixtureKind::Shelf,
                    label: s("Shelf S2"),
                    poly: rect(7.2, 2.0, 10.8, 3.0),
                },
                Fixture {
                    id: s("s3"),
                    kind: FixtureKind::Shelf,
                    label: s("Shelf S3"),
                    poly: rect(2.5, 5.0, 6.1, 6.0),
                },
                Fixture {
                    id: s("s4"),
                    kind: FixtureKind::Shelf,
                    label: s("Shelf S4"),
                    poly: rect(7.2, 5.0, 10.8, 6.0),
                },
                Fixture {
                    id: s("t1"),
                    kind: FixtureKind::Table,
                    label: s("Display table"),
                    poly: rect(3.0, 7.8, 6.0, 9.0),
                },
                Fixture {
                    id: s("ca"),
                    kind: FixtureKind::Counter,
                    label: s("Checkout A"),
                    poly: rect(14.6, 5.6, 18.6, 6.4),
                },
                Fixture {
                    id: s("ca2"),
                    kind: FixtureKind::Counter,
                    label: s("Checkout 2"),
                    poly: rect(7.6, 7.6, 9.4, 8.4),
                },
                Fixture {
                    id: s("st"),
                    kind: FixtureKind::Store,
                    label: s("Store room"),
                    poly: rect(18.9, 0.3, 19.8, 4.5),
                },
                Fixture {
                    id: s("b1"),
                    kind: FixtureKind::Barrier,
                    label: s("Stanchions"),
                    poly: vec![[13.0, 7.9], [18.4, 7.9], [18.4, 10.0], [13.0, 10.0]],
                },
                Fixture {
                    id: s("b2"),
                    kind: FixtureKind::Barrier,
                    label: s("Stanchions checkout 2"),
                    poly: rect(8.0, 9.05, 9.0, 9.9),
                },
            ],
            zones: vec![
                Zone {
                    id: s("entry"),
                    kind: ZoneKind::Entry,
                    label: s("Entry"),
                    poly: rect(1.5, 12.5, 5.5, 14.0),
                },
                Zone {
                    id: s("checkout_a"),
                    kind: ZoneKind::Queue,
                    label: s("Queue · Checkout A"),
                    poly: rect(12.6, 7.4, 18.6, 10.5),
                },
                Zone {
                    id: s("checkout_a2"),
                    kind: ZoneKind::Queue,
                    label: s("Queue · Checkout 2"),
                    poly: rect(6.4, 8.9, 9.8, 10.45),
                },
                Zone {
                    id: s("passage"),
                    kind: ZoneKind::Passage,
                    label: s("Passage"),
                    poly: rect(0.0, 10.5, w, 12.5),
                },
                Zone {
                    id: s("store"),
                    kind: ZoneKind::Open,
                    label: s("Shop floor"),
                    poly: rect(0.0, 0.0, 12.4, 10.4),
                },
            ],
            service_points: vec![ServicePoint {
                id: s("checkout_a"),
                label: s("Checkout A"),
                lanes: vec![
                    Lane::new("A1", [17.4, 6.9], LaneKind::Staffed, Some("Checkout 1")),
                    Lane::new("A2", [8.5, 8.8], LaneKind::Staffed, Some("Checkout 2")),
                ],
            }],
            cameras: vec![
                Camera {
                    id: s("cam1"),
                    pos: [0.4, 0.4],
                    dir_deg: 40.0,
                    fov_deg: 80.0,
                    range_m: 16.0,
                },
                Camera {
                    id: s("cam2"),
                    pos: [19.6, 13.6],
                    dir_deg: 215.0,
                    fov_deg: 80.0,
                    range_m: 14.0,
                },
            ],
            hours: None,
            network: Some(templates::concourse_network()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_helpers() {
        let r = rect(0.0, 0.0, 2.0, 3.0);
        assert!((area(&r) - 6.0).abs() < 1e-9);
        assert!(contains(&r, [1.0, 1.0]));
        assert!(!contains(&r, [2.5, 1.0]));
    }

    #[test]
    fn demo_has_brief_zones() {
        let s = Space::demo_concourse();
        assert!(s.first_zone(ZoneKind::Entry).is_some());
        assert!(s.first_zone(ZoneKind::Queue).is_some());
        let p = s.first_zone(ZoneKind::Passage).unwrap();
        let (_, y0, _, y1) = bbox(&p.poly);
        assert!((y1 - y0 - 2.0).abs() < 1e-9, "passage is 2.00 m wide");
        assert!(s.solid_at([3.0, 2.5]));
        assert!(!s.solid_at([10.0, 11.5]));
    }

    #[test]
    fn round_trips_json() {
        let s = Space::demo_concourse();
        let text = serde_json::to_string(&s).unwrap();
        assert!(
            text.contains("\"kind\":\"passage\""),
            "snake_case kinds for the web contract"
        );
        let back: Space = serde_json::from_str(&text).unwrap();
        assert_eq!(back.zones.len(), s.zones.len());
        assert_eq!(back.service_points[0].lanes.len(), 2);
    }

    #[test]
    fn sites_are_registered_and_counted() {
        for id in Space::SITE_IDS {
            assert_eq!(Space::by_id(id).unwrap().id, id);
        }
        assert!(Space::by_id("nope").is_none());
        assert_eq!(Space::demo_concourse().till_counts(), (2, 0));
        assert_eq!(Space::demo_supermarket().till_counts(), (6, 4));
        assert_eq!(Space::SITE_IDS[0], "demo-concourse");
    }

    #[test]
    fn concourse_boundary_walls_are_not_solid_but_a_storefront_is() {
        let c = Space::demo_concourse();
        assert_eq!(c.interior_walls().count(), 0);
        let m = Space::demo_supermarket();
        assert!(m.solid_at([20.0, 30.0]), "storefront wall");
        assert!(!m.solid_at([5.5, 30.0]), "entry gate is open");
        assert!(!m.solid_at([34.5, 30.0]), "exit gate is open");
    }
}
