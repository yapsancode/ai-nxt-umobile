//! The live-session archive: a bounded queue from the sim loop to one writer task.
//!
//! The floor lock is never held across a database call. The sim loop only does a non-blocking
//! `try_send`; when the writer falls behind, samples (then events) are dropped and counted, and
//! the loss is logged at most once every `WARN_EVERY`. A failed write is logged the same way and
//! the batch is dropped; nothing here can stall or crash the server.

use serde::Serialize;
use sim::HistoryEvent;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

/// Queue length. Events are a few per minute and samples one per 5 simulated seconds, so this is
/// minutes of backlog even at the fastest simulation speed.
const QUEUE: usize = 1024;
/// Samples are refused once fewer than this many slots are free, which keeps room for events.
const EVENT_RESERVE: usize = 256;
/// Most messages written in one transaction.
const BATCH: usize = 256;
/// A repeated warning waits this long.
const WARN_EVERY: Duration = Duration::from_secs(30);
/// Simulated seconds between zone-count samples, and between heat grids.
pub const SAMPLE_EVERY_S: f64 = 5.0;
pub const GRID_EVERY_S: f64 = 10.0;

enum Msg {
    /// `None` marks a reset: the timeline restored later starts after it.
    Event(Option<HistoryEvent>),
    Sample {
        sim_s: f64,
        records: Vec<proto::ZoneRecord>,
        heat: Option<sim::Heat>,
    },
    /// Test hook: answer once everything queued before this has been written (or dropped).
    #[cfg_attr(not(test), allow(dead_code))]
    Flush(oneshot::Sender<()>),
}

/// Where the archive lives, from `FLOWLINE_DB` and the default `data/flowline.sqlite3`.
#[derive(Debug, PartialEq)]
pub enum Location {
    /// `FLOWLINE_DB=off`.
    Off,
    /// `FLOWLINE_DB=<file>`: the owner asked for it, so failing to use it is fatal.
    Explicit(std::path::PathBuf),
    /// Nothing set: try the default, and run without it if it cannot be used.
    Default(std::path::PathBuf),
}

impl Location {
    pub fn from_env(value: Option<&str>, default: std::path::PathBuf) -> Location {
        match value.map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) if v.eq_ignore_ascii_case("off") => Location::Off,
            Some(v) => Location::Explicit(v.into()),
            None => Location::Default(default),
        }
    }
}

/// Open the archive and read back the dashboard's event list.
/// `Ok(None)`: no archive (off, or the default file could not be used: one warning is logged).
/// `Err(message)`: `FLOWLINE_DB` was set explicitly and cannot be opened; the caller exits.
pub async fn open(
    location: Location,
    local_history: bool,
    restore: i64,
) -> Result<Option<(store::Archive, Vec<HistoryEvent>)>, String> {
    let (path, explicit) = match location {
        Location::Off => {
            tracing::info!("session archive off (FLOWLINE_DB=off): this session is kept in memory only");
            return Ok(None);
        }
        Location::Explicit(p) => (p, true),
        Location::Default(p) => (p, false),
    };
    let attempt = async {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let db = store::Archive::open(&path, local_history)
            .await
            .map_err(|e| format!("cannot open or write {}: {e}", path.display()))?;
        let history = db
            .history(restore)
            .await
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Ok::<_, String>((db, history))
    };
    match attempt.await {
        Ok(opened) => {
            tracing::info!(
                "session archive ready: {} ({} earlier events restored)",
                path.display(),
                opened.1.len()
            );
            Ok(Some(opened))
        }
        Err(e) if explicit => Err(format!("FLOWLINE_DB is set but the database is unusable: {e}")),
        Err(e) => {
            tracing::warn!("running without the session archive: {e} (set FLOWLINE_DB=<file> to choose another place)");
            Ok(None)
        }
    }
}

/// Lets the floor lock holder queue a record. Lives in `Inner`; never awaits.
pub struct Sink {
    tx: mpsc::Sender<Msg>,
    dropped: Arc<AtomicU64>,
    warned: Option<Instant>,
    /// Sample bucket (every `SAMPLE_EVERY_S` of simulated time) last queued; -1 = none yet.
    bucket: i64,
}

impl Sink {
    pub fn event(&mut self, event: &HistoryEvent) {
        self.send(Msg::Event(Some(event.clone())), false);
    }

    /// The dashboard timeline was cleared (Reset, new site): later restores start fresh.
    pub fn reset(&mut self) {
        self.bucket = -1;
        self.send(Msg::Event(None), false);
    }

    /// True when the simulated clock has entered a new sample bucket and the caller should
    /// build a snapshot for `sample`. Cheap: no allocation.
    pub fn due(&self, sim_s: f64) -> bool {
        (sim_s / SAMPLE_EVERY_S).floor() as i64 != self.bucket
    }

