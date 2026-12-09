//! Every assumed factor of the optional features, in one place.
//!
//! These numbers are ASSUMPTIONS, not measurements: no field data was used to set them. They are
//! returned by [`assumptions`] so the UI can label them ("assumed") next to any result they affect.
//! Change a value here and every feature that uses it follows.

use serde::{Deserialize, Serialize};

/// Bagging helper at a checkout: service time multiplier (ASSUMED).
pub const BAGGING_SERVICE_FACTOR: f64 = 0.75;
/// Line-buster pre-scanning the people in a line: service time multiplier (ASSUMED).
pub const LINE_BUSTER_SERVICE_FACTOR: f64 = 0.8;
/// A party (group of 2+) pays as one, which takes longer than one person: multiplier (ASSUMED).
pub const GROUP_SERVICE_FACTOR: f64 = 1.3;
/// A person who needs help at a kiosk takes `assist_extra_s` longer without a helper; with one
/// at hand the extra time shrinks by this factor (ASSUMED).
pub const HELPER_ASSIST_FACTOR: f64 = 0.5;
/// "Send people to self-checkout": share of buyers choosing self-service goes up by this much while
/// a team member redirects (ASSUMED).
pub const TO_SELF_SHARE_BOOST: f64 = 0.3;
/// A line-buster serves the next N people in the line (ASSUMED).
pub const LINE_BUSTER_PEOPLE: usize = 8;
/// How long a low-cost move lasts when the request does not say (minutes, ASSUMED).
pub const DEFAULT_MOVE_MINUTES: f64 = 10.0;
/// Express lane: most items in a basket (ASSUMED).
pub const EXPRESS_DEFAULT_MAX_ITEMS: u32 = 5;
/// Kiosk fault: nothing assumed; the owner gives the minutes.

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assumption {
    pub key: String,
    /// Plain words for the UI.
    pub label: String,
    pub value: f64,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assumptions {
    /// Always true: show these with an "assumed" label.
    pub assumed: bool,
    pub note: String,
    pub items: Vec<Assumption>,
}

fn a(key: &str, label: &str, value: f64, unit: &str) -> Assumption {
    Assumption {
        key: key.into(),
        label: label.into(),
        value,
        unit: unit.into(),
    }
}

/// The assumed factors, for the UI to show with an "assumed" label.
pub fn assumptions() -> Assumptions {
    Assumptions {
        assumed: true,
        note: "These factors are assumptions, not measurements. Replace them with your own numbers when you have them."
            .into(),
        items: vec![
            a(
                "bagging_service_factor",
                "Bagging helper: time per customer",
                BAGGING_SERVICE_FACTOR,
                "x",
            ),
            a(
                "line_buster_service_factor",
                "Line-buster: time per customer",
                LINE_BUSTER_SERVICE_FACTOR,
                "x",
            ),
            a(
                "group_service_factor",
                "Group paying as one: time per party",
                GROUP_SERVICE_FACTOR,
                "x",
            ),
            a(
                "helper_assist_factor",
                "Kiosk help with a helper at hand: extra time",
                HELPER_ASSIST_FACTOR,
                "x",
            ),
            a(
                "to_self_share_boost",
                "Send people to self-checkout: more choose it",
                TO_SELF_SHARE_BOOST,
                "share",
            ),
            a(
                "line_buster_people",
                "Line-buster: people served ahead",
                LINE_BUSTER_PEOPLE as f64,
                "people",
            ),
            a(
                "default_move_minutes",
                "A low-cost move lasts",
                DEFAULT_MOVE_MINUTES,
                "min",
            ),
            a(
                "express_max_items",
                "Express lane: most items",
                EXPRESS_DEFAULT_MAX_ITEMS as f64,
                "items",
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assumptions_are_listed_and_marked_assumed() {
        let a = assumptions();
        assert!(a.assumed);
        let get = |k: &str| a.items.iter().find(|i| i.key == k).map(|i| i.value);
        assert_eq!(get("bagging_service_factor"), Some(0.75));
        assert_eq!(get("line_buster_service_factor"), Some(0.8));
        assert_eq!(get("group_service_factor"), Some(1.3));
    }
}
