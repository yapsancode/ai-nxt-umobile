//! The history store: one JSON summary per site and day under `data/history/<site>/<date>.json`.
//!
//! Days come from two places: the live sim writes one at the end of its clock day, and the generator
//! (`cloud gen-history`, see `synth.rs`) produces SYNTHETIC days from seeded runs. Every generated file
//! says `"synthetic": true`, and the read API passes that through so the UI can say so.
//! Reads are plain files, so the store needs no lock and survives a restart.

mod recorder;
pub(crate) mod synth;

pub use recorder::Recorder;
pub use synth::run_cli;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Minutes in one history window.
pub const WINDOW_MIN: u32 = 15;

/// One site-day (contract `DaySummary`). Arrays are per 15-minute window from `start`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DaySummary {
    pub site: String,
    /// `YYYY-MM-DD`
    pub date: String,
    /// `mon`..`sun`
    pub weekday: String,
    /// True when the day was generated, not recorded from a live run.
    pub synthetic: bool,
    /// `generated` or `live_sim`.
    pub source: String,
    #[serde(default)]
    pub seed: Option<u64>,
    /// Clock time of the first window, `HH:MM`.
    pub start: String,
    pub window_min: u32,
    /// People who joined a checkout line, per window.
    #[serde(rename = "arrivals_15min")]
    pub arrivals_per_15: Vec<u32>,
    pub arrivals: u32,
    pub served: u32,
    #[serde(rename = "mean_wait_s")]
    pub wait_mean_s: f64,
    #[serde(rename = "p90_wait_s")]
    pub wait_p90_s: f64,
    #[serde(rename = "peak_line")]
    pub peak_queue: u32,
    /// Clock time of the first window with the peak line, `HH:MM`.
    #[serde(rename = "peak_time")]
    pub peak_at: String,
    /// Minutes the walkway was crowded or blocked (LOS D or worse).
    pub walkway_blocked_min: f64,
    /// Mean seconds a checkout spent per customer.
    pub service_mean_s: f64,
    /// Staffed checkouts open, per window.
    #[serde(rename = "staffing_15min")]
    pub staffing_per_15: Vec<u32>,
}

// ---------------------------------------------------------------- dates

const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const FULL_NAMES: [&str; 7] = [
    "sunday",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
];

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `YYYY-MM-DD` to days since 1970-01-01; `None` unless it is a real date.
pub fn parse_date(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    let days = days_from_civil(y, m, d);
    (civil_from_days(days) == (y, m, d)).then_some(days)
}

pub fn format_date(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `mon`..`sun` for a `YYYY-MM-DD` date.
pub fn weekday_of(date: &str) -> Option<&'static str> {
    parse_date(date).map(|d| WEEKDAYS[(d + 4).rem_euclid(7) as usize])
}

/// Today's date in UTC.
pub fn today() -> String {
    crate::auth::iso_now()[..10].to_string()
}

/// Which days a query wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DayFilter {
    Any,
    /// One of `mon`..`sun`.
    One(&'static str),
    Weekdays,
    Weekend,
}

impl DayFilter {
    /// `wed`, `Wednesday`, `weekday`, `weekend` (case-insensitive); empty = any day.
    pub fn parse(s: &str) -> Option<DayFilter> {
        let s = s.trim().to_lowercase();
        match s.as_str() {
            "" | "any" | "all" => Some(DayFilter::Any),
            "weekday" | "weekdays" => Some(DayFilter::Weekdays),
            "weekend" | "weekends" => Some(DayFilter::Weekend),
            // `wed`, `wednes`, `wednesday`: a prefix of at least 3 letters of the full name
            _ => WEEKDAYS
                .iter()
                .zip(FULL_NAMES)
                .find(|(_, full)| s.len() >= 3 && full.starts_with(&s))
                .map(|(w, _)| DayFilter::One(w)),
        }
    }

    pub fn matches(&self, weekday: &str) -> bool {
        match self {
            DayFilter::Any => true,
            DayFilter::One(w) => *w == weekday,
            DayFilter::Weekdays => !matches!(weekday, "sat" | "sun"),
            DayFilter::Weekend => matches!(weekday, "sat" | "sun"),
        }
    }

    pub fn words(&self) -> String {
        match self {
            DayFilter::Any => "any day".into(),
            DayFilter::One(w) => w.to_string(),
            DayFilter::Weekdays => "weekday".into(),
            DayFilter::Weekend => "weekend".into(),
        }
    }
}

