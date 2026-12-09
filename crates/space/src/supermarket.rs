//! The mall supermarket site: a grocer on level 1 whose front opens onto the mall walkway.
//!
//! ALL DIMENSIONS AND DEFAULTS ARE ASSUMED (typical Malaysian mall grocer; the brief gives no sizes):
//! store 40 x 30 m, mall walkway 4.4 m wide along the front (open at both ends), an entry gate on
//! the left and a separate exit gate on the right of the storefront. Produce sits by the entry,
//! 8 gondola aisles (1.3 m shelves, 2.2 m aisles) fill the middle, chillers/freezers run along the
//! back wall with a deli & bakery counter in the back corner. The checkout bank is near the front
//! (each customer walks through a lane beside the checkout counter, then along the exit path to the exit gate):
//! 6 staffed checkouts and 4 self-checkouts, customers queue "back" (north) toward a cross aisle, and a
//! long line spills sideways into the entry vestibule and out of the gate into the walkway.
//! Staffed checkout ~45 s per customer (gamma, CV 0.5), self-checkout ~90 s; normally 3 checkouts open.

use crate::{
    Camera, Fixture, FixtureKind, Lane, LaneKind, Opening, OpeningKind, ServicePoint, Space, Wall, Zone, ZoneKind,
    rect, templates,
};

/// Customer stand-point row (y) at the checkouts; the line extends from here toward smaller y.
const TILL_Y: f64 = 25.5;
/// Storefront wall (between the shop and the mall walkway).
const FRONT_Y: f64 = 30.0;

