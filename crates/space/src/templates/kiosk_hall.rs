//! Ticket hall: self-service ticketing kiosks and two staffed help counters, off a concourse.
//!
//! ALL DIMENSIONS ASSUMED: hall 28 × 16 m, concourse 5.9 m wide along the front. Seven kiosks
//! (~50 s each, a fifth of people need help) against the back wall, two help counters (~60 s), seating
//! on the east side. People share one line for the kiosks; when it is full it spills out of the
//! entrance onto the concourse. Every kiosk has its own 5G modem; cameras are on ethernet.

use super::{cam, door, fixture, wall, zone};
use crate::{
    DeviceKind as K, FixtureKind as F, Hours, Lane, LaneKind, LaneOpts, LinkKind as L, NetDevice, Network,
    ServicePoint, Space, Uplink, ZoneKind as Z, rect,
};

const FRONT: f64 = 16.0;
const KIOSK_X: [f64; 7] = [3.0, 4.9, 6.8, 8.7, 10.6, 12.5, 14.4];

impl Space {
    pub fn kiosk_hall() -> Space {
        let (w, d) = (28.0, 22.0);
        let s = |v: &str| v.to_string();
        let mut fixtures = vec![fixture("staff", F::Store, "Staff room", rect(0.3, 0.3, 2.3, 3.0))];
        let mut lanes = vec![];
        for (k, x) in [19.0, 22.5].into_iter().enumerate() {
            fixtures.push(fixture(
                &format!("hc{}", k + 1),
                F::Counter,
                &format!("Help counter {}", k + 1),
                rect(x - 1.0, 2.1, x + 1.0, 2.8),
            ));
            lanes.push(Lane::new(
                &format!("H{}", k + 1),
                [x, 3.4],
                LaneKind::Registration,
                Some(&format!("Counter {}", k + 1)),
            ));
        }
        for (k, x) in KIOSK_X.into_iter().enumerate() {
            fixtures.push(fixture(
                &format!("k{}", k + 1),
                F::Counter,
                &format!("Self-service kiosk {}", k + 1),
                rect(x - 0.45, 1.4, x + 0.45, 2.2),
            ));
            let mut lane = Lane::new(
                &format!("K{}", k + 1),
                [x, 3.0],
                LaneKind::Kiosk,
                Some(&format!("Kiosk {}", k + 1)),
            );
            lane.opts = LaneOpts {
                assist_share: 0.2,
                assist_extra_s: 20.0,
                ..LaneOpts::default()
            };
            lanes.push(lane);
        }
        fixtures.push(fixture(
            "posts",
            F::Barrier,
            "Queue posts and tape",
            rect(2.0, 4.2, 15.6, 14.0),
        ));
        for k in 0..3 {
            let y = 5.0 + 3.0 * k as f64;
            fixtures.push(fixture(
                &format!("bench{}", k + 1),
                F::Table,
                &format!("Bench {}", k + 1),
                rect(25.4, y, 26.8, y + 0.8),
            ));
        }
        Space {
            id: s("kiosk-hall"),
            name: s("Ticket hall · self-service kiosks"),
            width_m: w,
            depth_m: d,
            assumed_dimensions: true,
            walls: vec![
                wall([0.0, 0.0], [w, 0.0]),
                wall([0.0, 0.0], [0.0, FRONT]),
                wall([w, 0.0], [w, FRONT]),
                wall([0.0, FRONT], [11.0, FRONT]),
                wall([17.0, FRONT], [w, FRONT]),
                wall([0.0, d], [w, d]),
            ],
            openings: vec![
                door([11.0, FRONT], [17.0, FRONT], "Main entrance"),
                door([0.0, FRONT + 0.1], [0.0, d], "Concourse west"),
                door([w, FRONT + 0.1], [w, d], "Concourse east"),
            ],
            fixtures,
            zones: vec![
                zone("entry", Z::Entry, "Entry", rect(11.0, 14.4, 17.0, FRONT)),
                zone(
                    "kiosk_queue",
                    Z::Queue,
                    "Queue · Kiosks and help counters",
                    rect(1.5, 3.6, 24.0, 14.5),
                ),
                zone(
                    "kiosks",
                    Z::Service,
                    "Kiosks and help counters",
                    rect(2.4, 1.3, 24.0, 3.3),
                ),
                zone("passage", Z::Passage, "Concourse", rect(0.0, FRONT + 0.1, w, d)),
                zone("seating", Z::Open, "Seating", rect(24.6, 4.0, 27.6, 14.0)),
            ],
            service_points: vec![ServicePoint {
                id: s("kiosks"),
                label: s("Kiosks and help counters"),
                lanes,
            }],
            cameras: vec![
                cam("cam1", [13.0, 0.6], [13.0, 17.0], 110.0, 20.0),
                cam("cam2", [27.4, 15.3], [5.0, 8.0], 80.0, 26.0),
                cam("cam3", [1.0, 21.4], [28.0, 19.0], 80.0, 32.0),
            ],
            hours: Some(Hours::new("06:00", Some("23:30"), "24:00")),
            network: Some(network()),
        }
    }
}

fn network() -> Network {
    let mut devices = vec![
        NetDevice::new(
            "cam1",
            K::Camera,
            [13.0, 0.6],
            L::Ethernet,
            "Camera 1 · kiosk queue and door",
        )
        .note("PoE")
        .covers(&["kiosk_queue", "entry", "passage"]),
        NetDevice::new(
            "cam2",
            K::Camera,
            [27.4, 15.3],
            L::Ethernet,
            "Camera 2 · queue from the east",
        )
        .note("PoE")
        .covers(&["kiosk_queue", "kiosks"]),
        NetDevice::new("cam3", K::Camera, [1.0, 21.4], L::Ethernet, "Camera 3 · concourse")
            .note("PoE; counts people passing")
            .covers(&["passage"]),
        NetDevice::new("poe", K::SwitchPoe, [1.0, 1.0], L::Ethernet, "PoE switch · staff room"),
        NetDevice::new("edge", K::Edge, [1.0, 2.0], L::Ethernet, "Edge box · staff room")
            .note("Reads the frames; only counts leave the box"),
        NetDevice::new(
            "router",
            K::ApWifi,
            [1.8, 1.0],
            L::Ethernet,
            "Building broadband router",
        )
        .note("Main uplink"),
        NetDevice::new("r5g", K::Router5g, [1.8, 2.0], L::FiveG, "5G backup router")
            .note("Takes over if the broadband drops (simulated)"),
        NetDevice::new(
            "phone1",
            K::PhoneDock,
            [20.8, 1.2],
            L::FiveG,
            "Staff phone · help counters",
        )
        .note("Floor tasks arrive here (simulated 5G)"),
    ];
    for (k, x) in KIOSK_X.into_iter().enumerate() {
        devices.push(
            NetDevice::new(
                &format!("kiosk{}", k + 1),
                K::Kiosk,
                [x, 1.8],
                L::FiveG,
                &format!("Kiosk {} · own 5G modem", k + 1),
            )
            .note("Each kiosk has its own 5G modem (simulated)"),
        );
    }
    Network {
        uplink: Uplink::WiredFiveGBackup,
        summary: "Wired + 5G backup · kiosks on own 5G modems · staff phones on 5G".into(),
        detail: Some(
            "Building broadband is the main uplink with a 5G router as backup. Every kiosk has its own 5G modem, and the cameras are wired (PoE) to the edge box in the staff room. Staff phones use 5G. The 5G links are simulated."
                .into(),
        ),
        devices,
    }
}
