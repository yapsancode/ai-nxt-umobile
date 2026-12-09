//! Where a plan starts (`From`) and the named situations it can run (`Situation`).

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    Live,
    Fresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Situation {
    AsNow,
    Normal,
    LunchRush,
    Weekend,
    SaleDay,
    BusGroup,
    StaffBreak,
}

impl Situation {
    pub fn label(self) -> &'static str {
        match self {
            Situation::AsNow => "Today's current demand",
            Situation::Normal => "Normal weekday",
            Situation::LunchRush => "Lunch rush",
            Situation::Weekend => "Weekend",
            Situation::SaleDay => "Sale day",
            Situation::BusGroup => "Tour group arrives",
            Situation::StaffBreak => "Cashier on break",
        }
    }

    /// Customers heading to the till per minute at minute `m`, before scaling.
    pub(super) fn checkout(self, m: f64, now: f64) -> f64 {
        match self {
            Situation::AsNow => now,
            Situation::Normal => 4.5,
            Situation::LunchRush | Situation::StaffBreak => {
                if m < 5.0 {
                    6.0
                } else if m < 20.0 {
                    12.0
                } else {
                    7.0
                }
            }
            Situation::Weekend => 9.0,
            Situation::SaleDay => {
                if (10.0..14.0).contains(&m) {
                    14.0
                } else {
                    11.0
                }
            }
            Situation::BusGroup => {
                if (8.0..10.0).contains(&m) {
                    25.0
                } else {
                    5.0
                }
            }
        }
    }

    pub(super) fn passers(self, now: f64) -> f64 {
        match self {
            Situation::AsNow => now,
            Situation::Normal => 15.0,
            Situation::LunchRush | Situation::StaffBreak => 20.0,
            Situation::Weekend => 24.0,
            Situation::SaleDay => 26.0,
            Situation::BusGroup => 18.0,
        }
    }
}
