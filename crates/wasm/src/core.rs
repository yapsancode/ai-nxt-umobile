//! Engine logic without wasm-bindgen types, so it also runs (and is tested) natively.

use proto::{WhatIf, WhatIfId};
use serde::Serialize;
use serde_json::Value;
use sim::{Controls, HistoryEvent, Link, Preset, ScenarioEvent, Sim, Snapshot};
use space::Space;

const HISTORY_CAP: usize = 500;
const TASK_ZONE: &str = "checkout_a";
/// The server floor steps every 100 ms of real time.
const TICK_S: f64 = 0.1;
/// Never catch up more than this much real time in one `step` (tab was in the background).
const MAX_CATCHUP_S: f64 = 2.0;
/// Horizon and seeds for the live what-if (same as the server).
const HORIZON_S: f64 = 600.0;
const SEEDS: [u64; 2] = [1, 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum TaskStatus {
    Sent,
    Acknowledged,
    Done,
    Declined,
}

#[derive(Clone, Debug, Serialize)]
struct Task {
    id: u32,
    #[serde(serialize_with = "ser_action")]
    action: WhatIfId,
    title: String,
    zone: String,
    status: TaskStatus,
    created: String,
    ack: Option<String>,
    done: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    route_check: Option<sim::TaskRouteCheck>,
}

fn ser_action<S: serde::Serializer>(a: &WhatIfId, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(a.id_str())
}

fn parse_action(s: &str) -> Option<WhatIfId> {
    let s = s.trim().to_lowercase();
    WhatIfId::EVERY
        .into_iter()
        .find(|id| id.id_str() == s || (s == "open_lane2" && *id == WhatIfId::OpenLane2))
}

#[derive(Serialize)]
struct LinkInfo {
    mode: Link,
    latency_ms: u32,
    frame_age_s: f64,
    dropped_pct: f64,
}

/// The dashboard `Frame` (see `crates/cloud/src/state.rs`). Local mode: no devices.
#[derive(Serialize)]
struct Frame {
    #[serde(flatten)]
    snap: Snapshot,
    scenario: bool,
    paused: bool,
    speed: f64,
    link: LinkInfo,
    tasks: Vec<Task>,
    devices: Vec<Value>,
}

/// One built-in site (the same shape as `GET /api/sites`).
#[derive(Serialize)]
struct SiteInfo {
    id: String,
    name: String,
    width_m: f64,
    depth_m: f64,
    tills: usize,
    self_checkouts: usize,
    active: bool,
}

fn site_info(sp: &Space, active: &str) -> SiteInfo {
    let (tills, self_checkouts) = sp.till_counts();
    SiteInfo {
        id: sp.id.clone(),
        name: sp.name.clone(),
        width_m: sp.width_m,
        depth_m: sp.depth_m,
        tills,
        self_checkouts,
        active: sp.id == active,
    }
}

pub struct Core {
    space: Space,
    sim: Sim,
    history: Vec<HistoryEvent>,
    tasks: Vec<Task>,
    next_task_id: u32,
    /// The frozen copy of the live floor that plans start from.
    snapshot: Option<Sim>,
    acc_s: f64,
}

impl Core {
    pub fn new(seed: u64) -> Core {
        let space = Space::demo_concourse();
        Core {
            sim: Sim::new(
                space.clone(),
                Controls {
                    seed,
                    ..Controls::for_space(&space)
                },
            ),
            space,
            history: Vec::new(),
            tasks: Vec::new(),
            next_task_id: 1,
            snapshot: None,
            acc_s: 0.0,
        }
    }

    pub fn sim(&self) -> &Sim {
        &self.sim
    }

    fn drain(&mut self) {
        let new = self.sim.take_history();
        for check in new.iter().filter_map(|event| event.task_check.as_ref()) {
            for task in &mut self.tasks {
                if check.task_ids.contains(&task.id) {
                    task.route_check = Some(check.clone());
                }
            }
        }
        self.history.extend(new);
        if self.history.len() > HISTORY_CAP {
            let extra = self.history.len() - HISTORY_CAP;
            self.history.drain(..extra);
        }
    }

    fn log(&mut self, kind: &str, text: String) {
        self.drain();
        self.history.push(HistoryEvent {
            clock: self.sim.clock(),
            t: self.sim.t(),
            kind: kind.into(),
            text,
            passage_los: None,
            entrance_los: None,
            task_check: None,
        });
        if self.history.len() > HISTORY_CAP {
            self.history.remove(0);
        }
    }

    pub fn advance(&mut self, steps: usize) {
        for _ in 0..steps {
            self.sim.step(sim::DT);
        }
        self.drain();
    }

    pub fn step(&mut self, dt_s: f64) {
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        self.acc_s = (self.acc_s + dt_s).min(MAX_CATCHUP_S);
        while self.acc_s >= TICK_S {
            self.acc_s -= TICK_S;
            let c = self.sim.controls();
            if !c.paused {
                let steps = (c.speed.round() as usize).max(1);
                self.advance(steps);
            }
        }
    }

    /// Same as `GET /api/sites`.
    pub fn sites_json(&self) -> Result<String, String> {
        let sites: Vec<SiteInfo> = Space::SITE_IDS
            .iter()
            .filter_map(|id| Space::by_id(id))
            .map(|sp| site_info(&sp, &self.space.id))
            .collect();
        to_json(&sites)
    }

    /// Same as `POST /api/site`: reset the floor to another site (history, tasks and the frozen
    /// plan copy go; the seed and speed stay). Returns the site.
    pub fn set_site(&mut self, id: &str) -> Result<String, String> {
        let space =
            Space::by_id(id.trim()).ok_or_else(|| format!("unknown site (one of: {})", Space::SITE_IDS.join(", ")))?;
        let old = self.sim.controls();
        let c = Controls {
            seed: old.seed,
            speed: old.speed,
            link: old.link,
            ..Controls::for_space(&space)
        };
        let name = space.name.clone();
        self.sim = Sim::new(space.clone(), c);
        let _ = self.sim.take_history();
        self.history.clear();
        self.tasks.clear();
        self.snapshot = None;
        self.acc_s = 0.0;
        self.space = space;
        self.log("scenario", format!("Site set to {name}"));
        to_json(&site_info(&self.space, &self.space.id))
    }

    pub fn space_json(&self) -> Result<String, String> {
        to_json(&self.space)
    }

    pub fn frame_json(&self) -> Result<String, String> {
        let c = self.sim.controls();
        let frame = Frame {
            snap: self.sim.snapshot(),
            scenario: true,
            paused: c.paused,
            speed: c.speed,
            link: LinkInfo {
                mode: c.link,
                latency_ms: 0,
                frame_age_s: 0.0,
                dropped_pct: 0.0,
            },
            tasks: self.tasks.clone(),
            devices: Vec::new(),
        };
        to_json(&frame)
    }

    pub fn scenario_json(&self) -> Result<String, String> {
        to_json(self.sim.controls())
    }

    pub fn set_scenario(&mut self, json: &str) -> Result<String, String> {
        let body: Value = serde_json::from_str(json).map_err(|e| format!("bad json: {e}"))?;
        let obj = body.as_object().ok_or("expected a JSON object")?;
        let preset = match obj.get("preset").filter(|v| !v.is_null()) {
            Some(v) => {
                Some(serde_json::from_value::<Preset>(v.clone()).map_err(|_| "unknown preset (observe|spot|respond)")?)
            }
            None => None,
        };
        let event = match obj.get("event").filter(|v| !v.is_null()) {
            Some(v) => Some(
                serde_json::from_value::<ScenarioEvent>(v.clone())
                    .map_err(|_| "unknown event (rush|stationary_group|camera_drop|staff_break)")?,
            ),
            None => None,
        };
        let reset = obj.get("reset").and_then(Value::as_bool).unwrap_or(false);

        let mut merged = serde_json::to_value(self.sim.controls()).map_err(|e| e.to_string())?;
        for (k, v) in obj {
            if let Some(slot) = merged.get_mut(k.as_str()) {
                *slot = v.clone();
            }
        }
        let merged: Controls = serde_json::from_value(merged).map_err(|e| format!("invalid controls: {e}"))?;
        if !(0.1..=20.0).contains(&merged.speed) {
            return Err("speed must be between 0.1 and 20".into());
        }
        if [
            merged.checkout_per_min,
            merged.passers_per_min,
            merged.service_s,
            merged.walk_speed,
        ]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err("rates, service_s and walk_speed must be non-negative numbers".into());
        }
        if merged.service_s <= 0.0 || merged.walk_speed <= 0.0 {
            return Err("service_s and walk_speed must be above 0".into());
        }
        let max_tills = self.sim.max_tills();
        if merged.tills < 1 || merged.tills > max_tills {
            return Err(format!("tills must be between 1 and {max_tills} for this site"));
        }

        if reset {
            self.sim.reset();
            // a reset starts a new story: drop the old history (and the sim's own start-up note)
            let _ = self.sim.take_history();
            self.history.clear();
            self.tasks.clear();
            self.log("scenario", "Scenario reset".into());
        }
        if &merged != self.sim.controls() {
            self.sim.set_controls(merged);
        }
        if let Some(p) = preset {
            self.sim.apply_preset(p);
        }
        if let Some(e) = event {
            self.sim.trigger(e);
        }
        self.drain();
        self.scenario_json()
    }

    pub fn whatif_json(&self) -> Result<String, String> {
        let w = sim::whatif(&self.sim, HORIZON_S, &SEEDS);
        to_json(&whatif_value(&w))
    }

    pub fn plan(&mut self, req_json: &str) -> Result<String, String> {
        let body: Value = serde_json::from_str(req_json).map_err(|e| format!("bad plan request: {e}"))?;
        let recopy = body.get("recopy").and_then(Value::as_bool).unwrap_or(false);
        let req: sim::plan::PlanRequest = serde_json::from_value(body).map_err(|e| format!("bad plan request: {e}"))?;
        if !(5.0..=30.0).contains(&req.minutes) {
            return Err("minutes must be between 5 and 30".into());
        }
        let max_tills = self.space.till_counts().0 as u32;
        if req.lanes < 1 || req.lanes > max_tills {
            return Err(format!("lanes must be between 1 and {max_tills} for this site"));
        }
        if self.snapshot.is_none() || recopy {
            self.snapshot = Some(self.sim.clone());
        }
        let live = self.snapshot.clone().ok_or("no snapshot")?;
        let copied_at = live.clock();
        let r = sim::plan::plan(&self.space, Some(&live), &req);
        // action ids on the wire use the contract spelling
        let mut v = serde_json::to_value(&r).map_err(|e| e.to_string())?;
        v["baseline"]["action"] = Value::from(r.baseline.action.id_str());
        v["suggested"]["action"] = Value::from(r.suggested.action.id_str());
        if let Some(others) = v.get_mut("others").and_then(Value::as_array_mut) {
            for (o, src) in others.iter_mut().zip(&r.others) {
                o["action"] = Value::from(src.action.id_str());
            }
        }
        v["copied_at"] = Value::from(copied_at);
        to_json(&v)
    }

    pub fn dispatch(&mut self, action: &str) -> Result<String, String> {
        let action =
            parse_action(action).ok_or("unknown action (do_nothing|open_lane_2|fold_line|reroute|single_line)")?;
        let task = Task {
            id: self.next_task_id,
            action,
            title: action.task_title().to_string(),
            zone: TASK_ZONE.to_string(),
            status: TaskStatus::Sent,
            created: self.sim.clock(),
            ack: None,
            done: None,
            route_check: None,
        };
        self.next_task_id += 1;
        self.tasks.push(task.clone());
        self.log("dispatch", format!("Sent to floor team: {}", task.title));
        to_json(&task)
    }

    pub fn task_act(&mut self, id: u32, act: &str) -> Result<String, String> {
        use TaskStatus::*;
        let next = match act {
            "ack" => Acknowledged,
            "done" => Done,
            "decline" => Declined,
            _ => return Err("unknown task action (ack|done|decline)".into()),
        };
        let clock = self.sim.clock();
        let task = self
            .tasks
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("no task {id}"))?;
        let allowed = match next {
            Acknowledged => task.status == Sent,
            Done | Declined => matches!(task.status, Sent | Acknowledged),
            Sent => false,
        };
        if !allowed {
            return Err(format!("task {id} is already {:?}", task.status).to_lowercase());
        }
        task.status = next;
        match next {
            Acknowledged => task.ack = Some(clock),
            Done => task.done = Some(clock),
            _ => {}
        }
        let task = task.clone();
        let (kind, text) = match next {
            Acknowledged => ("ack", format!("Floor team acknowledged: {}", task.title)),
            Done => ("done", format!("Floor team done: {}", task.title)),
            _ => ("check", format!("Floor team declined: {}", task.title)),
        };
        self.log(kind, text);
        if next == Done {
            // The floor changes now; the sim logs the passage and entrance checks itself.
            self.sim.apply_task(task.id, task.action);
            self.drain();
        }
        to_json(&task)
    }

    pub fn tasks_json(&self) -> Result<String, String> {
        to_json(&self.tasks)
    }

    pub fn history_json(&mut self) -> Result<String, String> {
        self.drain();
        to_json(&self.history)
    }
}

