//! Simulated edge-to-cloud link (always labelled "simulated" in the dashboard).
//! 5G delivers the newest frame within ~20 ms; crowded Wi-Fi delivers a frame from ~2.5 s ago
//! and loses about 8 % of frames, so every number on screen is visibly older.

use crate::state::{Frame, LinkInfo};
use sim::Link;
use std::collections::VecDeque;

const RING: usize = 20;
/// Frames are built 4 per second, so 10 frames back is ~2.5 s.
const WIFI_LAG_FRAMES: usize = 10;
const WIFI_DROP: f64 = 0.08;

pub struct LinkSim {
    ring: VecDeque<Frame>,
    rng: u64,
}

impl LinkSim {
    pub fn new(seed: u64) -> Self {
        LinkSim {
            ring: VecDeque::with_capacity(RING + 1),
            rng: seed | 1,
        }
    }

    pub fn clear(&mut self) {
        self.ring.clear();
    }

    /// xorshift64*: tiny, deterministic, good enough for jitter.
    fn rand(&mut self) -> f64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let v = self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (v >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Take the live frame, return what the dashboard receives (`None` = dropped on the link).
    pub fn process(&mut self, live: Frame, mode: Link) -> Option<Frame> {
        // Controls that must feel instant (pause, speed, tasks) always come from the live state.
        let (paused, speed, tasks) = (live.paused, live.speed, live.tasks.clone());
        self.ring.push_back(live);
        while self.ring.len() > RING {
            self.ring.pop_front();
        }
        let mut out = match mode {
            Link::FiveG => {
                let latency = 18.0 + 7.0 * self.rand();
                let mut f = self.ring.back()?.clone();
                f.link = LinkInfo {
                    mode,
                    latency_ms: latency.round() as u32,
                    frame_age_s: 0.3,
                    dropped_pct: 0.0,
                };
                f
            }
            Link::Wifi => {
                if self.rand() < WIFI_DROP {
                    return None;
                }
                let idx = self.ring.len().saturating_sub(1 + WIFI_LAG_FRAMES);
                let mut f = self.ring.get(idx)?.clone();
                let age = 2.5 + 0.7 * self.rand();
                let latency = 2200.0 + 800.0 * self.rand();
                // Everything on screen is this much older than the floor.
                f.alert.frame_age_s += age;
                for r in &mut f.records {
                    r.last_obs_age_s += age;
                }
                f.link = LinkInfo {
                    mode,
                    latency_ms: latency.round() as u32,
                    frame_age_s: (age * 10.0).round() / 10.0,
                    dropped_pct: 8.0,
                };
                f
            }
        };
        out.paused = paused;
        out.speed = speed;
        out.tasks = tasks;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::{Controls, Sim};

    fn frame(sim: &Sim) -> Frame {
        Frame::from_sim(sim, Vec::new())
    }

    #[test]
    fn fiveg_sends_newest_frame_with_low_latency() {
        let mut s = Sim::new(space::Space::demo_concourse(), Controls::default());
        let mut l = LinkSim::new(1);
        for _ in 0..30 {
            for _ in 0..25 {
                s.step(sim::DT);
            }
            let f = l.process(frame(&s), Link::FiveG).expect("5g never drops");
            assert_eq!(f.t, s.t());
            assert!((18..=25).contains(&f.link.latency_ms), "{}", f.link.latency_ms);
            assert_eq!(f.link.dropped_pct, 0.0);
        }
    }

    #[test]
    fn wifi_is_old_and_lossy() {
        let mut s = Sim::new(space::Space::demo_concourse(), Controls::default());
        let mut l = LinkSim::new(7);
        let (mut sent, mut dropped) = (0, 0);
        for _ in 0..400 {
            for _ in 0..3 {
                s.step(sim::DT);
            }
            match l.process(frame(&s), Link::Wifi) {
                Some(f) => {
                    sent += 1;
                    assert!(f.link.latency_ms >= 2200 && f.link.latency_ms <= 3000);
                    assert!(f.link.frame_age_s >= 2.5 && f.link.frame_age_s <= 3.2);
                    assert!(f.alert.frame_age_s >= 2.5);
                    if sent > 15 {
                        assert!(f.t < s.t() - 2.0, "frame must be ~2.5 s old: {} vs {}", f.t, s.t());
                    }
                }
                None => dropped += 1,
            }
        }
        let pct = dropped as f64 / (sent + dropped) as f64;
        assert!((0.03..0.14).contains(&pct), "drop rate {pct}");
    }
}
