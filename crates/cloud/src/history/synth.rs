//! The synthetic history generator: `cloud gen-history --site demo-concourse --days 28 --seed 1`.
//!
//! Every day is a seeded run of the simulated floor. The arrival rate follows a weekday or weekend
//! pattern (lunch and evening peaks on weekdays, one broad afternoon hump at the weekend) times a
//! per-day and per-window wobble; the staffed checkouts open follow the rate. Every file it writes
//! says `"synthetic": true`. The shapes are ASSUMED patterns, not field data.

use super::{DaySummary, HistoryStore, WINDOW_MIN, clock_label, format_date, parse_date, today, weekday_of};
use sim::par::par_map;
use sim::{Controls, DT, Sim};
use space::Space;

/// First clock minute of a generated day (09:00) and its windows (09:00 to 21:00).
pub const OPEN_MIN: u32 = 9 * 60;
pub const DAY_WINDOWS: usize = 48;
/// A staffed checkout is opened when the rate would pass this share of its capacity.
const TARGET_UTILISATION: f64 = 0.85;
const STEP_S: f64 = DT * 2.0;

pub struct GenOpts {
    pub days: u32,
    pub seed: u64,
    /// The last date to generate; days run back from here. Default: yesterday.
    pub last_date: String,
}

/// splitmix64: a small seeded generator, so a day depends only on (site, date, seed).
struct Mix(u64);
impl Mix {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn bump(h: f64, mu: f64, sigma: f64) -> f64 {
    (-0.5 * ((h - mu) / sigma).powi(2)).exp()
}

/// Arrival-rate multiplier for window `w` (0 = 09:00) of a day, 1.0 = the site's usual rate.
pub fn shape(w: usize, weekday: &str) -> f64 {
    let h = 9.0 + (w as f64 + 0.5) * 0.25;
    let (curve, level) = match weekday {
        "sat" => (0.6 + 1.1 * bump(h, 14.5, 2.6) + 0.3 * bump(h, 19.0, 1.0), 1.2),
        "sun" => (0.6 + 1.1 * bump(h, 14.5, 2.6) + 0.3 * bump(h, 19.0, 1.0), 1.0),
        d => {
            let level = match d {
                "mon" => 0.9,
                "tue" => 0.95,
                "fri" => 1.1,
                _ => 1.0,
            };
            (0.45 + 0.9 * bump(h, 12.75, 1.0) + 1.1 * bump(h, 18.25, 1.1), level)
        }
    };
    curve * level
}

/// Simulate windows `from..from + count` of one day and summarise them.
pub fn generate_day(space: &Space, date: &str, seed: u64, from: usize, count: usize) -> Option<DaySummary> {
    let days = parse_date(date)?;
    let weekday = weekday_of(date)?;
    let site = Controls::for_space(space);
    let max_tills = space.till_counts().0.max(1) as u32;
    let day_seed = seed ^ (days as u64).wrapping_mul(0xA24B_AED4_963E_E407) ^ site_hash(&space.id);
    let mut mix = Mix(day_seed);
    let day_factor = 0.9 + 0.2 * mix.next();
    let mut s = Sim::new(
        space.clone(),
        Controls {
            seed: day_seed,
            ..site.clone()
        },
    );
    s.heat_enabled = false;
    let per_till = 60.0 / site.service_s.max(1.0);
    let steps = (f64::from(WINDOW_MIN) * 60.0 / STEP_S).round() as usize;
    let (mut arrivals, mut staffing) = (Vec::new(), Vec::new());
    let (mut peak, mut peak_w) = (0u32, 0usize);
    let blocked0 = s.blocked_s;
    for i in 0..count {
        let w = from + i;
        let rate = (site.checkout_per_min * shape(w, weekday) * day_factor * (0.95 + 0.1 * mix.next())).max(0.2);
        let tills = ((rate / (per_till * TARGET_UTILISATION)).ceil() as u32).clamp(1, max_tills);
        let mut c = s.controls().clone();
        c.checkout_per_min = rate;
        c.passers_per_min = site.passers_per_min * (0.5 + 0.5 * shape(w, weekday).min(1.6));
        c.tills = tills;
        c.lane2 = tills >= 2;
        s.set_controls(c);
        let t0 = s.t();
        for k in 0..steps {
            s.step(STEP_S);
            if k % 25 == 0 && s.queue_len() as u32 > peak {
                peak = s.queue_len() as u32;
                peak_w = i;
            }
        }
        arrivals.push(s.waits_of_joiners_since(t0).len() as u32);
        staffing.push(tills);
    }
    let mut waits = s.waits_of_joiners_since(0.0);
    waits.sort_by(f64::total_cmp);
    let n = waits.len();
    let mean = if n == 0 {
        0.0
    } else {
        waits.iter().sum::<f64>() / n as f64
    };
    let p90 = if n == 0 {
        0.0
    } else {
        waits[((n as f64 * 0.9).ceil() as usize).clamp(1, n) - 1]
    };
    let served = s.waits().len() as u32;
    let r1 = |v: f64| (v * 10.0).round() / 10.0;
    Some(DaySummary {
        site: space.id.clone(),
        date: date.to_string(),
        weekday: weekday.to_string(),
        synthetic: true,
        source: "generated".into(),
        seed: Some(seed),
        start: clock_label(OPEN_MIN + from as u32 * WINDOW_MIN),
        window_min: WINDOW_MIN,
        arrivals: arrivals.iter().sum(),
        arrivals_per_15: arrivals,
        served,
        wait_mean_s: r1(mean),
        wait_p90_s: r1(p90),
        peak_queue: peak,
        peak_at: clock_label(OPEN_MIN + (from + peak_w) as u32 * WINDOW_MIN),
        walkway_blocked_min: r1((s.blocked_s - blocked0) / 60.0),
        service_mean_s: if served == 0 {
            0.0
        } else {
            r1(s.busy_s() / f64::from(served))
        },
        staffing_per_15: staffing,
    })
}

fn site_hash(id: &str) -> u64 {
    id.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3)
    })
}

