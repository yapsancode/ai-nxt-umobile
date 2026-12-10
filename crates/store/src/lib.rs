//! SQLite archive of the live session. Server only: never linked into the browser simulator.
//!
//! Four tables (`runs`, `events`, `zone_counts`, `grid_frames`); payloads are JSON text. The
//! schema is embedded and applied when the file is opened, so there is no service to run.
//! Zone counts and heat grids expire after [`RETENTION_DAYS`]; events are small and stay.
mod checkin;
pub use checkin::{CHECKIN_RETENTION_DAYS, CheckinRow, MemberRow, local_offset_s};
use sim::HistoryEvent;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::path::{Path, PathBuf};

/// Zone counts and heat grids older than this many real days are deleted.
pub const RETENTION_DAYS: u32 = 30;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// Entries carry a per-run sequence so retrying a committed batch cannot duplicate it.
/// `event: None` is a reset marker: the timeline restored later starts after it.
#[derive(Clone)]
pub struct Entry {
    pub seq: i64,
    pub event: Option<HistoryEvent>,
}

#[derive(Clone)]
pub struct Sample {
    pub seq: i64,
    pub sim_s: f64,
    pub records: Vec<proto::ZoneRecord>,
    pub heat: Option<sim::Heat>,
}

/// What the file holds, for `GET /api/archive`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub events: u64,
    pub zone_counts: u64,
    pub grid_frames: u64,
    /// UTC, `YYYY-MM-DDTHH:MM:SSZ`: the oldest stored count or grid, else the first run.
    pub oldest: Option<String>,
}

pub struct Archive {
    pool: sqlx::SqlitePool,
    run: i64,
    local_history: bool,
    path: PathBuf,
}

