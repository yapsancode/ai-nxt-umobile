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
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

const HISTORY_CAP: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Sent,
    Acknowledged,
    Done,
    Declined,
}

#[derive(Clone, Debug, Serialize)]
pub struct Task {
    pub id: u32,
    #[serde(with = "crate::ids")]
    pub action: WhatIfId,
    pub title: String,
    pub zone: String,
    pub status: TaskStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telegram: Option<Delivery>,
    pub created: String,
    pub ack: Option<String>,
    pub done: Option<String>,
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
    // Only the live shared floor owns an archive outbox; what-if forks do not.
    pending: Option<Vec<store::Entry>>,
    samples: Vec<store::Sample>,
    sample_bucket: i64,
    sequence: i64,
    pub tasks: Vec<Task>,
    pub next_task_id: u32,
    /// Wall-clock instant the alert level first reached Alert (until the next dispatch).
    alert_since: Option<Instant>,
    was_alert: bool,
    /// Measured operator decision times, seconds (alert shown → dispatch pressed).
    pub decisions: Vec<f64>,
    pub link: LinkSim,
    pub floor_alerts: FloorAlerts,
    /// The evaluation per site (computed once, then cached).
    pub evals: HashMap<String, Evaluation>,
}

impl Inner {
    pub fn new(space: Space) -> Inner {
        Inner {
            sim: Sim::new(space.clone(), Controls::for_space(&space)),
            history: Vec::new(),
            pending: None,
            samples: Vec::new(),
            sample_bucket: 0,
            sequence: 0,
            tasks: Vec::new(),
            next_task_id: 1,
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
        for event in &new {
            if let Some(check) = &event.task_check {
                for task in &mut self.tasks {
                    if check.task_ids.contains(&task.id) {
                        task.route_check = Some(check.clone());
                    }
                }
            }
            self.queue_event(Some(event));
        }
        self.history.extend(new);
        if self.history.len() > HISTORY_CAP {
            let extra = self.history.len() - HISTORY_CAP;
            self.history.drain(..extra);
        }
    }

    fn queue_event(&mut self, event: Option<&HistoryEvent>) {
        if let Some(pending) = &mut self.pending {
            self.sequence += 1;
            pending.push(store::Entry {
                seq: self.sequence,
                event: event.cloned(),
            });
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
        self.queue_event(Some(&event));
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
        self.queue_event(None);
        self.sample_bucket = 0;
        self.tasks.clear();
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
        self.tasks.clear();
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

    pub(super) fn receive_frame(&mut self, notify_staff: bool, now: Instant) -> (Option<Frame>, bool) {
        let frame = self.link.process(self.frame(), self.sim.controls().link);
        let pending = notify_staff && self.floor_alerts.update(frame.as_ref(), &self.sim, now);
        (frame, pending)
    }

    fn sample_floor(&mut self) {
        let bucket = (self.sim.t() / 5.0).floor() as i64;
        if self.pending.is_none() || bucket == self.sample_bucket {
            return;
        }
        let include_grid = bucket / 2 != self.sample_bucket / 2;
        self.sample_bucket = bucket;
        self.sequence += 1;
        let snap = self.sim.snapshot();
        self.samples.push(store::Sample {
            seq: self.sequence,
            sim_s: snap.t,
            records: snap.records,
            heat: include_grid.then_some(snap.heat),
        });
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
    archive: Option<store::Archive>,
    writer: tokio::sync::Mutex<()>,
    pub settings: Mutex<SettingsStore>,
    pub tx: broadcast::Sender<Arc<String>>,
    pub http: reqwest::Client,
    pub telegram: Option<Telegram>,
}

pub type Shared = Arc<AppState>;

impl AppState {
    #[cfg(test)]
    pub fn new(space: Space, settings: SettingsStore) -> Shared {
        Self::with_auth(space, settings, Auth::open())
    }

    #[cfg(test)]
    pub fn with_auth(space: Space, settings: SettingsStore, auth: Auth) -> Shared {
        Self::configured(space, settings, auth, None, Vec::new(), None)
    }

    pub fn configured(
        space: Space,
        settings: SettingsStore,
        auth: Auth,
        archive: Option<store::Archive>,
        history: Vec<HistoryEvent>,
        telegram: Option<Telegram>,
    ) -> Shared {
        let (tx, _) = broadcast::channel(16);
        let mut inner = Inner::new(space.clone());
        inner.history = history;
        inner.pending = archive.as_ref().map(|_| Vec::new());
        Arc::new(AppState {
            auth,
            snapshots: Mutex::new(Vec::new()),
            inner: Mutex::new(inner),
            archive,
            writer: tokio::sync::Mutex::new(()),
            settings: Mutex::new(settings),
            tx,
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("HTTP client"),
            telegram,
        })
    }

    /// Lock the floor state; a poisoned lock still holds valid data, so keep serving.
    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// This visitor's frozen copy of the live floor; takes a fresh one when asked or when none exists.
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

    #[cfg(test)]
    pub fn snapshot_count(&self) -> usize {
        self.snapshots.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn settings(&self) -> MutexGuard<'_, SettingsStore> {
        self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn recording(&self) -> bool {
        self.archive.is_some()
    }

    /// No floor lock spans disk I/O. Leave the batch in place until commit, including on cancellation.
    pub async fn flush(&self) -> Result<(), store::Error> {
        let Some(db) = &self.archive else { return Ok(()) };
        let _writer = self.writer.lock().await;
        let (batch, samples) = {
            let floor = self.lock();
            (floor.pending.clone().unwrap_or_default(), floor.samples.clone())
        };
        if !batch.is_empty() || !samples.is_empty() {
            db.append(&batch, &samples).await?;
            let mut floor = self.lock();
            floor.pending.as_mut().unwrap().drain(..batch.len());
            floor.samples.drain(..samples.len());
        }
        Ok(())
    }
}

/// The sim loop. Ticks every 50 ms: the floor steps every 100 ms (`speed` steps of DT each, so
/// speed 1 is real time), and a frame goes through the simulated link every 250 ms.
pub async fn run_sim_loop(state: Shared) {
    let notices = state
        .telegram
        .as_ref()
        .map(|_| crate::telegram::floor_sender(state.clone()));
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut n: u64 = 0;
    loop {
        tick.tick().await;
        // Backpressure if the archive is unavailable; don't grow a limitless queue of floor events.
        if let Err(error) = state.flush().await {
            tracing::error!(%error, "SQLite write failed; holding simulator and retrying");
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        n += 1;
        let (frame, pending) = {
            let mut inner = state.lock();
            if n.is_multiple_of(2) {
                let c = inner.sim.controls();
                if !c.paused {
                    let steps = (c.speed.round() as usize).max(1);
                    inner.advance(steps);
                    inner.sample_floor();
                }
            }
            if !n.is_multiple_of(5) {
                continue;
            }
            inner.receive_frame(notices.is_some(), Instant::now())
        };
        if let Some(mut out) = frame {
            out.devices = state.auth.devices();
            if let Ok(json) = serde_json::to_string(&out) {
                let _ = state.tx.send(Arc::new(json));
            }
        }
        if pending && let Some(sender) = &notices {
            // A full channel means the worker already has a wake-up. It drains the floor's queue.
            let _ = sender.try_send(());
        }
    }
}
