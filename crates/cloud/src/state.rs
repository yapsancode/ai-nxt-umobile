//! Shared server state: the live sim, history, tasks, link and the sim loop.

use crate::auth::{Auth, Device};
use crate::floor_alerts::FloorAlerts;
use crate::link::LinkSim;
use crate::settings::SettingsStore;
use crate::telegram::{Delivery, Telegram};
use proto::{AlertLevel, WhatIfId};
use serde::Serialize;
use sim::{Controls, Evaluation, HistoryEvent, Link, Sim, Snapshot};
use space::Space;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

const HISTORY_CAP: usize = 500;
pub const TASK_ZONE: &str = "checkout_a";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Sent,
    Acknowledged,
    Done,
    Declined,
}

/// The phone card's state: `status` above stays for older clients, this one adds `on_way` and `cant`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Sent,
    Accepted,
    OnWay,
    Done,
    Cant,
}

#[derive(Clone, Debug, Serialize)]
pub struct Task {
    pub id: u32,
    #[serde(with = "crate::ids")]
    pub action: WhatIfId,
    pub title: String,
    pub zone: String,
    pub status: TaskStatus,
    /// Telegram delivery of the dispatch message; absent while Telegram is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telegram: Option<Delivery>,
    pub state: TaskState,
    /// Why the person could not do it (state `cant`).
    pub cant_reason: Option<String>,
    /// Team member id the task was given to; null = everyone, first to accept takes it.
    pub assignee: Option<String>,
    pub assignee_name: Option<String>,
    /// Where on the floor (metres) for the pin on the card.
    pub pin: crate::team::Place,
    pub created: String,
    pub ack: Option<String>,
    pub done: Option<String>,
    /// The walkway and entrance one minute after the action (None until that check has run).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_check: Option<sim::TaskRouteCheck>,
    /// Who sent it (session name); absent in open mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_by: Option<String>,
    /// Who pressed Got it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ack_by: Option<String>,
    /// Who made the latest change (Got it, Done or Can't).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acted_by: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LinkInfo {
    pub mode: Link,
    pub latency_ms: u32,
    pub frame_age_s: f64,
    pub dropped_pct: f64,
}

/// The dashboard frame: the floor snapshot plus server-side fields (contract `Frame`).
#[derive(Clone, Debug, Serialize)]
pub struct Frame {
    #[serde(flatten)]
    pub snap: Snapshot,
    pub scenario: bool,
    pub paused: bool,
    pub speed: f64,
    pub link: LinkInfo,
    pub tasks: Vec<Task>,
    /// Devices with an open live stream (empty in open mode).
    pub devices: Vec<Device>,
}

// Let the link code read `frame.t`, `frame.alert`, `frame.records` directly.
impl std::ops::Deref for Frame {
    type Target = Snapshot;
    fn deref(&self) -> &Snapshot {
        &self.snap
    }
}
impl std::ops::DerefMut for Frame {
    fn deref_mut(&mut self) -> &mut Snapshot {
        &mut self.snap
    }
}

impl Frame {
    pub fn from_sim(sim: &Sim, tasks: Vec<Task>) -> Frame {
        let c = sim.controls();
        Frame {
            snap: sim.snapshot(),
            // Everything here comes from the simulator, so the dashboard shows the SCENARIO badge.
            scenario: true,
            paused: c.paused,
            speed: c.speed,
            link: LinkInfo {
                mode: c.link,
                latency_ms: 0,
                frame_age_s: 0.0,
                dropped_pct: 0.0,
            },
            tasks,
            devices: Vec::new(),
        }
    }
}