    pub fn sample(&mut self, sim_s: f64, records: Vec<proto::ZoneRecord>, heat: sim::Heat) {
        let bucket = (sim_s / SAMPLE_EVERY_S).floor() as i64;
        self.bucket = bucket;
        let with_grid = (bucket as f64 * SAMPLE_EVERY_S).rem_euclid(GRID_EVERY_S) < 1e-9;
        self.send(
            Msg::Sample {
                sim_s,
                records,
                heat: with_grid.then_some(heat),
            },
            true,
        );
    }

    fn send(&mut self, msg: Msg, droppable: bool) {
        let full = droppable && self.tx.capacity() < EVENT_RESERVE;
        if full || self.tx.try_send(msg).is_err() {
            let n = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            if self.warned.is_none_or(|t| t.elapsed() >= WARN_EVERY) {
                self.warned = Some(Instant::now());
                tracing::warn!("archive writer is behind: {n} records dropped so far (the live floor is unaffected)");
            }
        }
    }
}

/// Read side and diagnostics, kept on `AppState`.
#[cfg_attr(not(test), allow(dead_code))] // the counters and `tx` are read by tests
pub struct Handle {
    db: Arc<store::Archive>,
    tx: mpsc::Sender<Msg>,
    dropped: Arc<AtomicU64>,
    write_errors: Arc<AtomicU64>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Status {
    pub enabled: bool,
    /// File name only, never the directory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub events: u64,
    pub zone_counts: u64,
    pub grid_frames: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oldest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

impl Status {
    pub fn off() -> Status {
        Status {
            enabled: false,
            path: None,
            events: 0,
            zone_counts: 0,
            grid_frames: 0,
            oldest: None,
            size_bytes: None,
        }
    }
}

impl Handle {
    /// The open database (the check-in tables live in the same file).
    pub fn db(&self) -> Arc<store::Archive> {
        self.db.clone()
    }

    pub async fn status(&self) -> Status {
        let stats = match self.db.stats().await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("archive status unavailable: {e}");
                store::Stats::default()
            }
        };
        Status {
            enabled: true,
            path: self.db.path().file_name().map(|n| n.to_string_lossy().into_owned()),
            events: stats.events,
            zone_counts: stats.zone_counts,
            grid_frames: stats.grid_frames,
            oldest: stats.oldest,
            size_bytes: Some(self.db.size_bytes()),
        }
    }

    /// Wait until what is queued now has reached the file (tests only).
    #[cfg(test)]
    pub async fn flush(&self) {
        let (done, wait) = oneshot::channel();
        if self.tx.send(Msg::Flush(done)).await.is_ok() {
            let _ = wait.await;
        }
    }

    #[cfg(test)]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub fn write_errors(&self) -> u64 {
        self.write_errors.load(Ordering::Relaxed)
    }
}

/// Start the writer task for an open archive. Must run inside the tokio runtime.
pub fn start(db: store::Archive) -> (Sink, Handle) {
    let db = Arc::new(db);
    let (tx, rx) = mpsc::channel(QUEUE);
    let dropped = Arc::new(AtomicU64::new(0));
    let write_errors = Arc::new(AtomicU64::new(0));
    tokio::spawn(writer(db.clone(), rx, write_errors.clone()));
    (
        Sink {
            tx: tx.clone(),
            dropped: dropped.clone(),
            warned: None,
            bucket: -1,
        },
        Handle {
            db,
            tx,
            dropped,
            write_errors,
        },
    )
}