fn to_json<T: Serialize + ?Sized>(v: &T) -> Result<String, String> {
    serde_json::to_string(v).map_err(|e| e.to_string())
}

/// The what-if as contract JSON (option ids rewritten to `id_str`), as `cloud::ids::whatif_json`.
fn whatif_value(w: &WhatIf) -> Value {
    let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
    if let Some(opts) = v.get_mut("options").and_then(Value::as_array_mut) {
        for (o, src) in opts.iter_mut().zip(&w.options) {
            o["id"] = Value::from(src.id.id_str());
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn space_matches_the_server_space() {
        let c = Core::new(42);
        let want = serde_json::to_value(Space::demo_concourse()).unwrap();
        assert_eq!(v(&c.space_json().unwrap()), want);
    }

    #[test]
    fn step_matches_the_sim_and_honours_speed_and_pause() {
        let mut c = Core::new(7);
        let mut direct = Sim::new(
            Space::demo_concourse(),
            Controls {
                seed: 7,
                ..Controls::default()
            },
        );
        for _ in 0..10 {
            c.step(0.1);
        }
        for _ in 0..10 {
            direct.step(sim::DT);
        }
        assert_eq!(c.sim().t(), direct.t());
        assert_eq!(c.sim().queue_len(), direct.queue_len());
        c.set_scenario(r#"{"paused":true}"#).unwrap();
        let t = c.sim().t();
        c.step(1.0);
        assert_eq!(c.sim().t(), t, "paused");
        c.set_scenario(r#"{"paused":false,"speed":5}"#).unwrap();
        c.step(0.1);
        assert!((c.sim().t() - t - 0.5).abs() < 1e-9, "speed 5 = 5 steps per tick");
    }

    #[test]
    fn frame_has_the_contract_fields() {
        let mut c = Core::new(42);
        c.step(0.5);
        let f = v(&c.frame_json().unwrap());
        for k in [
            "t",
            "clock",
            "scenario",
            "paused",
            "speed",
            "people",
            "lanes_open",
            "barrier",
            "reroute",
            "records",
            "passage",
            "entrance",
            "alert",
            "forecast",
            "queue",
            "link",
            "trend",
            "heat",
            "tasks",
            "devices",
        ] {
            assert!(f.get(k).is_some(), "missing {k}");
        }
        assert_eq!(f["link"]["mode"], "5g");
        assert_eq!(f["scenario"], true);
    }

    #[test]
    fn scenario_errors_match_the_server() {
        let mut c = Core::new(42);
        assert_eq!(
            c.set_scenario(r#"{"preset":"nope"}"#).unwrap_err(),
            "unknown preset (observe|spot|respond)"
        );
        assert!(c.set_scenario(r#"{"speed":99}"#).is_err());
        let s = v(&c.set_scenario(r#"{"preset":"spot"}"#).unwrap());
        assert_eq!(s["checkout_per_min"], 12.0);
        let s = v(&c.set_scenario(r#"{"link":"wifi","speed":5}"#).unwrap());
        assert_eq!(s["link"], "wifi");
        assert_eq!(s["checkout_per_min"], 12.0, "untouched fields persist");
    }

    #[test]
    fn dispatch_ack_done_applies_the_action() {
        let mut c = Core::new(42);
        let t = v(&c.dispatch("open_lane_2").unwrap());
        assert_eq!(t["status"], "sent");
        assert_eq!(t["action"], "open_lane_2");
        assert_eq!(t["zone"], "checkout_a");
        let id = t["id"].as_u64().unwrap() as u32;
        assert_eq!(v(&c.task_act(id, "ack").unwrap())["status"], "acknowledged");
        assert!(!c.sim().controls().lane2);
        assert_eq!(v(&c.task_act(id, "done").unwrap())["status"], "done");
        assert!(c.sim().controls().lane2, "done applies the action");
        assert!(c.task_act(id, "decline").is_err());
        assert!(c.task_act(999, "ack").is_err());
        assert_eq!(v(&c.frame_json().unwrap())["tasks"][0]["status"], "done");
    }

    #[test]
    fn completed_till_task_waits_for_opening_and_keeps_its_first_check() {
        let mut c = Core::new(42);
        c.advance(5);
        c.set_scenario(r#"{"paused":true}"#).unwrap();
        let t = v(&c.dispatch("open_lane_2").unwrap());
        let id = t["id"].as_u64().unwrap() as u32;
        let done = v(&c.task_act(id, "done").unwrap());
        assert_eq!(done["done"], "12:00:00");
        c.step(1.0);
        let frame = v(&c.frame_json().unwrap());
        assert_eq!(frame["records"][0]["frame_ts"], "12:00:00.5");
        assert!(frame["tasks"][0].get("route_check").is_none());

        c.set_scenario(r#"{"paused":false}"#).unwrap();
        c.advance(600);
        assert!(
            v(&c.tasks_json().unwrap())[0].get("route_check").is_none(),
            "time runs from the till opening"
        );
        c.advance(400);
        let check = v(&c.tasks_json().unwrap())[0]["route_check"].clone();
        assert_eq!(check["task_ids"], serde_json::json!([id]));
        assert!(check["passage"]["density"].is_number() && check["entrance"]["density"].is_number());
        c.set_scenario(r#"{"event":"rush"}"#).unwrap();
        c.advance(2000);
        assert_eq!(v(&c.frame_json().unwrap())["tasks"][0]["route_check"], check);
    }

    #[test]
    fn whatif_uses_contract_ids() {
        let c = Core::new(42);
        let w = v(&c.whatif_json().unwrap());
        let ids: Vec<&str> = w["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["do_nothing", "open_lane_2", "fold_line", "reroute"]);
    }

    #[test]
    fn plan_freezes_a_copy_until_recopy() {
        let mut c = Core::new(42);
        c.set_scenario(r#"{"preset":"spot"}"#).unwrap();
        c.advance(1200); // 120 s
        let req = r#"{"from":"live","situation":"as_now","crowd_pct":0,"lanes":1,"minutes":15,"action":"open_lane_2"}"#;
        let a = v(&c.plan(req).unwrap());
        let at = a["copied_at"].as_str().unwrap().to_string();
        assert_eq!(a["suggested"]["action"], "open_lane_2");
        assert_eq!(a["baseline"]["action"], "do_nothing");
        c.advance(300);
        let b = v(&c.plan(req).unwrap());
        assert_eq!(b["copied_at"], at.as_str(), "frozen copy reused");
        assert_eq!(a["verdict"], b["verdict"], "same copy, same answer");
        let req2 = req.replace("}", r#","recopy":true}"#);
        let d = v(&c.plan(&req2).unwrap());
        assert_ne!(d["copied_at"], at.as_str(), "recopy takes a fresh copy");
        assert!(c.plan(&req.replace("15", "2")).is_err(), "minutes out of range");
    }
    #[test]
    fn sites_and_set_site_mirror_the_server() {
        let mut c = Core::new(42);
        let v0 = v(&c.sites_json().unwrap());
        assert_eq!(v0[0]["id"], "demo-concourse");
        assert_eq!(v0[0]["active"], true);
        assert_eq!(v0[1]["tills"], 6);
        c.dispatch("open_lane_2").unwrap();
        c.advance(50);
        let site = v(&c.set_site("mall-supermarket").unwrap());
        assert_eq!(
            (site["id"].clone(), site["active"].clone()),
            ("mall-supermarket".into(), true.into())
        );
        assert_eq!(v(&c.sites_json().unwrap())[1]["active"], true);
        let want = serde_json::to_value(Space::demo_supermarket()).unwrap();
        assert_eq!(v(&c.space_json().unwrap()), want);
        assert_eq!(c.sim().t(), 0.0, "restarted");
        assert!(v(&c.tasks_json().unwrap()).as_array().unwrap().is_empty());
        let f = v(&c.frame_json().unwrap());
        assert_eq!(f["site_id"], "mall-supermarket");
        assert_eq!(f["lanes"].as_array().unwrap().len(), 10);
        assert_eq!(f["lanes_open"], 3);
        assert_eq!(f["lanes"][0]["kind"], "staffed");
        assert_eq!(f["lanes"][9]["kind"], "self_checkout");
        // a preset and a till count work, and the plan checks lanes against the site
        let s = v(&c.set_scenario(r#"{"preset":"spot"}"#).unwrap());
        assert_eq!(
            (s["tills"].clone(), s["checkout_per_min"].clone()),
            (3.into(), 13.0.into())
        );
        let s = v(&c.set_scenario(r#"{"tills":5}"#).unwrap());
        assert_eq!((s["tills"].clone(), s["lane2"].clone()), (5.into(), true.into()));
        assert!(c.set_scenario(r#"{"tills":7}"#).is_err());
        let req = |lanes: u32| format!(r#"{{"from":"fresh","situation":"normal","lanes":{lanes},"minutes":5}}"#);
        assert!(c.plan(&req(7)).unwrap_err().contains("between 1 and 6"));
        assert!(c.plan(&req(3)).is_ok());
        assert!(c.set_site("nowhere").is_err());
        c.set_site("demo-concourse").unwrap();
        assert!(c.plan(&req(3)).unwrap_err().contains("between 1 and 2"));
        assert_eq!(
            v(&c.space_json().unwrap()),
            serde_json::to_value(Space::demo_concourse()).unwrap()
        );
    }
}
