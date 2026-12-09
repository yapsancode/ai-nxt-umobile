//! Public data types of the simulated floor: controls, presets, events and the snapshot.

use super::behaviour::Behaviour;
use crate::layout::{Barrier, SimLayout};
use proto::{Alert, Forecast, Grade, Los, Person, ZoneRecord};
use serde::{Deserialize, Serialize};
use space::{LaneKind, Space};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    #[serde(rename = "5g")]
    FiveG,
    #[serde(rename = "wifi")]
    Wifi,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Controls {
    pub checkout_per_min: f64,
    pub passers_per_min: f64,
    pub service_s: f64,
    pub walk_speed: f64,
    pub lane2: bool,
    /// Staffed checkouts the supervisor wants open (1 to the site's staffed checkouts); `lane2` mirrors
    /// `tills >= 2`. It is the count of `staffed_open`; changing only the count opens the lowest-numbered
    /// closed checkouts (or closes the highest-numbered open ones).
    pub tills: u32,
    /// Which staffed checkouts are open, in staffed order. Empty = the first `tills` of them.
    #[serde(default)]
    pub staffed_open: Vec<bool>,
    /// Seconds per customer at each checkout (staffed first, then self-checkouts); `None` = the
    /// default for its kind (`service_s`, times the self-checkout factor).
    #[serde(default)]
    pub service_each: Vec<Option<f64>>,
    pub barrier: Barrier,
    pub reroute: bool,
    /// One shared snake line feeding every open staffed checkout (sites that offer it).
    pub single_line: bool,
    pub link: Link,
    pub speed: f64,
    pub paused: bool,
    pub seed: u64,
    /// How people behave (patience, parties, baskets ...). The default changes nothing.
    #[serde(default)]
    pub behaviour: Behaviour,
    /// Opening hours for this run (else the space's own, else none).
    #[serde(default)]
    pub hours: Option<space::Hours>,
    /// Helpers on the floor (staff who help people at kiosks).
    #[serde(default)]
    pub helpers: u32,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            checkout_per_min: 6.0,
            passers_per_min: 18.0,
            service_s: 10.0,
            walk_speed: 1.3,
            lane2: false,
            tills: 1,
            staffed_open: vec![],
            service_each: vec![],
            barrier: Barrier::Straight,
            reroute: false,
            single_line: false,
            link: Link::FiveG,
            speed: 1.0,
            paused: false,
            seed: 42,
            behaviour: Behaviour::default(),
            hours: None,
            helpers: 0,
        }
    }
}

impl Controls {
    /// The site's own starting rates and staffing (the concourse's are `Controls::default()`).
    pub fn for_space(space: &Space) -> Controls {
        let d = SimLayout::for_space(space).defaults;
        Controls {
            checkout_per_min: d.checkout_per_min,
            passers_per_min: d.passers_per_min,
            service_s: d.service_s,
            tills: d.tills,
            lane2: d.tills >= 2,
            // new plans have no barriers unless they draw some; the demo sites keep theirs
            barrier: if Space::is_builtin(&space.id) || space.has_barriers() {
                Barrier::Straight
            } else {
                Barrier::None
            },
            ..Controls::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Observe,
    Spot,
    Respond,
}

impl Preset {
    pub fn parse(s: &str) -> Option<Preset> {
        match s {
            "observe" | "observe-flow" | "1" => Some(Preset::Observe),
            "spot" | "spot-a-queue" | "2" => Some(Preset::Spot),
            "respond" | "3" => Some(Preset::Respond),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioEvent {
    Rush,
    StationaryGroup,
    CameraDrop,
    StaffBreak,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEvent {
    pub clock: String,
    pub t: f64,
    pub kind: String,
    pub text: String,
    pub passage_los: Option<Los>,
    pub entrance_los: Option<Los>,
    /// The one-minute check that belongs to completed floor tasks (see `Sim::apply_task`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_check: Option<TaskRouteCheck>,
}

/// What the walkway and the entrance looked like when the check after a task ran. A zone whose
/// camera was down at that moment is `None` (no reading), never a number.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskRouteCheck {
    pub task_ids: Vec<u32>,
    pub checked_at: String,
    pub passage: Option<Grade>,
    pub entrance: Option<Grade>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueueInfo {
    pub length: u32,
    pub est_wait_s: f64,
    pub abandoned: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrendPoint {
    pub clock: String,
    pub queue: u32,
    pub passage_density: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Heat {
    pub cell_m: f64,
    pub cols: usize,
    pub rows: usize,
    pub values: Vec<f64>,
}

/// One checkout as the dashboard shows it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaneInfo {
    pub id: String,
    /// "Checkout 2", "Self-checkout 1".
    pub label: String,
    pub kind: LaneKind,
    /// Staffed and wanted open (self-checkouts are always open).
    pub open: bool,
    /// Open and not on a break.
    pub serving: bool,
    /// A customer is at the checkout right now.
    pub busy: bool,
    /// People in the line this checkout draws from (self-checkouts share one line).
    pub queue: u32,
    /// Average seconds per customer here.
    pub service_s: f64,
    /// How busy it was over about the last 5 minutes it was open, 0-100 (0 when closed).
    #[serde(default)]
    pub busy_pct: f64,
}

/// One checkout as the owner controls it (contract `CheckoutState`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckoutState {
    pub id: String,
    pub label: String,
    pub kind: LaneKind,
    /// Wanted open; self-checkouts are always open.
    pub open: bool,
    pub service_s: f64,
}

/// A change to one checkout by id (contract `CheckoutPatch`): fields left out stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CheckoutPatch {
    pub id: String,
    #[serde(default)]
    pub open: Option<bool>,
    #[serde(default)]
    pub service_s: Option<f64>,
}

/// How the line is laid out (contract `LineMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineMode {
    Normal,
    Folded,
    IntoAisle,
    Shared,
}

impl LineMode {
    pub fn label(self) -> &'static str {
        match self {
            LineMode::Normal => "normal line",
            LineMode::Folded => "fold the line",
            LineMode::IntoAisle => "send the line into the aisle",
            LineMode::Shared => "one shared line",
        }
    }
}

/// Everything in the dashboard `Frame` that comes from the floor itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub site_id: String,
    pub t: f64,
    pub clock: String,
    pub people: Vec<Person>,
    /// Staffed tills open and serving.
    pub lanes_open: u32,
    /// Every till (staffed first, then self-checkouts).
    pub lanes: Vec<LaneInfo>,
    pub barrier: Barrier,
    pub reroute: bool,
    pub records: Vec<ZoneRecord>,
    pub passage: Grade,
    pub entrance: Grade,
    pub alert: Alert,
    pub forecast: Forecast,
    pub queue: QueueInfo,
    pub trend: Vec<TrendPoint>,
    pub heat: Heat,
    /// Quiet time: a checkout that could close (absent when there is none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staffing: Option<super::StaffingAdvice>,
}