async fn writer(db: Arc<store::Archive>, mut rx: mpsc::Receiver<Msg>, errors: Arc<AtomicU64>) {
    let mut seq: i64 = 0;
    let mut warned: Option<Instant> = None;
    let mut buf = Vec::with_capacity(BATCH);
    while rx.recv_many(&mut buf, BATCH).await > 0 {
        let (mut entries, mut samples, mut flushes) = (Vec::new(), Vec::new(), Vec::new());
        for msg in buf.drain(..) {
            match msg {
                Msg::Event(event) => {
                    seq += 1;
                    entries.push(store::Entry { seq, event });
                }
                Msg::Sample { sim_s, records, heat } => {
                    seq += 1;
                    samples.push(store::Sample {
                        seq,
                        sim_s,
                        records,
                        heat,
                    });
                }
                Msg::Flush(done) => flushes.push(done),
            }
        }
        if !entries.is_empty() || !samples.is_empty() {
            // One retry covers a briefly locked file; the batch is idempotent by sequence number.
            let mut result = db.append(&entries, &samples).await;
            if result.is_err() {
                tokio::time::sleep(Duration::from_millis(200)).await;
                result = db.append(&entries, &samples).await;
            }
            if let Err(e) = result {
                let n = errors.fetch_add(1, Ordering::Relaxed) + 1;
                if warned.is_none_or(|t| t.elapsed() >= WARN_EVERY) {
                    warned = Some(Instant::now());
                    tracing::error!("archive write failed ({n} so far): {e}; carrying on without storing this batch");
                }
            }
        }
        for done in flushes {
            let _ = done.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(text: &str) -> HistoryEvent {
        HistoryEvent {
            t: 1.0,
            clock: "09:00:00".into(),
            kind: "check".into(),
            text: text.into(),
            passage_los: None,
            entrance_los: None,
            task_check: None,
        }
    }

    fn temp_db(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("flowline-cloud-archive-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("a.sqlite3")
    }

    #[tokio::test]
    async fn events_reach_the_file_and_status_counts_them() {
        let path = temp_db("status");
        let (mut sink, handle) = start(store::Archive::open(&path, true).await.unwrap());
        sink.event(&event("one"));
        sink.event(&event("two"));
        handle.flush().await;
        let st = handle.status().await;
        assert!(st.enabled);
        assert_eq!(st.path.as_deref(), Some("a.sqlite3"), "file name only");
        assert_eq!(st.events, 2);
        assert!(st.size_bytes.unwrap() > 0);
        assert_eq!(handle.dropped(), 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn a_stalled_writer_drops_samples_first_and_never_blocks() {
        // No writer task: the queue only fills. Every call must still return at once.
        let (tx, _rx) = mpsc::channel(QUEUE);
        let dropped = Arc::new(AtomicU64::new(0));
        let mut sink = Sink {
            tx,
            dropped: dropped.clone(),
            warned: None,
            bucket: -1,
        };
        let sim = sim::Sim::new(
            space::Space::demo_concourse(),
            sim::Controls::for_space(&space::Space::demo_concourse()),
        );
        let snap = sim.snapshot();
        let started = Instant::now();
        for i in 0..5000 {
            sink.sample(i as f64 * SAMPLE_EVERY_S, snap.records.clone(), snap.heat.clone());
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(dropped.load(Ordering::Relaxed) > 3000);
        // Samples stopped at the reserve, so events still fit.
        let before = dropped.load(Ordering::Relaxed);
        for _ in 0..100 {
            sink.event(&event("still queued"));
        }
        assert_eq!(dropped.load(Ordering::Relaxed), before);
    }

    #[tokio::test]
    async fn a_write_error_is_counted_and_the_writer_keeps_going() {
        let path = temp_db("errors");
        let (mut sink, handle) = start(store::Archive::open(&path, true).await.unwrap());
        sink.event(&event("before"));
        handle.flush().await;
        assert_eq!(handle.write_errors(), 0);
        // Closing the pool makes every later write fail, like a vanished or locked file.
        handle.db.close().await;
        let started = Instant::now();
        sink.event(&event("lost"));
        sink.event(&event("lost too"));
        handle.flush().await; // still answers: the writer task did not die
        assert!(handle.write_errors() >= 1);
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn env_value_picks_the_location() {
        let d = || std::path::PathBuf::from("data/flowline.sqlite3");
        assert_eq!(Location::from_env(None, d()), Location::Default(d()));
        assert_eq!(Location::from_env(Some("  "), d()), Location::Default(d()));
        assert_eq!(Location::from_env(Some("OFF"), d()), Location::Off);
        assert_eq!(Location::from_env(Some("x.db"), d()), Location::Explicit("x.db".into()));
    }

    #[tokio::test]
    async fn an_unusable_explicit_path_fails_but_an_unusable_default_runs_without() {
        // A file where the directory should be: neither path can be created.
        let dir = temp_db("policy");
        let blocker = dir.parent().unwrap().join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        let bad = blocker.join("flowline.sqlite3");
        let err = match open(Location::Explicit(bad.clone()), true, 10).await {
            Err(e) => e,
            Ok(_) => panic!("an explicit bad path must fail startup"),
        };
        assert!(err.contains("FLOWLINE_DB") && err.contains("blocker"), "{err}");
        assert!(matches!(open(Location::Default(bad), true, 10).await, Ok(None)));
        assert!(matches!(open(Location::Off, true, 10).await, Ok(None)));
        let good = open(Location::Explicit(dir.clone()), true, 10).await;
        assert!(matches!(good, Ok(Some(_))));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn sample_buckets_follow_simulated_time() {
        let (tx, _rx) = mpsc::channel(8);
        let mut sink = Sink {
            tx,
            dropped: Arc::new(AtomicU64::new(0)),
            warned: None,
            bucket: -1,
        };
        assert!(sink.due(0.0));
        let snap = sim::Sim::new(
            space::Space::demo_concourse(),
            sim::Controls::for_space(&space::Space::demo_concourse()),
        )
        .snapshot();
        sink.sample(0.0, snap.records.clone(), snap.heat.clone());
        assert!(!sink.due(4.9));
        assert!(sink.due(5.0));
        sink.reset();
        assert!(sink.due(0.1), "a reset restarts the sampling clock");
    }
}
