//! Outdoor event entry (festival or concert): open air, no walls.
//!
//! ALL DIMENSIONS ASSUMED: site 60 × 40 m. Six entry gates (bag check + ticket scan, ~20 s each)
//! along the fence line at the north; the holding pen with crowd barriers south of them, in front
//! of the gates; the public footpath and road edge (7 m) along the south edge is the passage that
//! must stay clear. First-aid tent east of the pen, site office container behind the gates.
//! Pole cameras on a portable PoE switch, edge box in the office container, 5G only.

use super::{cam, fixture, zone};
use crate::{
    DeviceKind as K, FixtureKind as F, Hours, Lane, LaneKind, LinkKind as L, NetDevice, Network, ServicePoint, Space,
    Uplink, ZoneKind as Z, rect,
};

const GATE_Y: f64 = 12.4;

impl Space {
    pub fn event_entry() -> Space {
        let (w, d) = (60.0, 40.0);
        let s = |v: &str| v.to_string();
        let mut fixtures = vec![
            fixture("fence", F::Barrier, "Perimeter fence", rect(10.0, 10.4, 40.0, 10.7)),
            fixture("aid", F::Store, "First-aid point", rect(41.0, 14.0, 45.0, 18.0)),
            fixture("office", F::Store, "Site office container", rect(42.0, 5.5, 48.0, 9.0)),
            fixture(
                "pen",
                F::Barrier,
                "Crowd barriers (holding pen)",
                rect(11.6, 12.6, 36.4, 22.6),
            ),
        ];
        let mut lanes = vec![];
        for k in 0..6 {
            let x = 14.0 + 4.0 * k as f64;
            fixtures.push(fixture(
                &format!("bag{}", k + 1),
                F::Counter,
                &format!("Bag check {}", k + 1),
                rect(x - 0.7, 10.9, x + 0.7, 11.6),
            ));
            lanes.push(Lane::new(
                &format!("G{}", k + 1),
                [x, GATE_Y],
                LaneKind::TicketCheck,
                Some(&format!("Gate {}", k + 1)),
            ));
        }
        Space {
            id: s("event-entry"),
            name: s("Outdoor event · entry gates"),
            width_m: w,
            depth_m: d,
            assumed_dimensions: true,
            walls: vec![],
            openings: vec![],
            fixtures,
            zones: vec![
                zone(
                    "entry",
                    Z::Entry,
                    "Entry (from the footpath)",
                    rect(16.0, 28.6, 32.0, 32.4),
                ),
                zone(
                    "gate_queue",
                    Z::Queue,
                    "Queue · Holding pen",
                    rect(11.6, 12.2, 36.4, 22.6),
                ),
                zone("gates", Z::Service, "Entry gates", rect(12.0, 9.4, 36.0, 12.2)),
                zone("first_aid", Z::Service, "First aid", rect(41.0, 14.0, 45.0, 18.0)),
                zone(
                    "passage",
                    Z::Passage,
                    "Public footpath and road edge",
                    rect(0.0, 32.5, w, d),
                ),
                zone("forecourt", Z::Open, "Forecourt", rect(0.5, 13.0, 10.5, 30.0)),
                zone(
                    "grounds",
                    Z::Open,
                    "Event grounds (inside the gates)",
                    rect(0.0, 0.0, w, 9.0),
                ),
            ],
            service_points: vec![ServicePoint {
                id: s("gates"),
                label: s("Entry gates"),
                lanes,
            }],
            cameras: vec![
                cam("cam1", [10.5, 11.0], [30.0, 29.0], 100.0, 34.0),
                cam("cam2", [37.5, 11.0], [20.0, 29.0], 100.0, 34.0),
                cam("cam3", [6.0, 31.5], [58.0, 36.0], 70.0, 56.0),
                cam("cam4", [54.0, 31.5], [2.0, 36.0], 70.0, 56.0),
            ],
            hours: Some(Hours::new("12:00", Some("22:00"), "23:00")),
            network: Some(network()),
        }
    }
}

fn network() -> Network {
    Network {
        uplink: Uplink::FiveG,
        summary: "5G Reserve priority · portable PoE switch · staff phones on 5G".into(),
        detail: Some(
            "Pole cameras sit on a portable PoE switch (site power), wired to an edge box in the site office container, then out on a 5G uplink with ULTRA5G Reserve priority because thousands of visitor phones share the cell. All of this is simulated in the demo."
                .into(),
        ),
        devices: vec![
            NetDevice::new("cam1", K::Camera, [10.5, 11.0], L::Ethernet, "Pole camera 1 · pen and gates")
                .note("Pole at the fence line; PoE")
                .covers(&["gate_queue", "entry", "passage"]),
            NetDevice::new("cam2", K::Camera, [37.5, 11.0], L::Ethernet, "Pole camera 2 · pen and gates")
                .note("Pole at the fence line; PoE")
                .covers(&["gate_queue", "entry", "passage"]),
            NetDevice::new("cam3", K::Camera, [6.0, 31.5], L::Ethernet, "Pole camera 3 · footpath east")
                .note("Pole on the footpath edge; counts people passing")
                .covers(&["passage"]),
            NetDevice::new("cam4", K::Camera, [54.0, 31.5], L::Ethernet, "Pole camera 4 · footpath west")
                .note("Pole on the footpath edge; counts people passing")
                .covers(&["passage"]),
            NetDevice::new("poe", K::SwitchPoe, [43.0, 6.5], L::Ethernet, "Portable PoE switch")
                .note("Powered on site (generator or mains drop), cabled along the fence"),
            NetDevice::new("edge", K::Edge, [44.5, 6.5], L::Ethernet, "Edge box · site office container")
                .note("Reads the frames; only counts leave the box"),
            NetDevice::new("r5g", K::Router5g, [46.0, 6.5], L::FiveG, "5G router · ULTRA5G Reserve")
                .note("No wired infrastructure on site; priority slice so thousands of visitor phones do not crowd it out (simulated)"),
            NetDevice::new("phone1", K::PhoneDock, [24.0, 9.8], L::FiveG, "Staff phone · gate marshal")
                .note("Floor tasks arrive here (simulated 5G)"),
        ],
    }
}