/// Everything behind one lock. Never held across an `.await`.
pub struct Inner {
    pub sim: Sim,
    pub history: Vec<HistoryEvent>,
    pub tasks: Vec<Task>,
    pub next_task_id: u32,
    /// Who is on shift (survives a scenario reset; their task links do not).
    pub roster: crate::team::Roster,
    /// Summarises the live clock day for the history store.
    pub recorder: crate::history::Recorder,
    /// Where finished live days are written (`None` in tests).
    pub history_store: Option<crate::history::HistoryStore>,
    /// Queue to the session archive (SQLite); `None` when the archive is off. Never awaited.
    archive: Option<crate::archive::Sink>,
    /// Wall-clock instant the alert level first reached Alert (until the next dispatch).
    alert_since: Option<Instant>,
    was_alert: bool,
    /// Measured operator decision times, seconds (alert shown → dispatch pressed).
    pub decisions: Vec<f64>,
    pub link: LinkSim,
    /// Staff notices for Telegram (congestion, stale observations, clearance).
    pub floor_alerts: FloorAlerts,
    /// The evaluation per site (computed once, then cached).
    /// One cell per site id: the first caller computes, concurrent callers wait for that run.
    pub evals: HashMap<String, Arc<tokio::sync::OnceCell<Evaluation>>>,
}

impl Inner {
    pub fn new(space: Space) -> Inner {
        Inner {
            sim: Sim::new(space.clone(), Controls::for_space(&space)),
            history: Vec::new(),
            tasks: Vec::new(),
            next_task_id: 1,
            roster: Default::default(),
            recorder: Default::default(),
            history_store: None,
            archive: None,
            alert_since: None,
            was_alert: false,
            decisions: Vec::new(),
            link: LinkSim::new(0x5EED_F10E),
            floor_alerts: FloorAlerts::default(),
            evals: HashMap::new(),
        }
    }

    /// Move events the sim logged into the server history (newest last, capped).
    pub fn drain(&mut self) {
        let new = self.sim.take_history();
        for check in new.iter().filter_map(|event| event.task_check.as_ref()) {
            for task in &mut self.tasks {
                if check.task_ids.contains(&task.id) {
                    task.route_check = Some(check.clone());
                }
            }
        }
        if let Some(sink) = &mut self.archive {
            new.iter().for_each(|event| sink.event(event));
        }
        self.history.extend(new);
        if self.history.len() > HISTORY_CAP {
            let extra = self.history.len() - HISTORY_CAP;
            self.history.drain(..extra);
        }
    }

    pub fn log(&mut self, kind: &str, text: String) {
        self.drain();
        let event = HistoryEvent {
            clock: self.sim.clock(),
            t: self.sim.t(),
            kind: kind.into(),
            text,
            passage_los: None,
            entrance_los: None,
            task_check: None,
        };
        if let Some(sink) = &mut self.archive {
            sink.event(&event);
        }
        self.history.push(event);
        if self.history.len() > HISTORY_CAP {
            self.history.remove(0);
        }
    }

    /// Advance the floor and track when the alert first appeared (for the operator decision time).
    pub fn advance(&mut self, steps: usize) {
        for _ in 0..steps {
            self.sim.step(sim::DT);
            let now_alert = self.sim.alert_level() >= AlertLevel::Alert;
            if now_alert && !self.was_alert {
                self.alert_since = Some(Instant::now());
            } else if !now_alert {
                self.alert_since = None;
            }
            self.was_alert = now_alert;
        }
        self.drain();
        self.archive_sample();
        if let Some(day) = self.recorder.observe(&self.sim) {
            // end of the live clock day: keep its summary
            match self.history_store.as_ref().map(|s| s.write(&day)) {
                Some(Ok(p)) => tracing::info!("history: wrote {}", p.display()),
                Some(Err(e)) => tracing::warn!("history: not written: {e}"),
                None => {}
            }
        }
    }

    /// Queue this moment's zone counts (and, every other sample, the heat grid) for the archive.
    /// Only a few times per simulated minute; a queue slot is all it takes, no disk work.
    fn archive_sample(&mut self) {
        let Some(sink) = &mut self.archive else { return };
        if sink.due(self.sim.t()) {
            let snap = self.sim.snapshot();
            sink.sample(snap.t, snap.records, snap.heat);
        }
    }

    /// The dashboard timeline starts over; tell the archive so a restart does not bring it back.
    fn archive_reset(&mut self) {
        if let Some(sink) = &mut self.archive {
            sink.reset();
        }
    }

