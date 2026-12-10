//! Customer check-ins and members (tables `members`, `checkins`). Times are RFC 3339 UTC text, so
//! they sort as text. The ticket token is never stored; a member is a random id, an optional first
//! name and visit times, nothing else.
use crate::{Archive, Error};

#[derive(Clone, Debug, PartialEq)]
pub struct MemberRow {
    pub id: String,
    pub name: Option<String>,
    pub joined_at: String,
    pub visits: i64,
    pub last_visit: String,
    pub terms: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckinRow {
    pub id: i64,
    pub site: String,
    pub member_id: Option<String>,
    pub created_at: String,
    pub called_at: Option<String>,
    pub entered_at: Option<String>,
    pub status: String,
    pub waited_s: Option<i64>,
    pub terms: Option<String>,
    /// The member's visit number at this check-in (1 = they joined); `None` for a guest.
    pub visit: Option<i64>,
    /// The ticket had to wait for the barrier (it was not called at check-in).
    pub held: bool,
}

/// Check-ins older than this many days are deleted when the file is opened.
pub const CHECKIN_RETENTION_DAYS: u32 = 30;

impl Archive {
    pub async fn member_upsert(&self, m: &MemberRow) -> Result<(), Error> {
        sqlx::query(
            "INSERT INTO members(id,name,joined_at,visits,last_visit,terms) VALUES (?,?,?,?,?,?)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, visits=excluded.visits, last_visit=excluded.last_visit",
        )
        .bind(&m.id)
        .bind(&m.name)
        .bind(&m.joined_at)
        .bind(m.visits)
        .bind(&m.last_visit)
        .bind(&m.terms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Delete the member and clear their id from their check-ins.
    pub async fn member_forget(&self, id: &str) -> Result<(), Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE checkins SET member_id=NULL, visit=NULL WHERE member_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM members WHERE id=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn checkin_upsert(&self, c: &CheckinRow) -> Result<(), Error> {
        sqlx::query(
            "INSERT OR REPLACE INTO checkins(id,site,member_id,created_at,called_at,entered_at,status,waited_s,terms,visit,held)
             VALUES (?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(c.id)
        .bind(&c.site)
        .bind(&c.member_id)
        .bind(&c.created_at)
        .bind(&c.called_at)
        .bind(&c.entered_at)
        .bind(&c.status)
        .bind(c.waited_s)
        .bind(&c.terms)
        .bind(c.visit)
        .bind(c.held)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Set a day's page-open count (absolute).
    pub async fn scans_set(&self, site: &str, day: &str, scans: i64) -> Result<(), Error> {
        sqlx::query("INSERT INTO checkin_days(site,day,scans) VALUES (?,?,?) ON CONFLICT(site,day) DO UPDATE SET scans=excluded.scans")
            .bind(site)
            .bind(day)
            .bind(scans)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// (site, day, scans) for days at or after `since_day` (`YYYY-MM-DD`).
    pub async fn scans_load(&self, since_day: &str) -> Result<Vec<(String, String, i64)>, Error> {
        use sqlx::Row;
        Ok(sqlx::query("SELECT site,day,scans FROM checkin_days WHERE day >= ?")
            .bind(since_day)
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect())
    }

    /// Check-ins held in the file (the last 30 days).
    pub async fn checkin_count(&self) -> Result<u64, Error> {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM checkins")
            .fetch_one(&self.pool)
            .await?;
        Ok(n as u64)
    }

    /// Every member, and the check-ins created at or after `since` (RFC 3339 UTC), oldest first.
    /// Also the next free check-in id.
    pub async fn checkin_load(&self, since: &str) -> Result<(Vec<MemberRow>, Vec<CheckinRow>, i64), Error> {
        use sqlx::Row;
        let members = sqlx::query("SELECT id,name,joined_at,visits,last_visit,terms FROM members")
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|r| MemberRow {
                id: r.get(0),
                name: r.get(1),
                joined_at: r.get(2),
                visits: r.get(3),
                last_visit: r.get(4),
                terms: r.get(5),
            })
            .collect();
        let rows = sqlx::query(
            "SELECT id,site,member_id,created_at,called_at,entered_at,status,waited_s,terms,visit,held
             FROM checkins WHERE created_at >= ? ORDER BY created_at, id",
        )
        .bind(since)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| CheckinRow {
            id: r.get(0),
            site: r.get(1),
            member_id: r.get(2),
            created_at: r.get(3),
            called_at: r.get(4),
            entered_at: r.get(5),
            status: r.get(6),
            waited_s: r.get(7),
            terms: r.get(8),
            visit: r.get(9),
            held: r.get::<i64, _>(10) != 0,
        })
        .collect();
        let next: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(id),0)+1 FROM checkins")
            .fetch_one(&self.pool)
            .await?;
        Ok((members, rows, next))
    }
}

/// This computer's offset from UTC in seconds (SQLite asks the operating system); 0 if it cannot.
pub async fn local_offset_s() -> i64 {
    let Ok(pool) = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
    else {
        return 0;
    };
    sqlx::query_scalar(
        "SELECT CAST(strftime('%s','now','localtime') AS INTEGER) - CAST(strftime('%s','now') AS INTEGER)",
    )
    .fetch_one(&pool)
    .await
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn members_and_checkins_round_trip_and_forget_clears_the_link() {
        let dir = std::env::temp_dir().join(format!("flowline-store-ci-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Archive::open(&dir.join("a.sqlite3"), false).await.unwrap();
        let m = MemberRow {
            id: "abc".into(),
            name: Some("Aina".into()),
            joined_at: "2026-12-10T01:00:00Z".into(),
            visits: 1,
            last_visit: "2026-12-10T01:00:00Z".into(),
            terms: Some("v1".into()),
        };
        db.member_upsert(&m).await.unwrap();
        let c = CheckinRow {
            id: 5,
            site: "demo".into(),
            member_id: Some("abc".into()),
            created_at: "2026-12-10T01:00:00Z".into(),
            called_at: None,
            entered_at: None,
            status: "waiting".into(),
            waited_s: None,
            terms: Some("v1".into()),
            visit: Some(1),
            held: false,
        };
        db.checkin_upsert(&c).await.unwrap();
        let (ms, cs, next) = db.checkin_load("2026-12-10T00:00:00Z").await.unwrap();
        assert_eq!((ms, cs.len(), next), (vec![m], 1, 6));
        db.member_forget("abc").await.unwrap();
        let (ms, cs, _) = db.checkin_load("2026-12-10T00:00:00Z").await.unwrap();
        assert!(ms.is_empty() && cs[0].member_id.is_none() && cs[0].visit.is_none());
        db.scans_set("demo", "2026-12-10", 4).await.unwrap();
        db.scans_set("demo", "2026-12-10", 5).await.unwrap();
        assert_eq!(
            db.scans_load("2026-12-10").await.unwrap(),
            vec![("demo".to_string(), "2026-12-10".to_string(), 5)]
        );
        assert!(db.checkin_load("2026-12-11T00:00:00Z").await.unwrap().1.is_empty());
        db.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_local_offset_is_a_sane_number_of_seconds() {
        assert!(local_offset_s().await.abs() <= 14 * 3600);
    }
}
