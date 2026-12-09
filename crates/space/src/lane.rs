//! Service points: what kind of place each lane is, what people call it, and its optional settings.

use proto::Pt;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneKind {
    /// A checkout with a cashier: opened and closed by the floor team.
    #[default]
    Staffed,
    /// A self-checkout station: no cashier, always open, slower per customer.
    SelfCheckout,
    /// A self-service kiosk (ticketing, ordering, check-in): no staff, always open; a share of
    /// people need help (`LaneOpts::assist_share`).
    Kiosk,
    /// A registration desk (staffed).
    Registration,
    /// A ticket or pass check (staffed).
    TicketCheck,
    /// A clinic or reception desk (staffed); `LaneOpts::appointments` add booked arrivals.
    ClinicDesk,
    /// A food stall (staffed): order, then wait for pickup (`LaneOpts::pickup_s`).
    FoodStall,
}

impl LaneKind {
    /// Every kind, for listing in an editor.
    pub const ALL: [LaneKind; 7] = [
        LaneKind::Staffed,
        LaneKind::SelfCheckout,
        LaneKind::Kiosk,
        LaneKind::Registration,
        LaneKind::TicketCheck,
        LaneKind::ClinicDesk,
        LaneKind::FoodStall,
    ];

    /// People serve themselves here: always open, no cashier walks to it, one shared line.
    pub fn is_self_service(self) -> bool {
        matches!(self, LaneKind::SelfCheckout | LaneKind::Kiosk)
    }

    /// A member of staff opens and closes it (everything that is not self-service).
    pub fn is_staffed(self) -> bool {
        !self.is_self_service()
    }
}

/// What an owner calls this kind of place: "Checkout", "Self-checkout", "Kiosk", "Registration",
/// "Ticket check", "Counter", "Food stall". A lane's own `label` still wins.
pub fn owner_word(kind: LaneKind) -> &'static str {
    match kind {
        LaneKind::Staffed => "Checkout",
        LaneKind::SelfCheckout => "Self-checkout",
        LaneKind::Kiosk => "Kiosk",
        LaneKind::Registration => "Registration",
        LaneKind::TicketCheck => "Ticket check",
        LaneKind::ClinicDesk => "Counter",
        LaneKind::FoodStall => "Food stall",
    }
}

/// Optional settings of a lane; every field defaults to "off" so old plans load unchanged.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaneOpts {
    /// Kiosk: share of people (0 to 1) who need help.
    pub assist_share: f64,
    /// Kiosk: extra seconds a person who needs help takes when no helper is there.
    pub assist_extra_s: f64,
    /// Food stall: seconds a person waits for pickup after ordering.
    pub pickup_s: f64,
    /// Clinic desk: minutes from the start of the run at which a booked person arrives, on top of walk-ins.
    pub appointments: Vec<f64>,
}

impl LaneOpts {
    pub fn is_default(&self) -> bool {
        *self == LaneOpts::default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lane {
    pub id: String,
    /// Where the customer stands at the checkout.
    pub pos: Pt,
    #[serde(default)]
    pub kind: LaneKind,
    /// What people read, e.g. "Checkout 2"; when absent it is numbered by kind in plan order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "LaneOpts::is_default")]
    pub opts: LaneOpts,
}

impl Lane {
    pub fn new(id: &str, pos: Pt, kind: LaneKind, label: Option<&str>) -> Lane {
        Lane {
            id: id.to_string(),
            pos,
            kind,
            label: label.map(str::to_string),
            opts: LaneOpts::default(),
        }
    }
}

/// One checkout in display order (staffed first, then self-checkouts), with its owner-facing label.
#[derive(Clone, Debug)]
pub struct Checkout {
    pub id: String,
    pub label: String,
    pub kind: LaneKind,
    pub pos: Pt,
    pub opts: LaneOpts,
}

/// Opening hours of a space, as "HH:MM" on the simulated clock.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hours {
    pub open: String,
    /// Nobody new joins a line after this; `None` = the closing time.
    #[serde(default)]
    pub last_entry: Option<String>,
    pub close: String,
}

/// "HH:MM" (or "HH:MM:SS") as seconds since midnight.
pub fn parse_clock(s: &str) -> Option<f64> {
    let mut it = s.trim().split(':');
    let h: f64 = it.next()?.parse().ok()?;
    let m: f64 = it.next()?.parse().ok()?;
    let sec: f64 = it.next().map_or(Some(0.0), |x| x.parse().ok())?;
    ((0.0..48.0).contains(&h) && (0.0..60.0).contains(&m) && (0.0..60.0).contains(&sec))
        .then_some(h * 3600.0 + m * 60.0 + sec)
}

impl Hours {
    pub fn new(open: &str, last_entry: Option<&str>, close: &str) -> Hours {
        Hours {
            open: open.into(),
            last_entry: last_entry.map(str::to_string),
            close: close.into(),
        }
    }

    /// (open, last entry, close) in seconds since midnight; `None` when a time does not parse.
    pub fn secs(&self) -> Option<(f64, f64, f64)> {
        let (o, c) = (parse_clock(&self.open)?, parse_clock(&self.close)?);
        let l = match &self.last_entry {
            Some(l) => parse_clock(l)?,
            None => c,
        };
        Some((o, l.min(c), c))
    }
}
