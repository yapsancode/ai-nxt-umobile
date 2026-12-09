//! Network layouts of the two original sites (their plans live in `lib.rs` and `supermarket.rs`).

use crate::{DeviceKind as K, LinkKind as L, NetDevice, Network, Uplink};

/// The pop-up on a mall concourse: no wired line, so everything goes out on 5G.
pub(crate) fn concourse_network() -> Network {
    Network {
        uplink: Uplink::FiveG,
        summary: "Pop-up on 5G · no wired line · staff phones on 5G".into(),
        detail: Some(
            "A pop-up has no wired line, so the uplink is U Mobile 5G and staff phones use 5G too. The 5G links are simulated."
                .into(),
        ),
        devices: vec![
            NetDevice::new(
                "cam1",
                K::Camera,
                [0.4, 0.4],
                L::Wifi,
                "Camera 1 · shop floor and entrance",
            )
            .note("Battery/mains camera on the shop Wi-Fi; no cable run in a pop-up")
            .covers(&["checkout_a", "checkout_a2", "entry", "passage"]),
            NetDevice::new(
                "cam2",
                K::Camera,
                [19.6, 13.6],
                L::Wifi,
                "Camera 2 · passage and checkout",
            )
            .note("Looks back along the passage")
            .covers(&["checkout_a", "passage"]),
            NetDevice::new("ap", K::ApWifi, [19.35, 3.0], L::Wifi, "Pop-up Wi-Fi")
                .note("Private SSID for the two cameras"),
            NetDevice::new("edge", K::Edge, [19.35, 1.0], L::Ethernet, "Edge box · store room")
                .note("Reads the frames; only counts leave the box"),
            NetDevice::new("r5g", K::Router5g, [19.35, 2.0], L::FiveG, "U Mobile 5G router")
                .note("Only uplink on site (simulated)"),
            NetDevice::new("phone1", K::PhoneDock, [18.4, 7.0], L::FiveG, "Staff phone · checkout")
                .note("Floor tasks arrive here (simulated 5G)"),
        ],
    }
}

/// The mall supermarket: building broadband with a 5G modem as backup.
pub(crate) fn supermarket_network() -> Network {
    Network {
        uplink: Uplink::WiredFiveGBackup,
        summary: "Wired broadband · 5G backup · staff phones on 5G".into(),
        detail: Some(
            "Building broadband is the main uplink and a 5G modem takes over if it drops. Staff phones use 5G. The 5G links are simulated."
                .into(),
        ),
        devices: vec![
            NetDevice::new(
                "cam1",
                K::Camera,
                [0.6, 17.0],
                L::Ethernet,
                "Camera 1 · checkout bank and entry gate",
            )
            .note("PoE")
            .covers(&["checkout_a", "tills", "entry"]),
            NetDevice::new("cam2", K::Camera, [39.4, 33.9], L::Ethernet, "Camera 2 · mall walkway")
                .note("PoE, on the storefront pillar")
                .covers(&["passage"]),
            NetDevice::new(
                "poe",
                K::SwitchPoe,
                [39.4, 4.0],
                L::Ethernet,
                "PoE switch · comms cabinet",
            ),
            NetDevice::new("edge", K::Edge, [38.4, 4.0], L::Ethernet, "Edge box · comms cabinet")
                .note("Reads the frames; only counts leave the box"),
            NetDevice::new(
                "router",
                K::ApWifi,
                [37.4, 4.0],
                L::Ethernet,
                "Store broadband router + Wi-Fi",
            )
            .note("Main uplink"),
            NetDevice::new("r5g", K::Router5g, [36.4, 4.0], L::FiveG, "5G backup router")
                .note("Takes over if the broadband drops (simulated)"),
            NetDevice::new(
                "phone1",
                K::PhoneDock,
                [20.0, 28.3],
                L::FiveG,
                "Staff phone dock · checkout bank",
            )
            .note("Floor tasks arrive here (simulated 5G)"),
        ],
    }
}
