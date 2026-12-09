//! Local SQLite archive. Only server-side, never linked into the browser simulator.
use sim::HistoryEvent;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// Entries carry a per-run sequence so retrying a committed batch cannot duplicate it.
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

pub struct Archive {
    pool: sqlx::SqlitePool,
    run: i64,
    local_history: bool,
}

impl Archive {
    pub async fn open(path: &Path, local_history: bool) -> Result<Self, Error> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        let mut tx = pool.begin().await?;
        sqlx::raw_sql(include_str!("../migrations/001_archive.sql"))
            .execute(&mut *tx)
            .await?;
        expire(&mut tx).await?;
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
        })
    }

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
}

async fn expire(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), sqlx::Error> {
    for stmt in [
        "DELETE FROM zone_counts WHERE captured_at < unixepoch('now','-30 days')",
        "DELETE FROM grid_frames WHERE captured_at < unixepoch('now','-30 days')",
    ] {
        sqlx::query(stmt).execute(&mut **tx).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn raw_observation_tables_exist_and_do_not_store_people_or_images() {
        let db = Archive::open(Path::new(":memory:"), true).await.unwrap();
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
        let db = Archive::open(Path::new(":memory:"), true).await.unwrap();
        let mut entry = Entry {
            seq: 1,
            event: Some(HistoryEvent {
                t: 1.,
                clock: "12:00:01".into(),
                text: "test".into(),
                kind: "check".into(),
                passage_los: None,
                entrance_los: None,
                task_check: None,
            }),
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
}
