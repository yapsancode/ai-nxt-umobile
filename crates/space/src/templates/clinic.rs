//! Outpatient clinic floor: registration hall off a through corridor.
//!
//! ALL DIMENSIONS ASSUMED: hall 26 × 14 m, corridor 3.9 m wide along the front. Three registration
//! counters against the back wall (~75 s each), a pharmacy pickup counter in the back corner, a
//! seated waiting area on the east side, the main door onto the corridor. The registration line
//! forms in front of the counters and, when full, spills out of the door into the corridor.
//! Flowline runs on its own 5G link, apart from the clinical network.

use super::{cam, door, fixture, wall, zone};
use crate::{
    DeviceKind as K, FixtureKind as F, Hours, Lane, LaneKind, LinkKind as L, NetDevice, Network, ServicePoint, Space,
    Uplink, ZoneKind as Z, rect,
};

const FRONT: f64 = 14.0;

impl Space {
    pub fn clinic_outpatient() -> Space {
        let (w, d) = (26.0, 18.0);
        let s = |v: &str| v.to_string();
        let mut fixtures = vec![fixture("office", F::Store, "Back office", rect(14.0, 0.3, 17.0, 4.5))];
        let mut lanes = vec![];
        for k in 0..3 {
            let x = 4.0 + 3.5 * k as f64;
            fixtures.push(fixture(
                &format!("rc{}", k + 1),
                F::Counter,
                &format!("Registration counter {}", k + 1),
                rect(x - 1.2, 2.5, x + 1.2, 3.2),
            ));
            lanes.push(Lane::new(
                &format!("R{}", k + 1),
                [x, 3.8],
                LaneKind::Registration,
                Some(&format!("Counter {}", k + 1)),
            ));
        }
        fixtures.push(fixture(
            "pharm",
            F::Counter,
            "Pharmacy pickup counter",
            rect(19.5, 0.6, 24.5, 1.4),
        ));
        fixtures.push(fixture(
            "posts",
            F::Barrier,
            "Queue posts and tape",
            rect(2.4, 4.2, 12.6, 10.2),
        ));
        for k in 0..4 {
            let y = 6.0 + 1.6 * k as f64;
            fixtures.push(fixture(
                &format!("seat{}", k + 1),
                F::Table,
                &format!("Seating row {}", k + 1),
                rect(18.5, y, 23.5, y + 0.7),
            ));
        }
        Space {
            id: s("clinic-outpatient"),
            name: s("Outpatient clinic · registration hall"),
            width_m: w,
            depth_m: d,
            assumed_dimensions: true,
            walls: vec![
                wall([0.0, 0.0], [w, 0.0]),
                wall([0.0, 0.0], [0.0, FRONT]),
                wall([w, 0.0], [w, FRONT]),
                wall([0.0, FRONT], [6.0, FRONT]),
                wall([10.0, FRONT], [w, FRONT]),
                wall([0.0, d], [w, d]),
            ],
            openings: vec![
                door([6.0, FRONT], [10.0, FRONT], "Main entrance"),
                door([0.0, FRONT + 0.1], [0.0, d], "Corridor west"),
                door([w, FRONT + 0.1], [w, d], "Corridor east"),
            ],
            fixtures,
            zones: vec![
                zone("entry", Z::Entry, "Entry", rect(6.0, 12.4, 10.0, FRONT)),
                zone(
                    "registration_queue",
                    Z::Queue,
                    "Queue · Registration",
                    rect(2.4, 3.6, 12.6, 10.6),
                ),
                zone(
                    "registration",
                    Z::Service,
                    "Registration counters",
                    rect(2.4, 1.4, 12.6, 3.3),
                ),
                zone("pharmacy", Z::Service, "Pharmacy pickup", rect(19.5, 1.4, 24.5, 3.6)),
                zone("passage", Z::Passage, "Corridor", rect(0.0, FRONT + 0.1, w, d)),
                zone("waiting", Z::Open, "Seated waiting area", rect(17.5, 4.8, 24.8, 12.6)),
            ],
            service_points: vec![ServicePoint {
                id: s("registration"),
                label: s("Registration"),
                lanes,
            }],
            cameras: vec![
                cam("cam1", [8.0, 0.6], [8.0, 15.0], 100.0, 18.0),
                cam("cam2", [0.7, 13.3], [13.0, 4.0], 80.0, 18.0),
                cam("cam3", [1.0, 16.0], [26.0, 16.0], 90.0, 28.0),
            ],
            hours: Some(Hours::new("08:00", Some("16:30"), "17:00")),
            network: Some(network()),
        }
    }
}

fn network() -> Network {
    Network {
        uplink: Uplink::FiveG,
        summary: "Own 5G link · off the hospital LAN · staff phones on 5G".into(),
        detail: Some(
            "Flowline runs on its own 5G link, separate from the clinical network (OFF the hospital LAN). Cameras are wired (PoE) to an edge box in the back office; counts only, no faces stored. All of this is simulated in the demo."
                .into(),
        ),
        devices: vec![
            NetDevice::new(
                "cam1",
                K::Camera,
                [8.0, 0.6],
                L::Ethernet,
                "Camera 1 · registration queue and door",
            )
            .note("PoE; no faces stored")
            .covers(&["registration_queue", "entry", "passage"]),
            NetDevice::new(
                "cam2",
                K::Camera,
                [0.7, 13.3],
                L::Ethernet,
                "Camera 2 · queue from the door",
            )
            .note("PoE")
            .covers(&["registration_queue", "registration"]),
            NetDevice::new("cam3", K::Camera, [1.0, 16.0], L::Ethernet, "Camera 3 · corridor")
                .note("PoE; counts people passing, nothing else")
                .covers(&["passage"]),
            NetDevice::new(
                "poe",
                K::SwitchPoe,
                [15.0, 1.0],
                L::Ethernet,
                "PoE switch · back office",
            ),
            NetDevice::new("edge", K::Edge, [16.0, 1.0], L::Ethernet, "Edge box · back office")
                .note("Reads the frames; only counts leave the box"),
            NetDevice::new("r5g", K::Router5g, [15.5, 2.4], L::FiveG, "5G router (Flowline only)")
                .note("Not connected to the clinical network or patient systems (simulated 5G)"),
            NetDevice::new(
                "phone1",
                K::PhoneDock,
                [1.2, 1.9],
                L::FiveG,
                "Staff phone · registration",
            )
            .note("Floor tasks arrive here (simulated 5G)"),
        ],
    }
}
