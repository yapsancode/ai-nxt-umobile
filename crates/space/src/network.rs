//! How a space is connected: the sensors, the box that reads them and the link to the cloud.
//! Optional on a `Space` (old plans have none). Positions are in metres on the same plan; the
//! drawing and the plain-words summary are for the owner, the simulator ignores all of it.

use proto::Pt;
use serde::{Deserialize, Serialize};

/// How the space reaches the Flowline cloud.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Uplink {
    /// Shop or building broadband.
    #[serde(rename = "wired")]
    Wired,
    /// 5G only (a pop-up, an event field, a separate clinic network).
    #[serde(rename = "5g")]
    FiveG,
    /// Broadband with a 5G modem as backup.
    #[serde(rename = "wired+5g_backup")]
    WiredFiveGBackup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    #[serde(rename = "camera")]
    Camera,
    /// The edge box: reads camera frames and sends only counts.
    #[serde(rename = "edge")]
    Edge,
    #[serde(rename = "router_5g")]
    Router5g,
    #[serde(rename = "switch_poe")]
    SwitchPoe,
    #[serde(rename = "ap_wifi")]
    ApWifi,
    #[serde(rename = "kiosk")]
    Kiosk,
    #[serde(rename = "phone_dock")]
    PhoneDock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkKind {
    #[serde(rename = "ethernet")]
    Ethernet,
    #[serde(rename = "5g")]
    FiveG,
    #[serde(rename = "wifi")]
    Wifi,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetDevice {
    pub id: String,
    pub kind: DeviceKind,
    pub pos: Pt,
    pub link: LinkKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Zone ids this device watches or serves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Network {
    pub uplink: Uplink,
    /// One plain line for the owner, e.g. "Shop broadband · staff phones on 5G (simulated)".
    pub summary: String,
    /// Longer explanation shown when the owner taps the summary (optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub devices: Vec<NetDevice>,
}

impl NetDevice {
    pub fn new(id: &str, kind: DeviceKind, pos: Pt, link: LinkKind, label: &str) -> NetDevice {
        NetDevice {
            id: id.into(),
            kind,
            pos,
            link,
            label: label.into(),
            note: None,
            covers: vec![],
        }
    }

    pub fn note(mut self, note: &str) -> NetDevice {
        self.note = Some(note.into());
        self
    }

    pub fn covers(mut self, zones: &[&str]) -> NetDevice {
        self.covers = zones.iter().map(|z| z.to_string()).collect();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names_match_the_web_contract() {
        let n = Network {
            uplink: Uplink::WiredFiveGBackup,
            summary: "x".into(),
            detail: None,
            devices: vec![
                NetDevice::new("r", DeviceKind::Router5g, [1.0, 2.0], LinkKind::FiveG, "Router").covers(&["q"]),
                NetDevice::new("s", DeviceKind::SwitchPoe, [1.0, 2.0], LinkKind::Ethernet, "Switch"),
            ],
        };
        let t = serde_json::to_string(&n).unwrap();
        for want in [
            "\"wired+5g_backup\"",
            "\"router_5g\"",
            "\"switch_poe\"",
            "\"5g\"",
            "\"ethernet\"",
            "\"covers\":[\"q\"]",
        ] {
            assert!(t.contains(want), "{want} in {t}");
        }
        assert!(!t.contains("note"), "empty note is skipped: {t}");
        let back: Network = serde_json::from_str(&t).unwrap();
        assert_eq!(back, n);
    }
}