impl Archive {
    /// Open (creating if missing), apply the schema, drop expired rows and start a new run.
    /// `local_history`: this run may restore earlier local runs (an open local host); a hosted
    /// room passes `false` and only ever sees its own timeline.
    pub async fn open(path: &Path, local_history: bool) -> Result<Self, Error> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            // An in-memory database lives and dies with its connection.
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await?;
        let mut tx = pool.begin().await?;
        sqlx::raw_sql(include_str!("../migrations/001_archive.sql"))
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(include_str!("../migrations/002_checkin.sql"))
            .execute(&mut *tx)
            .await?;
        expire(&mut tx).await?;
        sqlx::query(&format!(
            "DELETE FROM checkins WHERE created_at < strftime('%Y-%m-%dT%H:%M:%SZ','now','-{CHECKIN_RETENTION_DAYS} days')"
        ))
        .execute(&mut *tx)
        .await?;
        let run = sqlx::query("INSERT INTO runs(local_history) VALUES (?)")
            .bind(local_history)
            .execute(&mut *tx)
            .await?
            .last_insert_rowid();
        tx.commit().await?;
        Ok(Self {
            pool,
            run,
            local_history,
            path: path.to_path_buf(),
        })
    }

    /// Refuse further writes and release the file.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// One transaction for the whole batch.
    pub async fn append(&self, entries: &[Entry], samples: &[Sample]) -> Result<(), Error> {
        let mut tx = self.pool.begin().await?;
        for e in entries {
            let payload = e.event.as_ref().map(serde_json::to_string).transpose()?;
            sqlx::query(
                "INSERT INTO events(run_id, seq, payload) VALUES (?, ?, ?) ON CONFLICT(run_id, seq) DO NOTHING",
            )
            .bind(self.run)
            .bind(e.seq)
            .bind(payload)
            .execute(&mut *tx)
            .await?;
        }
        for sample in samples {
            for record in &sample.records {
                sqlx::query(
                    "INSERT INTO zone_counts(run_id,seq,sim_s,zone,payload) VALUES (?,?,?,?,?) ON CONFLICT DO NOTHING",
                )
                .bind(self.run)
                .bind(sample.seq)
                .bind(sample.sim_s)
                .bind(&record.zone)
                .bind(serde_json::to_string(record)?)
                .execute(&mut *tx)
                .await?;
            }
            if let Some(heat) = &sample.heat {
                sqlx::query(
                    "INSERT INTO grid_frames(run_id,seq,sim_s,payload) VALUES (?,?,?,?) ON CONFLICT DO NOTHING",
                )
                .bind(self.run)
                .bind(sample.seq)
                .bind(sample.sim_s)
                .bind(serde_json::to_string(heat)?)
                .execute(&mut *tx)
                .await?;
            }
        }
        if !samples.is_empty() {
            expire(&mut tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// An open local host sees its previous local runs, never room histories. Each room starts isolated.
    /// Oldest first, at most `limit` events, only those after the latest reset marker.
    pub async fn history(&self, limit: i64) -> Result<Vec<HistoryEvent>, Error> {
        let rows: Vec<String> = sqlx::query_scalar(
            "WITH visible AS (SELECT e.id,e.payload FROM events e JOIN runs r ON r.id=e.run_id
             WHERE e.run_id=? OR (? AND r.local_history=1))
             SELECT payload FROM visible WHERE id > COALESCE((SELECT MAX(id) FROM visible WHERE payload IS NULL),0)
             ORDER BY id DESC LIMIT ?",
        )
        .bind(self.run)
        .bind(self.local_history)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .rev()
            .map(|row| serde_json::from_str(row))
            .collect::<Result<_, _>>()?)
    }

    /// Row counts and the oldest stored observation (whole file, all runs).
    pub async fn stats(&self) -> Result<Stats, Error> {
        let count = |sql: &'static str| async move { sqlx::query_scalar::<_, i64>(sql).fetch_one(&self.pool).await };
        let events = count("SELECT COUNT(*) FROM events WHERE payload IS NOT NULL").await?;
        let zone_counts = count("SELECT COUNT(*) FROM zone_counts").await?;
        let grid_frames = count("SELECT COUNT(*) FROM grid_frames").await?;
        // The oldest stored count or grid; with none left (expired or never taken) the first run.
        let oldest: Option<String> = sqlx::query_scalar(
            "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', COALESCE(
               (SELECT MIN(captured_at) FROM (SELECT captured_at FROM zone_counts UNION ALL SELECT captured_at FROM grid_frames)),
               (SELECT MIN(started_at) FROM runs)), 'unixepoch')",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(Stats {
            events: events as u64,
            zone_counts: zone_counts as u64,
            grid_frames: grid_frames as u64,
            oldest,
        })
    }

    /// Database file plus its write-ahead log, in bytes (0 for an in-memory database).
    pub fn size_bytes(&self) -> u64 {
        let wal = {
            let mut p = self.path.clone().into_os_string();
            p.push("-wal");
            PathBuf::from(p)
        };
        [self.path.as_path(), wal.as_path()]
            .iter()
            .filter_map(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .sum()
    }
}