pub fn clock_label(minutes: u32) -> String {
    format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

fn parse_clock(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
}

/// A site id is safe as a folder name.
pub fn site_ok(site: &str) -> bool {
    !site.is_empty() && site.len() <= 64 && site.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// ---------------------------------------------------------------- profile

/// Mean arrivals per window over the days that match (contract `HistoryProfile`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Profile {
    pub site: String,
    pub weekday: String,
    pub days_used: usize,
    /// True if any day used is synthetic.
    pub synthetic: bool,
    pub dates: Vec<String>,
    /// Clock time of the first window.
    pub start: String,
    pub window_min: u32,
    #[serde(rename = "arrivals_15min")]
    pub mean_arrivals_per_15: Vec<f64>,
    /// Mean people per day (sum of the windows).
    pub mean_total: f64,
}

/// Average the days' arrivals window by window on the clock (days may start at different times).
pub fn profile_of(site: &str, filter: &DayFilter, days: &[DaySummary]) -> Profile {
    let starts: Vec<u32> = days.iter().filter_map(|d| parse_clock(&d.start)).collect();
    let first = starts.iter().copied().min().unwrap_or(0) / WINDOW_MIN;
    let last = days
        .iter()
        .filter_map(|d| parse_clock(&d.start).map(|s| s / WINDOW_MIN + d.arrivals_per_15.len() as u32))
        .max()
        .unwrap_or(first);
    let n = (last - first) as usize;
    let mut sum = vec![0.0; n];
    let mut cnt = vec![0u32; n];
    for d in days {
        let Some(s) = parse_clock(&d.start) else { continue };
        for (i, a) in d.arrivals_per_15.iter().enumerate() {
            let k = (s / WINDOW_MIN) as usize + i - first as usize;
            sum[k] += f64::from(*a);
            cnt[k] += 1;
        }
    }
    let mean: Vec<f64> = sum
        .iter()
        .zip(&cnt)
        .map(|(s, c)| {
            if *c == 0 {
                0.0
            } else {
                ((s / f64::from(*c)) * 10.0).round() / 10.0
            }
        })
        .collect();
    let total = (mean.iter().sum::<f64>() * 10.0).round() / 10.0;
    Profile {
        site: site.to_string(),
        weekday: filter.words(),
        days_used: days.len(),
        synthetic: days.iter().any(|d| d.synthetic),
        dates: days.iter().map(|d| d.date.clone()).collect(),
        start: clock_label(first * WINDOW_MIN),
        window_min: WINDOW_MIN,
        mean_arrivals_per_15: mean,
        mean_total: total,
    }
}

// ---------------------------------------------------------------- the store

#[derive(Clone, Debug)]
pub struct HistoryStore {
    dir: PathBuf,
}

impl HistoryStore {
    pub fn new(dir: impl Into<PathBuf>) -> HistoryStore {
        HistoryStore { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, site: &str, date: &str) -> PathBuf {
        self.dir.join(site).join(format!("{date}.json"))
    }

    /// Write one day (through a temporary file). A live day never replaces a synthetic one.
    pub fn write(&self, day: &DaySummary) -> Result<PathBuf, String> {
        if !site_ok(&day.site) || parse_date(&day.date).is_none() {
            return Err("bad site or date".into());
        }
        let path = self.file(&day.site, &day.date);
        if !day.synthetic
            && let Ok(old) = std::fs::read_to_string(&path)
            && serde_json::from_str::<DaySummary>(&old).is_ok_and(|d| d.synthetic)
        {
            return Err(format!(
                "{} already holds a synthetic day; not replacing it",
                path.display()
            ));
        }
        std::fs::create_dir_all(path.parent().unwrap_or(&self.dir)).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(day).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// Days of a site between `from` and `to` (inclusive, `YYYY-MM-DD`), oldest first. Files that
    /// do not read are skipped.
    pub fn days(&self, site: &str, from: Option<&str>, to: Option<&str>, filter: &DayFilter) -> Vec<DaySummary> {
        if !site_ok(site) {
            return Vec::new();
        }
        let Ok(rd) = std::fs::read_dir(self.dir.join(site)) else {
            return Vec::new();
        };
        let mut out: Vec<DaySummary> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .filter_map(|t| serde_json::from_str::<DaySummary>(&t).ok())
            .filter(|d| parse_date(&d.date).is_some())
            .filter(|d| from.is_none_or(|f| d.date.as_str() >= f) && to.is_none_or(|t| d.date.as_str() <= t))
            .filter(|d| filter.matches(&d.weekday))
            .collect();
        out.sort_by(|a, b| a.date.cmp(&b.date));
        out
    }

    #[cfg(test)]
    pub fn profile(&self, site: &str, filter: &DayFilter) -> Profile {
        profile_of(site, filter, &self.days(site, None, None, filter))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn day(site: &str, date: &str, synthetic: bool, arrivals: &[u32]) -> DaySummary {
        DaySummary {
            site: site.into(),
            date: date.into(),
            weekday: weekday_of(date).unwrap().into(),
            synthetic,
            source: if synthetic { "generated" } else { "live_sim" }.into(),
            seed: None,
            start: "09:00".into(),
            window_min: 15,
            arrivals_per_15: arrivals.to_vec(),
            arrivals: arrivals.iter().sum(),
            served: arrivals.iter().sum(),
            wait_mean_s: 30.0,
            wait_p90_s: 60.0,
            peak_queue: 4,
            peak_at: "09:15".into(),
            walkway_blocked_min: 0.0,
            service_mean_s: 10.0,
            staffing_per_15: vec![1; arrivals.len()],
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("flowline-hist-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn dates_and_weekdays() {
        // 2026-12-09 is a Wednesday; 1970-01-01 a Thursday; leap day exists, 2026-02-29 does not
        assert_eq!(weekday_of("2026-12-09"), Some("wed"));
        assert_eq!(weekday_of("1970-01-01"), Some("thu"));
        assert_eq!(weekday_of("2024-02-29"), Some("thu"));
        assert!(parse_date("2026-02-29").is_none());
        assert!(parse_date("2026-13-01").is_none());
        assert!(parse_date("../../etc").is_none());
        assert_eq!(format_date(parse_date("2026-12-09").unwrap() - 9), "2026-11-30");
    }

    #[test]
    fn day_filters_parse_names_and_groups() {
        assert_eq!(DayFilter::parse("Wednesday"), Some(DayFilter::One("wed")));
        assert_eq!(DayFilter::parse("wed"), Some(DayFilter::One("wed")));
        assert_eq!(DayFilter::parse("weekend"), Some(DayFilter::Weekend));
        assert_eq!(DayFilter::parse(""), Some(DayFilter::Any));
        assert_eq!(DayFilter::parse("someday"), None);
        assert_eq!(DayFilter::parse("we"), None);
        assert!(DayFilter::Weekdays.matches("fri") && !DayFilter::Weekdays.matches("sun"));
    }

    #[test]
    fn store_round_trips_filters_and_profiles() {
        let dir = tmp("store");
        let store = HistoryStore::new(&dir);
        // 2026-12-02 and 2026-12-09 are Wednesdays, 2026-12-08 a Tuesday
        for (date, a) in [
            ("2026-12-02", [10u32, 20, 30]),
            ("2026-12-09", [20, 40, 50]),
            ("2026-12-08", [1, 1, 1]),
        ] {
            store.write(&day("demo-concourse", date, true, &a)).unwrap();
        }
        let wed = store.days("demo-concourse", None, None, &DayFilter::One("wed"));
        assert_eq!(wed.len(), 2);
        assert_eq!(wed[0].date, "2026-12-02");
        let ranged = store.days(
            "demo-concourse",
            Some("2026-12-05"),
            Some("2026-12-08"),
            &DayFilter::Any,
        );
        assert_eq!(ranged.len(), 1);
        let p = store.profile("demo-concourse", &DayFilter::One("wed"));
        assert_eq!(p.days_used, 2);
        assert!(p.synthetic);
        assert_eq!(p.mean_arrivals_per_15, vec![15.0, 30.0, 40.0]);
        assert_eq!(p.mean_total, 85.0);
        assert_eq!(p.start, "09:00");
        // unknown site and path tricks read nothing
        assert!(store.days("nope", None, None, &DayFilter::Any).is_empty());
        assert!(store.days("../x", None, None, &DayFilter::Any).is_empty());
        assert_eq!(store.profile("nope", &DayFilter::Any).days_used, 0);
        // a live day never replaces a synthetic one
        assert!(store.write(&day("demo-concourse", "2026-12-09", false, &[1])).is_err());
        assert!(store.write(&day("../x", "2026-12-09", true, &[1])).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn profile_aligns_days_that_start_at_different_times() {
        let mut a = day("s", "2026-12-09", false, &[10, 10]);
        a.start = "09:30".into();
        let b = day("s", "2026-12-02", false, &[30, 30]);
        let p = profile_of("s", &DayFilter::Any, &[a, b]);
        assert_eq!(p.start, "09:00");
        assert_eq!(p.mean_arrivals_per_15, vec![30.0, 30.0, 10.0, 10.0]);
    }
}
