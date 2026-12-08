//! Flowline's simulator in the browser. `Engine` mirrors the server's REST/SSE endpoints
//! (`/api/space`, `/api/sites`, `/api/site`, stream frames, `/api/scenario`, `/api/whatif`, `/api/plan`, `/api/dispatch`,
//! `/api/tasks/{id}/{act}`, `/api/history`) and returns the same JSON, as strings.
//!
//! Duplication note: the server's `Frame`, `Task`, scenario merge and plan post-processing live in
//! `crates/cloud` (which also pulls in tokio/axum), so the small pure parts are repeated in
//! `core.rs`. Keep them in step with `crates/cloud/src/{state,routes,ids}.rs`.

mod core;

use wasm_bindgen::prelude::*;

pub use core::Core;

fn js(e: String) -> JsError {
    JsError::new(&e)
}

/// The in-browser floor: one simulated space, its frozen plan copy, tasks and history.
#[wasm_bindgen]
pub struct Engine {
    core: Core,
}

#[wasm_bindgen]
impl Engine {
    /// A new demo concourse with default controls and the given seed (the server starts at 42).
    #[wasm_bindgen(constructor)]
    pub fn new(seed: u32) -> Engine {
        Engine {
            core: Core::new(u64::from(seed)),
        }
    }

    /// Same JSON as `GET /api/sites`: the built-in sites and which one is active.
    pub fn sites(&self) -> Result<String, JsError> {
        self.core.sites_json().map_err(js)
    }

    /// Same as `POST /api/site`: switch to another built-in site (resets the floor, tasks, history
    /// and the plan copy). Returns the site; throws on an unknown id.
    pub fn set_site(&mut self, id: &str) -> Result<String, JsError> {
        self.core.set_site(id).map_err(js)
    }

    /// Same as `GET /api/sites/{id}/space`: any site's floor plan (built-in or custom).
    pub fn site_space(&self, id: &str) -> Result<String, JsError> {
        self.core.site_space_json(id).map_err(js)
    }

    /// Same as `POST /api/spaces/check`: validate a floor plan (JSON in, `SpaceCheck` JSON out).
    pub fn check_space(&self, space_json: &str) -> Result<String, JsError> {
        self.core.check_space_json(space_json).map_err(js)
    }

    /// Same as `POST /api/spaces`: save a custom floor plan in memory; returns its `SiteInfo`
    /// (assigns a `custom-<n>` id when needed). Throws with the first problem when the check fails.
    pub fn save_space(&mut self, space_json: &str) -> Result<String, JsError> {
        self.core.save_space_json(space_json).map_err(js)
    }

    /// Same as `DELETE /api/spaces/{id}`: returns `{"ok":true}`; throws for built-in or live plans.
    pub fn delete_space(&mut self, id: &str) -> Result<String, JsError> {
        self.core.delete_space_json(id).map_err(js)
    }

    /// Same JSON as `GET /api/space` (the active site).
    pub fn space(&self) -> Result<String, JsError> {
        self.core.space_json().map_err(js)
    }

    /// Advance by `dt_s` seconds of real time: the floor steps every 0.1 s of real time, `speed`
    /// steps of 0.1 s each (so speed 1 is real time). Does nothing while paused.
    pub fn step(&mut self, dt_s: f64) {
        self.core.step(dt_s);
    }

    /// Run exactly `steps` simulation steps of 0.1 s (ignores pause); for tests and fast-forward.
    pub fn advance(&mut self, steps: u32) {
        self.core.advance(steps as usize);
    }

    /// One dashboard frame (contract `Frame`); same JSON as an SSE `frame` event.
    pub fn frame(&self) -> Result<String, JsError> {
        self.core.frame_json().map_err(js)
    }

    /// Same JSON as `GET /api/scenario`.
    pub fn scenario(&self) -> Result<String, JsError> {
        self.core.scenario_json().map_err(js)
    }

    /// Same as `POST /api/scenario`: controls to merge, plus optional `preset`, `event`, `reset`.
    /// Returns the new controls; throws with the server's error text on bad input.
    pub fn set_scenario(&mut self, json: &str) -> Result<String, JsError> {
        self.core.set_scenario(json).map_err(js)
    }

    /// Same JSON as `GET /api/whatif` (10 minutes ahead, two seeds per option).
    pub fn whatif(&self) -> Result<String, JsError> {
        self.core.whatif_json().map_err(js)
    }

    /// Same as `POST /api/plan`, including `recopy` and `copied_at`.
    pub fn plan(&mut self, req_json: &str) -> Result<String, JsError> {
        self.core.plan(req_json).map_err(js)
    }

    /// Same as `POST /api/dispatch`: `action` is `do_nothing|open_lane_2|fold_line|reroute`.
    pub fn dispatch(&mut self, action: &str) -> Result<String, JsError> {
        self.core.dispatch(action).map_err(js)
    }

    /// Same as `POST /api/tasks/{id}/{ack|done|decline}`. `done` applies the action to the floor.
    pub fn task_act(&mut self, id: u32, act: &str) -> Result<String, JsError> {
        self.core.task_act(id, act).map_err(js)
    }

    /// Same as `GET /api/tasks`.
    pub fn tasks(&self) -> Result<String, JsError> {
        self.core.tasks_json().map_err(js)
    }

    /// Same as `GET /api/history`.
    pub fn history(&mut self) -> Result<String, JsError> {
        self.core.history_json().map_err(js)
    }
}