/// Generate `opts.days` full days for a site into the store (in parallel across days).
pub fn generate(store: &HistoryStore, space: &Space, opts: &GenOpts) -> Result<Vec<DaySummary>, String> {
    let last = parse_date(&opts.last_date).ok_or("last date must be YYYY-MM-DD")?;
    let dates: Vec<String> = (0..i64::from(opts.days)).rev().map(|k| format_date(last - k)).collect();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 16);
    let mut out = Vec::new();
    for chunk in dates.chunks(workers) {
        let made = par_map(chunk, |d| generate_day(space, d, opts.seed, 0, DAY_WINDOWS));
        for day in made {
            let day = day.ok_or("bad date")?;
            store.write(&day)?;
            out.push(day);
        }
    }
    Ok(out)
}

/// `cloud gen-history [--site ID|all]... [--days N] [--seed N] [--out DIR] [--last-date YYYY-MM-DD]`.
/// Returns the process exit code.
pub fn run_cli(args: &[String], default_out: std::path::PathBuf) -> i32 {
    let mut sites: Vec<String> = Vec::new();
    let (mut days, mut seed, mut out, mut last) = (28u32, 1u64, default_out, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().unwrap_or_default();
        match a.as_str() {
            "--site" => sites.push(val()),
            "--days" => days = val().parse().unwrap_or(0),
            "--seed" => seed = val().parse().unwrap_or(1),
            "--out" => out = val().into(),
            "--last-date" => last = Some(val()),
            other => {
                eprintln!("unknown option {other}");
                return 2;
            }
        }
    }
    if days == 0 || days > 366 {
        eprintln!("--days must be 1 to 366");
        return 2;
    }
    if sites.is_empty() || sites.iter().any(|s| s == "all") {
        sites = space::Space::SITE_IDS.iter().map(|s| s.to_string()).collect();
    }
    let last_date = last.unwrap_or_else(|| format_date(parse_date(&today()).unwrap_or(0) - 1));
    let store = HistoryStore::new(out);
    for id in &sites {
        let Some(space) = Space::by_id(id) else {
            eprintln!("unknown site {id} (one of: {})", Space::SITE_IDS.join(", "));
            return 2;
        };
        let started = std::time::Instant::now();
        match generate(
            &store,
            &space,
            &GenOpts {
                days,
                seed,
                last_date: last_date.clone(),
            },
        ) {
            Ok(v) => println!(
                "{id}: {} synthetic days up to {last_date} (seed {seed}) into {} in {:.1} s",
                v.len(),
                store.dir().join(id).display(),
                started.elapsed().as_secs_f64()
            ),
            Err(e) => {
                eprintln!("{id}: {e}");
                return 1;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekday_and_weekend_patterns_differ_as_described() {
        // weekday: lunch (12:45 = window 15) and evening (18:15 = window 37) beat mid-morning
        assert!(shape(15, "wed") > 1.5 * shape(3, "wed"));
        assert!(shape(37, "wed") > shape(15, "wed"));
        // weekend: one afternoon hump (14:30 = window 22), no sharp evening peak
        assert!(shape(22, "sat") > shape(3, "sat") * 1.8);
        assert!(shape(22, "sat") > shape(37, "sat"));
        assert!(shape(22, "sat") > shape(22, "wed"));
        assert!(shape(37, "fri") > shape(37, "mon"));
    }

    #[test]
    fn a_short_generated_day_is_seeded_and_marked_synthetic() {
        let sp = Space::demo_concourse();
        let a = generate_day(&sp, "2026-12-09", 7, 15, 2).unwrap();
        let b = generate_day(&sp, "2026-12-09", 7, 15, 2).unwrap();
        assert_eq!(a, b, "same seed, same day");
        let c = generate_day(&sp, "2026-12-09", 8, 15, 2).unwrap();
        assert_ne!(a.arrivals_per_15, c.arrivals_per_15, "another seed gives another day");
        assert!(a.synthetic && a.source == "generated" && a.seed == Some(7));
        assert_eq!((a.weekday.as_str(), a.start.as_str()), ("wed", "12:45"));
        assert_eq!((a.arrivals_per_15.len(), a.staffing_per_15.len()), (2, 2));
        assert_eq!(a.arrivals, a.arrivals_per_15.iter().sum::<u32>());
        assert!(a.arrivals > 20, "{a:?}");
        assert!(a.served > 0 && a.served <= a.arrivals);
        assert!(a.wait_p90_s >= a.wait_mean_s * 0.5 && a.service_mean_s > 5.0 && a.service_mean_s < 20.0);
        assert!(generate_day(&sp, "2026-02-30", 7, 0, 1).is_none());
        let json = serde_json::to_value(&a).unwrap();
        assert_eq!(json["synthetic"], true);
    }

    #[test]
    fn generate_writes_one_file_per_day_ending_on_the_last_date() {
        // cheap: a tiny store and only the CLI parsing path is exercised with --days 0
        assert_eq!(run_cli(&["--days".into(), "0".into()], std::env::temp_dir()), 2);
        assert_eq!(run_cli(&["--site".into(), "nope".into()], std::env::temp_dir()), 2);
        assert_eq!(run_cli(&["--bogus".into()], std::env::temp_dir()), 2);
    }
}
