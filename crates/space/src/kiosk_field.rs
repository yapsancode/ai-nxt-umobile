//! "Kiosk field": an open-air test plan (festival grounds, 40 × 30 m, no walls and no barriers) with
//! four self-service kiosks and one staffed help desk. The plan rectangle is the boundary. Dimensions
//! are ASSUMED.

use crate::{Fixture, FixtureKind, Lane, LaneKind, LaneOpts, ServicePoint, Space, Zone, ZoneKind, rect};

impl Space {
    /// An open-air plan with no walls: 4 kiosks (a quarter of people need help) and a help desk.
    pub fn kiosk_field() -> Space {
        let s = |v: &str| v.to_string();
        let row_y = 20.0;
        let mut lanes = vec![Lane::new("H1", [5.0, row_y], LaneKind::Registration, Some("Help desk"))];
        let mut fixtures = vec![Fixture {
            id: s("hd"),
            kind: FixtureKind::Counter,
            label: s("Help desk table"),
            poly: rect(4.6, row_y + 0.6, 5.4, row_y + 1.4),
        }];
        for (k, x) in [11.0, 17.0, 23.0, 29.0].into_iter().enumerate() {
            let mut lane = Lane::new(&format!("K{}", k + 1), [x, row_y], LaneKind::Kiosk, None);
            lane.opts = LaneOpts {
                assist_share: 0.25,
                assist_extra_s: 20.0,
                ..LaneOpts::default()
            };
            lanes.push(lane);
            fixtures.push(Fixture {
                id: format!("k{}", k + 1),
                kind: FixtureKind::Counter,
                label: format!("Kiosk {} stand", k + 1),
                poly: rect(x - 0.4, row_y + 0.6, x + 0.4, row_y + 1.4),
            });
        }
        Space {
            id: s("kiosk-field"),
            name: s("Kiosk field · open air"),
            width_m: 40.0,
            depth_m: 30.0,
            assumed_dimensions: true,
            walls: vec![],
            openings: vec![],
            fixtures,
            zones: vec![
                Zone {
                    id: s("entry"),
                    kind: ZoneKind::Entry,
                    label: s("Entry"),
                    poly: rect(2.0, 24.0, 8.0, 29.0),
                },
                Zone {
                    id: s("queue"),
                    kind: ZoneKind::Queue,
                    label: s("Queue · Kiosks"),
                    poly: rect(4.0, 12.0, 32.0, 19.5),
                },
                Zone {
                    id: s("passage"),
                    kind: ZoneKind::Passage,
                    label: s("Walkway"),
                    poly: rect(0.0, 4.0, 40.0, 8.5),
                },
                Zone {
                    id: s("field"),
                    kind: ZoneKind::Open,
                    label: s("Field"),
                    poly: rect(0.0, 9.0, 40.0, 30.0),
                },
            ],
            service_points: vec![ServicePoint {
                id: s("kiosks"),
                label: s("Kiosks"),
                lanes,
            }],
            cameras: vec![],
            hours: None,
            network: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check;

    #[test]
    fn the_open_air_plan_passes_the_plan_check() {
        let s = Space::kiosk_field();
        assert!(s.is_open_air() && !s.has_barriers());
        let c = check(&s);
        assert!(c.ok, "{:?}", c.errors);
        assert_eq!((c.checkouts, c.self_checkouts), (1, 4));
        let labels: Vec<String> = s.checkouts().into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Help desk", "Kiosk 1", "Kiosk 2", "Kiosk 3", "Kiosk 4"]);
    }
}
