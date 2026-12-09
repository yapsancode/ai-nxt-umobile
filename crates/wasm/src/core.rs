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
    custom: bool,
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
        custom: !Space::is_builtin(&sp.id),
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
        // the built-in templates first, then the plans saved from the editor
        let sites: Vec<SiteInfo> = Space::SITE_IDS
            .iter()
            .map(|id| id.to_string())
            .chain(space::custom_ids())
            .filter_map(|id| Space::by_id(&id))
            .map(|sp| site_info(&sp, &self.space.id))
            .collect();
        to_json(&sites)
    }

    /// Same as `GET /api/sites/{id}/space`: any site's floor plan.
    pub fn site_space_json(&self, id: &str) -> Result<String, String> {
        let sp = Space::by_id(id.trim()).ok_or_else(|| format!("There is no floor plan \"{id}\"."))?;
        to_json(&sp)
    }

    /// Same as `POST /api/spaces/check`: validate a floor plan, nothing saved.
    pub fn check_space_json(&self, json: &str) -> Result<String, String> {
        let sp: Space =
            serde_json::from_str(json).map_err(|e| format!("That is not a floor plan Flowline can read ({e})."))?;
        to_json(&sim::check_space(&sp))
    }

    /// Same as `POST /api/spaces`: save a custom floor plan in memory (the browser keeps its own
    /// copy). A new `custom-<n>` id for an empty or built-in id; an existing custom id is updated;
    /// a `custom-<n>` id this engine has not seen yet is kept (the browser restoring its plans).
    pub fn save_space_json(&mut self, json: &str) -> Result<String, String> {
        let mut sp: Space =
            serde_json::from_str(json).map_err(|e| format!("That is not a floor plan Flowline can read ({e})."))?;
        let check = sim::check_space(&sp);
        if let Some(first) = check.errors.first().filter(|_| !check.ok) {
            return Err(first.clone());
        }
        if sp.name.trim().is_empty() {
            sp.name = "My floor plan".into();
        }
        let saved = space::save_custom(sp);
        if self.space.id == saved.id {
            self.set_site(&saved.id)?;
        }
        to_json(&site_info(&saved, &self.space.id))
    }

    /// Same as `DELETE /api/spaces/{id}`: custom plans only, never the live one.
    pub fn delete_space_json(&mut self, id: &str) -> Result<String, String> {
        if Space::is_builtin(id) {
            return Err("The built-in floor plans are templates and cannot be deleted.".into());
        }
        if space::custom_space(id).is_none() {
            return Err(format!("There is no floor plan \"{id}\"."));
        }
        if self.space.id == id {
            return Err(
                "This floor plan is on the live floor. Switch to another floor plan first, then delete it.".into(),
            );
        }
        space::delete_custom(id);
        Ok("{\"ok\":true}".into())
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
        to_json(&sim::api::scenario_json(&self.sim))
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

        let merged = sim::api::merged_controls(&self.sim, obj)?;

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
        let peek = body.get("peek").and_then(Value::as_bool).unwrap_or(false);
        let req: sim::plan::PlanRequest = serde_json::from_value(body).map_err(|e| format!("bad plan request: {e}"))?;
        if !(5.0..=30.0).contains(&req.minutes) {
            return Err("minutes must be between 5 and 30".into());
        }
        let max_tills = self.space.till_counts().0 as u32;
        if !req.is_panel() && (req.lanes < 1 || req.lanes > max_tills) {
            return Err(format!("lanes must be between 1 and {max_tills} for this site"));
        }
        // `peek`: a one-off look at the live floor (the Live graph); the frozen copy is left alone
        let live = if peek {
            self.sim.clone()
        } else {
            if self.snapshot.is_none() || recopy {
                self.snapshot = Some(self.sim.clone());
            }
            self.snapshot.clone().ok_or("no snapshot")?
        };
        let copied_at = live.clock();
        let r = sim::plan::try_plan(&self.space, Some(&live), &req)?;
        // action ids on the wire use the contract spelling
        let mut v = sim::api::plan_json(&r)?;
        v["copied_at"] = Value::from(copied_at);
        to_json(&v)
    }

    pub fn dispatch(&mut self, action: &str) -> Result<String, String> {
        let action =
            parse_action(action).ok_or("unknown action (do_nothing|open_lane_2|fold_line|reroute|single_line)")?;
        let task = Task {
            id: self.next_task_id,
            action,
            title: self.sim.layout.reword(action.task_title()),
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
        v(&c.task_act(id, "done").unwrap());
        assert!(v(&c.tasks_json().unwrap())[0].get("route_check").is_none());
        c.set_scenario(r#"{"paused":false}"#).unwrap();
        c.advance(1000);
        let check = v(&c.tasks_json().unwrap())[0]["route_check"].clone();
        assert_eq!(check["task_ids"], serde_json::json!([id]));
        assert!(check["passage"]["density"].is_number() && check["entrance"]["density"].is_number());
        c.set_scenario(r#"{"event":"rush"}"#).unwrap();
        c.advance(2000);
        assert_eq!(v(&c.tasks_json().unwrap())[0]["route_check"], check);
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
    fn two_situations_share_one_copy_and_differ_only_in_settings() {
        let mut c = Core::new(42);
        let side = |n: u32, recopy: bool| {
            format!(
                r#"{{"from":"live","minutes":5,"customers_per_min":{n},"seed":42,"checkouts":[],"line":"normal","recopy":{recopy}}}"#
            )
        };
        let a = v(&c.plan(&side(6, true)).unwrap());
        c.advance(600);
        let b = v(&c.plan(&side(24, false)).unwrap());
        let a2 = v(&c.plan(&side(6, false)).unwrap());
        assert_eq!(a["copied_at"], b["copied_at"], "no retake between the two runs");
        assert_ne!(
            a["suggested"]["summary"], b["suggested"]["summary"],
            "different customers, different summaries"
        );
        assert_eq!(
            a["suggested"]["summary"], a2["suggested"]["summary"],
            "same settings, same seed, same summary"
        );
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

    #[test]
    fn custom_floor_plans_live_in_memory_and_are_listed_after_the_built_ins() {
        let mut c = Core::new(42);
        let plan = v(&c.site_space_json("mall-supermarket").unwrap());
        assert_eq!(plan["service_points"][0]["lanes"][6]["label"], "Self-checkout 1");
        assert!(c.site_space_json("nope").is_err());
        let ok = v(&c.check_space_json(&plan.to_string()).unwrap());
        assert_eq!(
            (ok["ok"].clone(), ok["checkouts"].clone(), ok["lines"].clone()),
            (true.into(), 6.into(), 7.into())
        );
        let mut bad = plan.clone();
        bad["zones"].as_array_mut().unwrap().retain(|z| z["kind"] != "queue");
        let no = v(&c.check_space_json(&bad.to_string()).unwrap());
        assert_eq!(no["ok"], false);
        assert!(no["errors"][0].as_str().unwrap().starts_with("Add a queue area"));
        assert!(c.check_space_json("nonsense").unwrap_err().contains("not a floor plan"));
        assert!(
            c.save_space_json(&bad.to_string())
                .unwrap_err()
                .starts_with("Add a queue area")
        );
        // a built-in id gets a new custom id; the browser's own custom id is kept when it restores it
        let mut mine = plan.clone();
        mine["name"] = "Wasm market".into();
        let info = v(&c.save_space_json(&mine.to_string()).unwrap());
        let id = info["id"].as_str().unwrap().to_string();
        assert!(id.starts_with("custom-"), "{id}");
        assert_eq!(
            (info["custom"].clone(), info["active"].clone()),
            (true.into(), false.into())
        );
        let sites = v(&c.sites_json().unwrap());
        let ids: Vec<&str> = sites
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(&ids[..2], ["demo-concourse", "mall-supermarket"]);
        assert!(ids.contains(&id.as_str()));
        mine["id"] = "custom-7654".into();
        let restored = v(&c.save_space_json(&mine.to_string()).unwrap());
        assert_eq!(restored["id"], "custom-7654");
        // run the live floor on it, then edit it in place
        c.set_site(&id).unwrap();
        c.advance(100);
        assert_eq!(
            v(&c.scenario_json().unwrap())["checkouts"].as_array().unwrap().len(),
            10
        );
        mine["id"] = id.clone().into();
        mine["name"] = "Wasm market v2".into();
        c.save_space_json(&mine.to_string()).unwrap();
        assert_eq!(v(&c.space_json().unwrap())["name"], "Wasm market v2");
        assert_eq!(c.sim().t(), 0.0, "the live floor restarted on the new version");
        // delete: never the live plan or a built-in
        assert!(c.delete_space_json(&id).unwrap_err().contains("live floor"));
        assert!(c.delete_space_json("demo-concourse").unwrap_err().contains("templates"));
        assert!(c.delete_space_json("custom-424242").is_err());
        c.set_site("demo-concourse").unwrap();
        assert_eq!(v(&c.delete_space_json(&id).unwrap())["ok"], true);
        assert_eq!(v(&c.delete_space_json("custom-7654").unwrap())["ok"], true);
        assert!(c.site_space_json(&id).is_err());
    }

    #[test]
    fn checkouts_lines_and_panel_plans_work_in_the_browser_engine() {
        let mut c = Core::new(42);
        let s = v(&c.scenario_json().unwrap());
        assert_eq!(s["checkouts"].as_array().unwrap().len(), 2);
        let s = v(&c
            .set_scenario(r#"{"checkouts":[{"id":"A2","open":true,"service_s":12}],"line":"folded"}"#)
            .unwrap());
        assert_eq!(
            (
                s["tills"].clone(),
                s["barrier"].clone(),
                s["checkouts"][1]["service_s"].clone()
            ),
            (2.into(), "folded".into(), 12.0.into())
        );
        assert!(
            c.set_scenario(r#"{"line":"shared"}"#)
                .unwrap_err()
                .contains("3 or more checkouts")
        );
        assert!(
            c.set_scenario(r#"{"checkouts":[{"id":"X"}]}"#)
                .unwrap_err()
                .contains("no checkout with id")
        );
        let f = v(&c.frame_json().unwrap());
        assert_eq!(
            (f["lanes"][1]["label"].clone(), f["lanes"][1]["service_s"].clone()),
            ("Checkout 2".into(), 12.0.into())
        );
        let p = v(&c
            .plan(r#"{"from":"fresh","minutes":5,"customers_per_min":8,"checkouts":[{"id":"A2","open":true}],"line":"folded"}"#)
            .unwrap());
        assert_eq!(p["suggested"]["label"], "Open Checkout 2 at 12:00 · fold the line");
        assert_eq!(p["start"]["checkouts"].as_array().unwrap().len(), 2);
        assert_eq!(p["suggested"]["action"], "open_lane_2");
        assert!(
            c.plan(r#"{"from":"fresh","minutes":5,"checkouts":[{"id":"Q","open":true}]}"#)
                .is_err()
        );
    }
}
