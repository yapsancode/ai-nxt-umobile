//! The live recorder: watches the running sim and, when its clock day ends, summarises it as a
//! `DaySummary` (`source: live_sim`, `synthetic: false`) for the history store.
//!
//! The sim starts at 12:00, so its first day is the afternoon and evening only. A scenario reset or a
//! site change restarts the clock; the half-recorded day is dropped (nothing is written).

use super::{DaySummary, WINDOW_MIN, clock_label, today, weekday_of};
use sim::Sim;

/// The sim's scenario starts at 12:00 on its clock.
const START_CLOCK_MIN: u32 = 12 * 60;
/// Seconds of sim time from the start until the clock reaches 24:00.
const FIRST_DAY_END_S: f64 = 12.0 * 3600.0;
const DAY_S: f64 = 24.0 * 3600.0;
/// A day with fewer windows than this is not worth a file.
const MIN_WINDOWS: usize = 8;

#[derive(Default)]
struct Window {
    arrivals: u32,
    tills: u32,
}

pub struct Recorder {
    /// Sim time the first clock day ends, and the length of a day (both overridable for tests).
    first_end: f64,
    day_s: f64,
    started: bool,
    /// Sim time the current day ends.
    day_end_t: f64,
    /// Sim time the current window started, and when the day began.
    window_t0: f64,
    day_t0: f64,
    windows: Vec<Window>,
    last_t: f64,
    peak: u32,
    peak_w: usize,
    blocked0: f64,
    busy0: f64,
    served0: usize,
    tills_now: u32,
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder::with_day(FIRST_DAY_END_S, DAY_S)
    }
}

impl Recorder {
    /// A recorder whose first day ends at sim time `first_end` and whose days last `day_s`
    /// (tests use a short day).
    pub fn with_day(first_end: f64, day_s: f64) -> Recorder {
        Recorder {
            first_end,
            day_s,
            started: false,
            day_end_t: first_end,
            window_t0: 0.0,
            day_t0: 0.0,
            windows: Vec::new(),
            last_t: 0.0,
            peak: 0,
            peak_w: 0,
            blocked0: 0.0,
            busy0: 0.0,
            served0: 0,
            tills_now: 1,
        }
    }

    /// Start a fresh day at the sim's current time; it ends at the next clock-day boundary.
    fn begin(&mut self, sim: &Sim) {
        let t = sim.t();
        self.started = true;
        self.day_end_t = if t < self.first_end {
            self.first_end
        } else {
            self.first_end + ((t - self.first_end) / self.day_s).floor() * self.day_s + self.day_s
        };
        self.window_t0 = t;
        self.day_t0 = t;
        self.windows.clear();
        self.last_t = t;
        self.peak = 0;
        self.peak_w = 0;
        self.blocked0 = sim.blocked_s;
        self.busy0 = sim.busy_s();
        self.served0 = sim.waits().len();
        self.tills_now = sim.lanes_open();
    }

    /// Look at the floor. Returns the finished day when the clock day just ended.
    pub fn observe(&mut self, sim: &Sim) -> Option<DaySummary> {
        let t = sim.t();
        if !self.started || t < self.last_t {
            // first look, or the clock went back (a reset or a new site: that half day is dropped)
            self.begin(sim);
            return None;
        }
        self.last_t = t;
        let q = sim.queue_len() as u32;
        if q > self.peak {
            self.peak = q;
            self.peak_w = self.windows.len();
        }
        self.tills_now = self.tills_now.max(sim.lanes_open());
        let win_s = f64::from(WINDOW_MIN) * 60.0;
        while t - self.window_t0 >= win_s {
            self.windows.push(Window {
                arrivals: sim.waits_of_joiners_since(self.window_t0).len() as u32,
                tills: self.tills_now,
            });
            self.window_t0 += win_s;
            self.tills_now = sim.lanes_open();
        }
        if t >= self.day_end_t {
            // the last window is usually a hair short of 15 minutes: keep it when it is more than half
            if t - self.window_t0 >= win_s / 2.0 {
                self.windows.push(Window {
                    arrivals: sim.waits_of_joiners_since(self.window_t0).len() as u32,
                    tills: self.tills_now,
                });
            }
            let day = (self.windows.len() >= MIN_WINDOWS).then(|| self.summary(sim));
            self.begin(sim);
            return day;
        }
        None
    }

