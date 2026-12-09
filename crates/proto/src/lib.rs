//! Shared types. Field names and shapes mirror `web/src/api/types.ts` exactly (snake_case JSON).
//! Units: metres, seconds, people per m².

use serde::{Deserialize, Serialize};

pub type Pt = [f64; 2];

/// Fruin Level of Service for walkways (AITPM Pedestrian Guidelines 2024), people per m².
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Los {
    A,
    B,
    C,
    D,
    E,
    F,
}

impl Los {
    pub fn from_density(d: f64) -> Los {
        match d {
            d if d < 0.31 => Los::A,
            d if d < 0.43 => Los::B,
            d if d < 0.72 => Los::C,
            d if d < 1.08 => Los::D,
            d if d < 2.15 => Los::E,
            _ => Los::F,
        }
    }
    pub fn letter(self) -> &'static str {
        ["A", "B", "C", "D", "E", "F"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonKind {
    Shopper,
    Passer,
    Staff,
    Group,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonState {
    Walking,
    Queuing,
    Serving,
    Standing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Person {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub kind: PersonKind,
    pub state: PersonState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordStatus {
    Ok,
    Uncertain,
    Unknown,
}

/// The challenge brief's sample record, one per zone.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZoneRecord {
    pub window: String,
    pub zone: String,
    pub waiting_est: Option<u32>,
    pub arrivals_per_min: Option<f64>,
    pub passing_per_min: Option<f64>,
    pub passage_overlap_s: f64,
    pub frame_ts: String,
    pub confidence: f64,
    pub status: RecordStatus,
    pub last_obs_age_s: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grade {
    pub density: f64,
    pub los: Los,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worst_x: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertLevel {
    Ok,
    Watch,
    Review,
    Alert,
    Critical,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Alert {
    pub level: AlertLevel,
    pub title: String,
    pub reason: String,
    pub zone: String,
    pub since: Option<String>,
    pub overlap_s: f64,
    pub confidence: f64,
    pub frame_age_s: f64,
    pub ai_text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Forecast {
    pub arrivals_per_min: f64,
    pub capacity_per_min: f64,
    pub queue_now: u32,
    pub queue_in_3min: f64,
    pub spill_in_s: Option<f64>,
    pub passage_los_in_3min: Los,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhatIfId {
    DoNothing,
    #[serde(rename = "open_lane_2")]
    OpenLane2,
    FoldLine,
    Reroute,
    /// Sites with 3+ checkouts: one shared snake line feeding every open checkout.
    SingleLine,
    /// Quiet time: close the least-busy open checkout and free its cashier for other work. Never
    /// part of the what-if forks (`ALL`); it comes from the quiet-time advice and the Team.
    #[serde(rename = "close_checkout")]
    CloseLane,
}

impl WhatIfId {
    /// The four responses every site has (the pop-up concourse offers exactly these).
    pub const ALL: [WhatIfId; 4] = [
        WhatIfId::DoNothing,
        WhatIfId::OpenLane2,
        WhatIfId::FoldLine,
        WhatIfId::Reroute,
    ];
    /// Every id that can appear on the wire (for parsing).
    pub const EVERY: [WhatIfId; 6] = [
        WhatIfId::DoNothing,
        WhatIfId::OpenLane2,
        WhatIfId::FoldLine,
        WhatIfId::Reroute,
        WhatIfId::SingleLine,
        WhatIfId::CloseLane,
    ];
    pub fn label(self) -> &'static str {
        match self {
            WhatIfId::DoNothing => "Do nothing",
            WhatIfId::OpenLane2 => "Open another checkout",
            WhatIfId::FoldLine => "Fold the line",
            WhatIfId::Reroute => "Redirect queue into store",
            WhatIfId::SingleLine => "One shared line",
            WhatIfId::CloseLane => "Close the quietest checkout",
        }
    }
    pub fn task_title(self) -> &'static str {
        match self {
            WhatIfId::DoNothing => "Keep watching Checkout A",
            WhatIfId::OpenLane2 => "Open another checkout now",
            WhatIfId::FoldLine => "Fold the queue into the barriers",
            WhatIfId::Reroute => "Guide the queue back into the store",
            WhatIfId::SingleLine => "Switch to one shared line for all checkouts",
            WhatIfId::CloseLane => {
                "Close the quiet checkout after the last customer, then restock or help on the floor"
            }
        }
    }
    pub fn id_str(self) -> &'static str {
        match self {
            WhatIfId::DoNothing => "do_nothing",
            WhatIfId::OpenLane2 => "open_lane_2",
            WhatIfId::FoldLine => "fold_line",
            WhatIfId::Reroute => "reroute",
            WhatIfId::SingleLine => "single_line",
            WhatIfId::CloseLane => "close_checkout",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WhatIfOption {
    pub id: WhatIfId,
    pub label: String,
    pub blocked_s: f64,
    pub avg_wait_s: f64,
    pub peak_queue: u32,
    pub passage_los: Los,
    pub entrance_los: Los,
    pub staff_delta: i32,
    pub note: String,
    pub recommended: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WhatIf {
    pub horizon_s: f64,
    pub computed_ms: f64,
    pub options: Vec<WhatIfOption>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_bands_match_fruin() {
        assert_eq!(Los::from_density(0.0), Los::A);
        assert_eq!(Los::from_density(0.31), Los::B);
        assert_eq!(Los::from_density(0.43), Los::C);
        assert_eq!(Los::from_density(0.72), Los::D);
        assert_eq!(Los::from_density(1.08), Los::E);
        assert_eq!(Los::from_density(2.15), Los::F);
    }

    #[test]
    fn whatif_ids_serialise_like_the_contract() {
        for id in WhatIfId::EVERY {
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, format!("\"{}\"", id.id_str()));
            let back: WhatIfId = serde_json::from_str(&json).unwrap();
            assert_eq!(back, id);
        }
    }
}