async fn expire(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), sqlx::Error> {
    for table in ["zone_counts", "grid_frames"] {
        sqlx::query(&format!(
            "DELETE FROM {table} WHERE captured_at < unixepoch('now','-{RETENTION_DAYS} days')"
        ))
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(text: &str) -> HistoryEvent {
        HistoryEvent {
            t: 1.,
            clock: "12:00:01".into(),
            text: text.into(),
            kind: "check".into(),
            passage_los: None,
            entrance_los: None,
            task_check: None,
        }
    }

    async fn memory() -> Archive {
        Archive::open(Path::new(":memory:"), true).await.unwrap()
    }

    #[tokio::test]
    async fn raw_observation_tables_exist_and_do_not_store_people_or_images() {
        let db = memory().await;
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_schema WHERE type='table' AND name IN ('zone_counts','grid_frames') ORDER BY name",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert_eq!(tables, ["grid_frames", "zone_counts"]);
        for table in tables {
            let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
                .bind(table)
                .fetch_all(&db.pool)
                .await
                .unwrap();
            assert!(columns.iter().any(|s| s == "captured_at"));
            assert!(
                !columns
                    .iter()
                    .any(|s| matches!(s.as_str(), "people" | "image" | "video"))
            );
        }
    }

    #[tokio::test]
    async fn retry_does_not_duplicate_and_reset_starts_a_new_timeline() {
        let db = memory().await;
        let mut entry = Entry {
            seq: 1,
            event: Some(event("test")),
        };
        for _ in 0..2 {
            db.append(std::slice::from_ref(&entry), &[]).await.unwrap();
        }
        assert_eq!(db.history(500).await.unwrap().len(), 1);
        entry.seq = 2;
        entry.event = None;
        db.append(&[entry], &[]).await.unwrap();
        assert!(db.history(500).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn schema_applies_twice_and_keeps_rows() {
        let dir = std::env::temp_dir().join(format!("flowline-store-{}-twice", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.sqlite3");
        let first = Archive::open(&path, true).await.unwrap();
        first
            .append(
                &[Entry {
                    seq: 1,
                    event: Some(event("kept")),
                }],
                &[],
            )
            .await
            .unwrap();
        drop(first);
        // Re-opening re-runs the same CREATE ... IF NOT EXISTS script on a populated file.
        let second = Archive::open(&path, true).await.unwrap();
        let h = second.history(10).await.unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].text, "kept");
        assert!(second.size_bytes() > 0);
        drop(second);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn retention_deletes_old_counts_and_grids_but_not_events() {
        let db = memory().await;
        let rec = proto::ZoneRecord {
            zone: "passage".into(),
            ..sim::Sim::new(
                space::Space::demo_concourse(),
                sim::Controls::for_space(&space::Space::demo_concourse()),
            )
            .snapshot()
            .records
            .remove(0)
        };
        let heat = sim::Heat {
            cell_m: 0.5,
            cols: 1,
            rows: 1,
            values: vec![0.0],
        };
        let sample = |seq| Sample {
            seq,
            sim_s: seq as f64,
            records: vec![rec.clone()],
            heat: Some(heat.clone()),
        };
        db.append(
            &[Entry {
                seq: 1,
                event: Some(event("old but small")),
            }],
            &[sample(1), sample(2)],
        )
        .await
        .unwrap();
        // Age sample 1 beyond retention; the next append with samples expires it.
        for table in ["zone_counts", "grid_frames"] {
            sqlx::query(&format!(
                "UPDATE {table} SET captured_at = unixepoch('now','-31 days') WHERE seq = 1"
            ))
            .execute(&db.pool)
            .await
            .unwrap();
        }
        let before = db.stats().await.unwrap();
        assert_eq!((before.zone_counts, before.grid_frames), (2, 2));
        db.append(&[], &[sample(3)]).await.unwrap();
        let after = db.stats().await.unwrap();
        assert_eq!(
            (after.zone_counts, after.grid_frames),
            (2, 2),
            "seq 1 gone, seq 3 added"
        );
        let left: Vec<i64> = sqlx::query_scalar("SELECT seq FROM zone_counts ORDER BY seq")
            .fetch_all(&db.pool)
            .await
            .unwrap();
        assert_eq!(left, [2, 3]);
        assert_eq!(after.events, 1);
        assert!(after.oldest.is_some());
    }

    #[tokio::test]
    async fn event_with_extra_fields_round_trips_as_json() {
        let db = memory().await;
        let mut e = event("route check");
        e.kind = "done".into();
        e.passage_los = Some(proto::Los::C);
        e.task_check = Some(sim::TaskRouteCheck {
            task_ids: vec![3, 4],
            checked_at: "12:01:05".into(),
            passage: Some(proto::Grade {
                density: 1.5,
                los: proto::Los::D,
                worst_x: Some(3.0),
            }),
            entrance: None,
        });
        db.append(
            &[Entry {
                seq: 1,
                event: Some(e.clone()),
            }],
            &[],
        )
        .await
        .unwrap();
        let back = db.history(10).await.unwrap().remove(0);
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&e).unwrap());
        assert_eq!(back.task_check.unwrap().task_ids, [3, 4]);
    }

    #[tokio::test]
    async fn rooms_do_not_see_local_runs_and_reopen_restores_local_ones() {
        let dir = std::env::temp_dir().join(format!("flowline-store-{}-rooms", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("r.sqlite3");
        let local = Archive::open(&path, true).await.unwrap();
        local
            .append(
                &[Entry {
                    seq: 1,
                    event: Some(event("local")),
                }],
                &[],
            )
            .await
            .unwrap();
        drop(local);
        let room = Archive::open(&path, false).await.unwrap();
        assert!(room.history(10).await.unwrap().is_empty());
        drop(room);
        let local = Archive::open(&path, true).await.unwrap();
        assert_eq!(local.history(10).await.unwrap().len(), 1);
        drop(local);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