    /// Called on dispatch: record how long the alert waited for a decision.
    pub fn note_dispatch(&mut self) {
        if let Some(since) = self.alert_since.take() {
            self.decisions.push(since.elapsed().as_secs_f64());
        }
    }

    pub fn operator_decision_s(&self) -> Option<f64> {
        if self.decisions.is_empty() {
            return None;
        }
        let m = self.decisions.iter().sum::<f64>() / self.decisions.len() as f64;
        Some((m * 10.0).round() / 10.0)
    }

    pub fn reset(&mut self) {
        self.sim.reset();
        // a reset starts a new story: drop the old history (and the sim's own start-up note)
        let _ = self.sim.take_history();
        self.history.clear();
        self.archive_reset();
        self.tasks.clear();
        self.roster.clear_tasks();
        self.reset_observations();
        self.alert_since = None;
        self.was_alert = false;
        self.log("scenario", "Scenario reset".into());
    }

    /// Switch the live floor to another site: a new story, so history, tasks and link state go;
    /// the speed, link mode and seed stay.
    pub fn set_site(&mut self, space: Space) {
        let old = self.sim.controls();
        let c = Controls {
            seed: old.seed,
            speed: old.speed,
            link: old.link,
            ..Controls::for_space(&space)
        };
        let name = space.name.clone();
        self.sim = Sim::new(space, c);
        let _ = self.sim.take_history();
        self.history.clear();
        self.archive_reset();
        self.tasks.clear();
        self.roster.clear_tasks();
        self.reset_observations();
        self.alert_since = None;
        self.was_alert = false;
        self.log("scenario", format!("Site set to {name}"));
    }

    pub fn frame(&self) -> Frame {
        Frame::from_sim(&self.sim, self.tasks.clone())
    }

    fn reset_observations(&mut self) {
        self.link.clear();
        self.floor_alerts = FloorAlerts::default();
    }

    /// Run the live frame through the simulated link. Staff notices follow what the link delivered.
    pub(super) fn receive_frame(&mut self, notify_staff: bool, now: Instant) -> (Option<Frame>, bool) {
        let frame = self.link.process(self.frame(), self.sim.controls().link);
        let pending = notify_staff && self.floor_alerts.update(frame.as_ref(), &self.sim, now);
        (frame, pending)
    }
}

/// Most Simulate snapshots kept at once (one per visitor); the oldest is dropped first.
pub const MAX_SNAPSHOTS: usize = 20;

pub struct AppState {
    pub auth: Auth,
    /// The frozen copy of the live floor that each visitor's Simulate works on, keyed by session
    /// token (`local` when open), oldest first.
    snapshots: Mutex<Vec<(String, Sim)>>,
    inner: Mutex<Inner>,
    /// Read side of the session archive; unset when it is off.
    archive: std::sync::OnceLock<crate::archive::Handle>,
    pub settings: Mutex<SettingsStore>,
    /// Customer check-in and the line barrier (in memory; mirrored to the archive database).
    pub(crate) checkin: Mutex<crate::checkin::Checkin>,
    pub(crate) checkin_db: std::sync::OnceLock<crate::checkin::DbSink>,
    pub tx: broadcast::Sender<Arc<String>>,
    /// Same frames without the heat grid (`/api/stream?heat=0`).
    pub tx_no_heat: broadcast::Sender<Arc<String>>,
    /// Same frames without people, heat grid and trend (`/api/stream?lite=1`).
    pub tx_lite: broadcast::Sender<Arc<String>>,
    pub http: reqwest::Client,
    /// Where custom floor plans are saved (`data/spaces`); `None` keeps them in memory (tests).
    spaces_dir: Mutex<Option<PathBuf>>,
    /// Where day summaries live (`data/history`); `None` = no history (tests).
    history: Mutex<Option<crate::history::HistoryStore>>,
    /// Replaces the HY4 text model for Ask (tests); `None` = built from the settings.
    pub ask_model: Mutex<Option<Arc<dyn crate::ask::TextModel>>>,
    /// One client for every Telegram send.
    telegram_client: reqwest::Client,
    /// A fake bot for tests; `None` = built from the settings.
    pub telegram_override: Mutex<Option<Telegram>>,
    /// The last "is the WorkBuddy CLI signed in?" probe; only `POST /api/ai/cli/check` fills it.
    pub cli_check: Mutex<Option<crate::ai::cli::Check>>,
    /// A probe is running (one at a time).
    pub cli_checking: std::sync::atomic::AtomicBool,
    /// Background cache warm-up after startup / site switch / plan save (off in tests: a run is seconds of CPU).
    pub warm_caches: std::sync::atomic::AtomicBool,
    /// Opens the sign-in terminal window on this computer (swapped for a fake in tests).
    pub cli_login_launcher: Mutex<fn() -> Result<(), crate::ai::cli::LoginError>>,
}

