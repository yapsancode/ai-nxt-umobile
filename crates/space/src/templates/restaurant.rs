//! Quick-service restaurant: a food-court unit whose front opens onto the mall walkway.
//!
//! ALL DIMENSIONS ASSUMED: unit 16 × 14 m, mall walkway 3.9 m wide along the front. Order counter
//! with 3 tills against the back wall (~55 s per order), 2 self-order kiosks, a pickup counter on the
//! east wall, dining tables by the entrance. The line forms in front of the tills and, when full,
//! spills out of the entrance into the walkway. Shop broadband, cameras on PoE.

use super::{cam, door, fixture, wall, zone};
use crate::{
    DeviceKind as K, FixtureKind as F, Hours, Lane, LaneKind, LaneOpts, LinkKind as L, NetDevice, Network,
    ServicePoint, Space, Uplink, ZoneKind as Z, rect,
};

const FRONT: f64 = 14.0;

impl Space {
    pub fn restaurant_qsr() -> Space {
        let (w, d) = (16.0, 18.0);
        let s = |v: &str| v.to_string();
        let mut fixtures = vec![fixture("kitchen", F::Store, "Kitchen line", rect(0.3, 0.3, 10.0, 1.3))];
        let mut lanes = vec![];
        for k in 0..3 {
            let x = 2.5 + 2.5 * k as f64;
            fixtures.push(fixture(
                &format!("oc{}", k + 1),
                F::Counter,
                &format!("Order counter {}", k + 1),
                rect(x - 0.9, 2.5, x + 0.9, 3.2),
            ));
            lanes.push(Lane::new(
                &format!("T{}", k + 1),
                [x, 3.8],
                LaneKind::Staffed,
                Some(&format!("Till {}", k + 1)),
            ));
        }
        for k in 0..2 {
            let x = 12.0 + 2.0 * k as f64;
            fixtures.push(fixture(
                &format!("ko{}", k + 1),
                F::Counter,
                &format!("Self-order kiosk {}", k + 1),
                rect(x - 0.4, 1.2, x + 0.4, 1.9),
            ));
            let mut lane = Lane::new(
                &format!("K{}", k + 1),
                [x, 2.6],
                LaneKind::Kiosk,
                Some(&format!("Kiosk {}", k + 1)),
            );
            lane.opts = LaneOpts {
                assist_share: 0.15,
                assist_extra_s: 20.0,
                ..LaneOpts::default()
            };
            lanes.push(lane);
        }
        fixtures.push(fixture(
            "pickup",
            F::Counter,
            "Pickup counter",
            rect(14.7, 6.0, 15.7, 10.0),
        ));
        fixtures.push(fixture(
            "posts",
            F::Barrier,
            "Queue posts and tape",
            rect(1.2, 4.2, 9.0, 9.4),
        ));
        for (k, (x, y)) in [(1.0, 10.4), (3.6, 10.4), (1.0, 12.2), (3.6, 12.2)]
            .into_iter()
            .enumerate()
        {
            fixtures.push(fixture(
                &format!("tb{}", k + 1),
                F::Table,
                &format!("Table {}", k + 1),
                rect(x, y, x + 1.6, y + 1.0),
            ));
        }
        Space {
            id: s("restaurant-qsr"),
            name: s("Quick-service restaurant · food court unit"),
            width_m: w,
            depth_m: d,
            assumed_dimensions: true,
            walls: vec![
                wall([0.0, 0.0], [w, 0.0]),
                wall([0.0, 0.0], [0.0, FRONT]),
                wall([w, 0.0], [w, FRONT]),
                wall([0.0, FRONT], [6.5, FRONT]),
                wall([9.5, FRONT], [w, FRONT]),
                wall([0.0, d], [w, d]),
            ],
            openings: vec![
                door([6.5, FRONT], [9.5, FRONT], "Entrance"),
                door([0.0, FRONT + 0.1], [0.0, d], "Mall walkway west"),
                door([w, FRONT + 0.1], [w, d], "Mall walkway east"),
            ],
            fixtures,
            zones: vec![
                zone("entry", Z::Entry, "Entry", rect(6.5, 12.4, 9.5, FRONT)),
                zone(
                    "order_queue",
                    Z::Queue,
                    "Queue · Order counter",
                    rect(1.0, 3.6, 9.4, 9.6),
                ),
                zone(
                    "kiosk_queue",
                    Z::Queue,
                    "Queue · Self-order kiosks",
                    rect(11.0, 3.6, 14.2, 13.6),
                ),
                zone("order", Z::Service, "Order counter", rect(1.0, 1.4, 9.4, 3.3)),
                zone("pickup", Z::Service, "Pickup", rect(14.2, 5.8, 15.9, 10.2)),
                zone("passage", Z::Passage, "Mall walkway", rect(0.0, FRONT + 0.1, w, d)),
                zone("dining", Z::Open, "Dining area", rect(0.3, 10.0, 5.6, 13.8)),
            ],
            service_points: vec![ServicePoint {
                id: s("order"),
                label: s("Order counter and kiosks"),
                lanes,
            }],
            cameras: vec![
                cam("cam1", [8.0, 1.6], [8.0, 15.5], 100.0, 18.0),
                cam("cam2", [0.7, 13.3], [13.0, 6.0], 90.0, 18.0),
            ],
            hours: Some(Hours::new("10:00", Some("21:30"), "22:00")),
            network: Some(network()),
        }
    }
}

fn network() -> Network {
    Network {
        uplink: Uplink::Wired,
        summary: "Shop broadband · 5G optional · staff phones on 5G".into(),
        detail: Some(
            "Shop broadband carries the counts to Flowline; a 5G router is optional. Cameras are wired to the edge box, and staff phones use 5G so crowded Wi-Fi does not touch them. The 5G links are simulated."
                .into(),
        ),
        devices: vec![
            NetDevice::new(
                "cam1",
                K::Camera,
                [8.0, 1.6],
                L::Ethernet,
                "Ceiling camera 1 · order queue and door",
            )
            .note("PoE; counts only, no faces stored")
            .covers(&["order_queue", "entry", "passage"]),
            NetDevice::new(
                "cam2",
                K::Camera,
                [0.7, 13.3],
                L::Ethernet,
                "Ceiling camera 2 · kiosks and pickup",
            )
            .note("PoE")
            .covers(&["kiosk_queue", "pickup", "order_queue"]),
            NetDevice::new(
                "poe",
                K::SwitchPoe,
                [10.6, 0.8],
                L::Ethernet,
                "PoE switch · back of house",
            ),
            NetDevice::new("edge", K::Edge, [11.6, 0.8], L::Ethernet, "Edge box · back of house")
                .note("Reads the frames; only counts leave the box"),
            NetDevice::new(
                "router",
                K::ApWifi,
                [9.6, 0.8],
                L::Ethernet,
                "Shop broadband router + Wi-Fi",
            )
            .note("Main uplink"),
            NetDevice::new("r5g", K::Router5g, [12.6, 0.8], L::FiveG, "5G router (optional)")
                .note("Not needed unless the shop line is unreliable (simulated)"),
            NetDevice::new("kiosk1", K::Kiosk, [12.0, 1.5], L::Ethernet, "Self-order kiosk 1"),
            NetDevice::new("kiosk2", K::Kiosk, [14.0, 1.5], L::Ethernet, "Self-order kiosk 2"),
            NetDevice::new(
                "phone1",
                K::PhoneDock,
                [1.0, 1.9],
                L::FiveG,
                "Staff phone · order counter",
            )
            .note("Floor tasks arrive here (simulated 5G)"),
        ],
    }
}