    fn summary(&self, sim: &Sim) -> DaySummary {
        let mut waits = sim.waits_of_joiners_since(self.day_t0);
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
        let served = (sim.waits().len() - self.served0.min(sim.waits().len())) as u32;
        let r1 = |v: f64| (v * 10.0).round() / 10.0;
        let date = today();
        let first_min = START_CLOCK_MIN + ((self.day_t0 / 60.0) as u32 / WINDOW_MIN) * WINDOW_MIN;
        let arrivals: Vec<u32> = self.windows.iter().map(|w| w.arrivals).collect();
        DaySummary {
            site: sim.site_id().to_string(),
            weekday: weekday_of(&date).unwrap_or("mon").to_string(),
            date,
            synthetic: false,
            source: "live_sim".into(),
            seed: Some(sim.controls().seed),
            start: clock_label(first_min % (24 * 60)),
            window_min: WINDOW_MIN,
            arrivals: arrivals.iter().sum(),
            arrivals_per_15: arrivals,
            served,
            wait_mean_s: r1(mean),
            wait_p90_s: r1(p90),
            peak_queue: self.peak,
            peak_at: clock_label((first_min + self.peak_w as u32 * WINDOW_MIN) % (24 * 60)),
            walkway_blocked_min: r1((sim.blocked_s - self.blocked0) / 60.0),
            service_mean_s: if served == 0 {
                0.0
            } else {
                r1((sim.busy_s() - self.busy0) / f64::from(served))
            },
            staffing_per_15: self.windows.iter().map(|w| w.tills).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::{Controls, DT, Preset};

    #[test]
    fn a_finished_clock_day_becomes_a_live_sim_summary() {
        let mut s = Sim::new(space::Space::demo_concourse(), Controls::default());
        s.heat_enabled = false;
        s.apply_preset(Preset::Spot);
        // a two-hour "day" instead of twelve: eight windows
        let mut rec = Recorder::with_day(2.0 * 3600.0, 2.0 * 3600.0);
        let mut day = None;
        for i in 0..(2.0 * 3600.0 / (DT * 2.0)) as usize + 20 {
            s.step(DT * 2.0);
            if i % 50 == 0
                && let Some(d) = rec.observe(&s)
            {
                day = Some(d);
            }
        }
        let d = day.expect("the day ended and was summarised");
        assert!(!d.synthetic && d.source == "live_sim");
        assert_eq!(d.arrivals_per_15.len(), 8);
        assert_eq!(d.staffing_per_15.len(), 8);
        assert_eq!((d.start.as_str(), d.window_min), ("12:00", 15));
        assert!(d.arrivals > 100 && d.served > 100, "{d:?}");
        assert!(d.peak_queue > 0 && d.wait_mean_s > 0.0);
        assert_eq!(d.arrivals, d.arrivals_per_15.iter().sum::<u32>());
    }

    #[test]
    fn a_reset_drops_the_half_recorded_day() {
        let mut s = Sim::new(space::Space::demo_concourse(), Controls::default());
        s.heat_enabled = false;
        let mut rec = Recorder::with_day(3600.0, 3600.0);
        for i in 0..6000 {
            s.step(DT * 2.0);
            if i % 50 == 0 {
                assert!(rec.observe(&s).is_none());
            }
        }
        s.reset();
        assert!(rec.observe(&s).is_none());
        for i in 0..2000 {
            s.step(DT * 2.0);
            if i % 50 == 0 {
                assert!(rec.observe(&s).is_none(), "far from a finished day");
            }
        }
    }
}