/// Why a custom floor plan could not be deleted.
#[derive(Debug, PartialEq, Eq)]
pub enum DeleteError {
    Unknown,
    BuiltIn,
    Active,
}

pub type Shared = Arc<AppState>;

impl AppState {
    #[cfg(test)]
    pub fn new(space: Space, settings: SettingsStore) -> Shared {
        Self::with_auth(space, settings, Auth::open())
    }

    pub fn with_auth(space: Space, settings: SettingsStore, auth: Auth) -> Shared {
        let (tx, _) = broadcast::channel(16);
        let (tx_no_heat, _) = broadcast::channel(16);
        let (tx_lite, _) = broadcast::channel(16);
        let state = Arc::new(AppState {
            checkin: Mutex::new(crate::checkin::Checkin::new(0, crate::checkin::Stamp::now().unix)),
            checkin_db: std::sync::OnceLock::new(),
            auth,
            snapshots: Mutex::new(Vec::new()),
            inner: Mutex::new(Inner::new(space)),
            archive: std::sync::OnceLock::new(),
            settings: Mutex::new(settings),
            tx,
            tx_no_heat,
            tx_lite,
            http: reqwest::Client::new(),
            spaces_dir: Mutex::new(None),
            history: Mutex::new(None),
            ask_model: Mutex::new(None),
            telegram_client: crate::telegram::http_client(),
            telegram_override: Mutex::new(None),
            cli_check: Mutex::new(None),
            cli_checking: std::sync::atomic::AtomicBool::new(false),
            warm_caches: std::sync::atomic::AtomicBool::new(false),
            cli_login_launcher: Mutex::new(crate::ai::cli::open_login_window),
        });
        state.checkin_refresh();
        state
    }

    /// The open archive database, for the check-in tables (`None` when the archive is off).
    pub fn archive_db(&self) -> Option<Arc<store::Archive>> {
        self.archive.get().map(|h| h.db())
    }

    /// Day boundaries and by-hour counts follow this computer's local time.
    pub fn set_checkin_offset(&self, offset_s: i64) {
        self.checkin().set_offset(offset_s, crate::checkin::Stamp::now().unix);
    }

    /// Start archiving the live session and show `restored` as the dashboard's event list.
    /// Call once, before the sim loop starts.
    pub fn set_archive(&self, db: store::Archive, restored: Vec<HistoryEvent>) {
        let (sink, handle) = crate::archive::start(db);
        let mut inner = self.lock();
        let skip = restored.len().saturating_sub(HISTORY_CAP);
        inner.history = restored.into_iter().skip(skip).collect();
        inner.archive = Some(sink);
        drop(inner);
        let _ = self.archive.set(handle);
    }

    /// What `GET /api/archive` reports.
    pub async fn archive_status(&self) -> crate::archive::Status {
        match self.archive.get() {
            Some(handle) => handle.status().await,
            None => crate::archive::Status::off(),
        }
    }

    #[cfg(test)]
    pub fn archive_handle(&self) -> Option<&crate::archive::Handle> {
        self.archive.get()
    }

    /// Read day summaries from `dir` and write the live sim's finished days there.
    pub fn set_history_dir(&self, dir: PathBuf) {
        let store = crate::history::HistoryStore::new(dir);
        self.lock().history_store = Some(store.clone());
        *self.history.lock().unwrap_or_else(|e| e.into_inner()) = Some(store);
    }