impl Space {
    pub fn demo_supermarket() -> Space {
        let (w, d, t) = (40.0, 34.5, 0.2);
        let s = |v: &str| v.to_string();
        let wall = |a: [f64; 2], b: [f64; 2]| Wall { a, b, thickness_m: t };
        let fixture = |id: &str, kind, label: &str, poly: Vec<[f64; 2]>| Fixture {
            id: s(id),
            kind,
            label: s(label),
            poly,
        };
        let mut fixtures = vec![];
        // gondola aisles: 8 shelves 1.3 m deep, 2.2 m aisles between them
        for k in 0..8 {
            let x = 4.0 + 3.5 * k as f64;
            fixtures.push(fixture(
                &format!("g{}", k + 1),
                FixtureKind::Shelf,
                &format!("Gondola {}", k + 1),
                rect(x - 0.65, 4.2, x + 0.65, 15.2),
            ));
        }
        fixtures.push(fixture(
            "chill",
            FixtureKind::Shelf,
            "Chillers",
            rect(1.0, 0.3, 22.0, 1.5),
        ));
        fixtures.push(fixture(
            "frz",
            FixtureKind::Shelf,
            "Freezers",
            rect(23.0, 0.3, 30.0, 1.5),
        ));
        fixtures.push(fixture(
            "deli",
            FixtureKind::Counter,
            "Deli & bakery counter",
            rect(32.0, 0.6, 39.0, 2.2),
        ));
        fixtures.push(fixture(
            "isl",
            FixtureKind::Shelf,
            "Freezer island",
            rect(33.0, 6.0, 35.0, 14.0),
        ));
        fixtures.push(fixture(
            "promo",
            FixtureKind::Table,
            "Promo display",
            rect(36.5, 7.0, 38.5, 12.0),
        ));
        fixtures.push(fixture(
            "pr1",
            FixtureKind::Table,
            "Produce 1",
            rect(0.8, 17.0, 2.8, 19.8),
        ));
        fixtures.push(fixture(
            "pr2",
            FixtureKind::Table,
            "Produce 2",
            rect(0.8, 21.2, 2.8, 24.0),
        ));
        fixtures.push(fixture(
            "pr3",
            FixtureKind::Table,
            "Produce 3",
            rect(0.8, 25.0, 2.8, 27.8),
        ));
        // checkout bank: customers stand at TILL_Y on the store side, cashiers behind the counter
        let staffed_x: Vec<f64> = (0..6).map(|k| 9.5 + 3.0 * k as f64).collect();
        let self_x: Vec<f64> = (0..4).map(|k| 31.0 + 2.0 * k as f64).collect();
        let mut lanes = vec![];
        for (k, &x) in staffed_x.iter().enumerate() {
            fixtures.push(fixture(
                &format!("t{}", k + 1),
                FixtureKind::Counter,
                &format!("Checkout {}", k + 1),
                rect(x + 0.4, 26.0, x + 1.4, 26.8),
            ));
            fixtures.push(fixture(
                &format!("bt{}", k + 1),
                FixtureKind::Barrier,
                &format!("Queue barrier {}", k + 1),
                rect(x - 0.8, 23.5, x + 0.8, 25.95),
            ));
            lanes.push(Lane::new(
                &format!("T{}", k + 1),
                [x, TILL_Y],
                LaneKind::Staffed,
                Some(&format!("Checkout {}", k + 1)),
            ));
        }
        for (k, &x) in self_x.iter().enumerate() {
            fixtures.push(fixture(
                &format!("sc{}", k + 1),
                FixtureKind::Counter,
                &format!("Self-checkout {}", k + 1),
                rect(x + 0.45, 26.0, x + 1.35, 26.8),
            ));
            lanes.push(Lane::new(
                &format!("S{}", k + 1),
                [x, TILL_Y],
                LaneKind::SelfCheckout,
                Some(&format!("Self-checkout {}", k + 1)),
            ));
        }
        Space {
            id: s("mall-supermarket"),
            name: s("Mall supermarket · Level 1"),
            width_m: w,
            depth_m: d,
            assumed_dimensions: true,
            walls: vec![
                wall([0.0, 0.0], [w, 0.0]),
                wall([0.0, 0.0], [0.0, FRONT_Y]),
                wall([w, 0.0], [w, FRONT_Y]),
                // storefront with two gaps: entry gate x 3.5-7.5, exit gate x 32-37
                wall([0.0, FRONT_Y], [3.5, FRONT_Y]),
                wall([7.5, FRONT_Y], [32.0, FRONT_Y]),
                wall([37.0, FRONT_Y], [w, FRONT_Y]),
                // other shops' frontage on the far side of the walkway
                wall([0.0, d], [w, d]),
            ],
            openings: vec![
                Opening {
                    kind: OpeningKind::Door,
                    a: [3.5, FRONT_Y],
                    b: [7.5, FRONT_Y],
                    label: Some(s("Entry gate")),
                },
                Opening {
                    kind: OpeningKind::Door,
                    a: [32.0, FRONT_Y],
                    b: [37.0, FRONT_Y],
                    label: Some(s("Exit gate")),
                },
                Opening {
                    kind: OpeningKind::Door,
                    a: [0.0, FRONT_Y + 0.1],
                    b: [0.0, d],
                    label: Some(s("Mall walkway west")),
                },
                Opening {
                    kind: OpeningKind::Door,
                    a: [w, FRONT_Y + 0.1],
                    b: [w, d],
                    label: Some(s("Mall walkway east")),
                },
            ],
            fixtures,
            zones: vec![
                Zone {
                    id: s("entry"),
                    kind: ZoneKind::Entry,
                    label: s("Entry"),
                    poly: rect(3.5, 26.8, 7.5, FRONT_Y),
                },
                Zone {
                    id: s("checkout_a"),
                    kind: ZoneKind::Queue,
                    label: s("Queue · Checkout bank"),
                    poly: rect(8.0, 23.3, 26.0, 26.0),
                },
                Zone {
                    id: s("checkout_self"),
                    kind: ZoneKind::Queue,
                    label: s("Queue · Self-checkout"),
                    poly: rect(30.0, 23.3, 38.0, 26.0),
                },
                Zone {
                    id: s("tills"),
                    kind: ZoneKind::Service,
                    label: s("Checkouts"),
                    poly: rect(8.0, 26.0, 38.0, 28.2),
                },
                Zone {
                    id: s("passage"),
                    kind: ZoneKind::Passage,
                    label: s("Mall walkway"),
                    poly: rect(0.0, FRONT_Y + 0.1, w, d),
                },
                Zone {
                    id: s("store"),
                    kind: ZoneKind::Open,
                    label: s("Shop floor"),
                    poly: rect(0.0, 0.0, w, 21.5),
                },
            ],
            service_points: vec![ServicePoint {
                id: s("checkout_a"),
                label: s("Checkout bank"),
                lanes,
            }],
            cameras: vec![
                Camera {
                    id: s("cam1"),
                    pos: [0.6, 17.0],
                    dir_deg: 25.0,
                    fov_deg: 90.0,
                    range_m: 30.0,
                },
                Camera {
                    id: s("cam2"),
                    pos: [39.4, 33.9],
                    dir_deg: 190.0,
                    fov_deg: 70.0,
                    range_m: 38.0,
                },
            ],
            hours: None,
            network: Some(templates::supermarket_network()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{area, bbox};

    #[test]
    fn supermarket_has_the_requested_zones_and_tills() {
        let m = Space::demo_supermarket();
        for k in [
            ZoneKind::Passage,
            ZoneKind::Entry,
            ZoneKind::Queue,
            ZoneKind::Open,
            ZoneKind::Service,
        ] {
            assert!(m.first_zone(k).is_some(), "{k:?}");
        }
        let (_, y0, _, y1) = bbox(&m.first_zone(ZoneKind::Passage).unwrap().poly);
        assert!((4.0..=5.0).contains(&(y1 - y0)), "walkway {} m", y1 - y0);
        assert!(m.assumed_dimensions);
        assert_eq!(m.till_counts(), (6, 4));
        assert!(area(&m.first_zone(ZoneKind::Open).unwrap().poly) > 500.0);
        let gondolas = m.fixtures.iter().filter(|f| f.id.starts_with('g')).count();
        assert_eq!(gondolas, 8);
        for l in &m.service_points[0].lanes {
            assert!(!m.solid_at(l.pos), "{} stands in the open", l.id);
        }
    }
}