    pub fn history_store(&self) -> Option<crate::history::HistoryStore> {
        self.history.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Apply who is online now to the roster (dropped devices go offline; their task goes back).
    pub fn sweep_team(&self) {
        let open_mode = !self.auth.room_required();
        let mut inner = self.lock();
        crate::team::sweep(
            &mut inner,
            open_mode,
            |t| self.auth.is_online(t),
            |t| self.auth.idle_s(t),
        );
    }

    /// Lock the floor state; a poisoned lock still holds valid data, so keep serving.
    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// This visitor's frozen copy of the live floor; takes a fresh one when asked or when none exists.
    /// A copy of the live floor as it is now, kept nowhere: no one's frozen Simulate copy changes.
    pub fn live_copy(&self) -> Sim {
        self.lock().sim.clone()
    }

    pub fn snapshot_for(&self, key: &str, recopy: bool) -> Sim {
        let mut snaps = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        let pos = snaps.iter().position(|(k, _)| k == key);
        if let (Some(i), false) = (pos, recopy) {
            return snaps[i].1.clone();
        }
        let fresh = self.lock().sim.clone();
        if let Some(i) = pos {
            snaps.remove(i);
        }
        snaps.push((key.to_string(), fresh.clone()));
        while snaps.len() > MAX_SNAPSHOTS {
            snaps.remove(0);
        }
        fresh
    }

    /// The site the live floor is running.
    pub fn space(&self) -> Space {
        self.lock().sim.space.clone()
    }

    /// Reset the live floor to a built-in site; everyone's frozen Simulate copy goes with it.
    pub fn switch_site(&self, id: &str) -> Result<Space, String> {
        let space = Space::by_id(id).ok_or_else(|| format!("unknown site (one of: {})", Space::SITE_IDS.join(", ")))?;
        self.lock().set_site(space.clone());
        // locks are taken snapshots → floor elsewhere, so never hold the floor while locking here
        self.snapshots.lock().unwrap_or_else(|e| e.into_inner()).clear();
        Ok(space)
    }

    fn spaces_dir(&self) -> Option<PathBuf> {
        self.spaces_dir.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Save custom floor plans in `dir` from now on (load them first with `load_spaces`).
    pub fn set_spaces_dir(&self, dir: PathBuf) {
        *self.spaces_dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    }

    /// Save a custom floor plan (the caller has run the check): new `custom-<n>` id unless it already
    /// has one, written to disk. When it is the plan on the live floor, the floor restarts on the new
    /// version (same as switching to it).
    pub fn save_space(&self, space: Space) -> Result<Space, String> {
        let was_known = space::custom_space(&space.id).is_some();
        let saved = space::save_custom(space);
        if let Some(dir) = self.spaces_dir()
            && let Err(e) = write_space_file(&dir, &saved)
        {
            if !was_known {
                space::delete_custom(&saved.id);
            }
            return Err(e);
        }
        if self.space().id == saved.id {
            self.switch_site(&saved.id)?;
        }
        Ok(saved)
    }

    /// Delete a custom floor plan (never the one on the live floor, never a built-in one).
    pub fn delete_space(&self, id: &str) -> Result<(), DeleteError> {
        if Space::is_builtin(id) {
            return Err(DeleteError::BuiltIn);
        }
        if space::custom_space(id).is_none() {
            return Err(DeleteError::Unknown);
        }
        if self.space().id == id {
            return Err(DeleteError::Active);
        }
        space::delete_custom(id);
        if let Some(dir) = self.spaces_dir() {
            let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn snapshot_count(&self) -> usize {
        self.snapshots.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn settings(&self) -> MutexGuard<'_, SettingsStore> {
        self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The Telegram bot when one is configured now (Settings or environment), else `None`.
    pub fn telegram(&self) -> Option<Telegram> {
        if let Some(fake) = self.telegram_override.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Some(fake);
        }
        let cfg = self.settings().telegram_config()?;
        Some(Telegram::from_config(self.telegram_client.clone(), &cfg))
    }
}

/// The sim loop. Ticks every 50 ms: the floor steps every 100 ms (`speed` steps of DT each, so
/// speed 1 is real time), and a frame goes through the simulated link every 250 ms.
pub async fn run_sim_loop(state: Shared) {
    let notices = crate::telegram::floor_sender(state.clone());
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut n: u64 = 0;
    loop {
        tick.tick().await;
        n += 1;
        if n.is_multiple_of(20) {
            state.sweep_team();
        }
        // Telegram is optional: with no bot configured the staff notices are not even computed.
        let notify = n.is_multiple_of(5) && state.telegram().is_some();
        let (frame, pending) = {
            let mut inner = state.lock();
            if n.is_multiple_of(2) {
                let c = inner.sim.controls();
                if !c.paused {
                    let steps = (c.speed.round() as usize).max(1);
                    inner.advance(steps);
                }
            }
            if !n.is_multiple_of(5) {
                continue;
            }
            inner.receive_frame(notify, Instant::now())
        };
        if let Some(mut out) = frame {
            out.devices = state.auth.devices();
            publish(&state, &mut out);
        }
        if pending {
            // A full channel means the worker already has a wake-up; it drains the whole queue.
            let _ = notices.try_send(());
        }
    }
}

/// Serialise a frame once per stream variant, and only for variants somebody is subscribed to.
/// The default payload is untouched; `heat=0` and `lite=1` keep every field name but leave the
/// dropped lists empty (taken out of `out` in turn, so nothing is cloned).
fn publish(state: &AppState, out: &mut Frame) {
    let send = |tx: &broadcast::Sender<Arc<String>>, out: &Frame| {
        if let Ok(json) = serde_json::to_string(out) {
            // No receivers is fine: nobody is watching.
            let _ = tx.send(Arc::new(json));
        }
    };
    if state.tx.receiver_count() > 0 {
        send(&state.tx, out);
    }
    let (no_heat, lite) = (
        state.tx_no_heat.receiver_count() > 0,
        state.tx_lite.receiver_count() > 0,
    );
    if !no_heat && !lite {
        return;
    }
    let heat = std::mem::take(&mut out.snap.heat.values);
    if no_heat {
        send(&state.tx_no_heat, out);
    }
    if lite {
        let people = std::mem::take(&mut out.snap.people);
        let trend = std::mem::take(&mut out.snap.trend);
        send(&state.tx_lite, out);
        out.snap.people = people;
        out.snap.trend = trend;
    }
    out.snap.heat.values = heat;
}

/// Load every custom floor plan saved in `dir` into the registry. Unreadable files and plans that no
/// longer pass the check are skipped with a log line. Returns how many were loaded.
pub fn load_spaces(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut loaded = 0;
    for path in files {
        match load_space_file(&path) {
            Ok(sp) => {
                let id = sp.id.clone();
                match space::load_custom(sp) {
                    Ok(_) => loaded += 1,
                    Err(e) => tracing::warn!("skipping {id} in {}: {e}", path.display()),
                }
            }
            Err(e) => tracing::warn!("skipping floor plan file {}: {e}", path.display()),
        }
    }
    loaded
}

fn load_space_file(path: &Path) -> Result<Space, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let sp: Space = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    if sp.id != stem {
        return Err(format!("the file is named {stem} but holds plan {}", sp.id));
    }
    let c = sim::check_space(&sp);
    if !c.ok {
        return Err(format!("it no longer passes the check: {}", c.errors.join(" ")));
    }
    Ok(sp)
}

/// Write `<dir>/<id>.json` through a temporary file so a crash never leaves half a plan.
fn write_space_file(dir: &Path, sp: &Space) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot save the floor plan: {e}"))?;
    let text = serde_json::to_string_pretty(sp).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{}.json.tmp", sp.id));
    std::fs::write(&tmp, text).map_err(|e| format!("cannot save the floor plan: {e}"))?;
    std::fs::rename(&tmp, dir.join(format!("{}.json", sp.id))).map_err(|e| format!("cannot save the floor plan: {e}"))
}
