//! How the space is used during any run: occupancy against capacity, dwell time, unused time,
//! queue/route clashes and a coarse map of where people walk.
//!
//! Sampled every 5 s (occupancy, dwell, clash); the walking map is updated once a second.
//! Staff are not counted. Capacity of an area = area x 1.08 people/m² (the Fruin LOS D limit).

use super::*;
use serde::{Deserialize, Serialize};
use space::{ZoneKind, contains};

pub const SAMPLE_S: f64 = 5.0;
pub const WALK_SAMPLE_S: f64 = 1.0;
pub const WALK_CELL_M: f64 = 1.0;
/// People per m² at the top of LOS D, used as the capacity of an area.
pub const CAPACITY_P_M2: f64 = 1.08;

/// Space-use numbers of one area (a zone, or the whole floor).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneUse {
    pub id: String,
    pub label: String,
    /// None for the whole floor.
    pub kind: Option<ZoneKind>,
    pub area_m2: f64,
    /// People the area holds at LOS D (area x 1.08).
    pub capacity: f64,
    /// Sum over samples of the people inside (people-samples), for checking.
    pub occupancy_sum: u64,
    pub mean_occupancy: f64,
    pub peak_occupancy: u32,
    /// Mean people / capacity.
    pub mean_ratio: f64,
    pub peak_ratio: f64,
    /// Mean and 90th percentile of the time a person stays inside (s).
    pub mean_dwell_s: f64,
    pub p90_dwell_s: f64,
    pub dwell_count: u32,
    /// Share of samples with nobody inside (0 to 1).
    pub unused_share: f64,
}

/// Where people walk: visits per 1 m cell (a person entering a cell counts once).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WalkGrid {
    pub cell_m: f64,
    pub cols: usize,
    pub rows: usize,
    pub visits: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceUse {
    pub sample_s: f64,
    pub samples: u32,
    pub floor: ZoneUse,
    pub zones: Vec<ZoneUse>,
    /// Seconds in which someone waiting in a line stood inside the passage zone.
    pub clash_s: f64,
    /// People-seconds of the same (people waiting in a line inside the passage x seconds).
    pub clash_person_s: f64,
    pub walk: WalkGrid,
}

#[derive(Clone, Debug, Default)]
struct Acc {
    sum: u64,
    peak: u32,
    zero: u32,
    inside: HashMap<u32, f64>,
    dwell: Vec<f64>,
}

#[derive(Clone, Debug)]
pub(super) struct SpaceUseCollector {
    acc: Vec<Acc>, // 0 = floor, then one per zone
    samples: u32,
    next_sample: f64,
    next_walk: f64,
    clash_s: f64,
    clash_person_s: f64,
    cols: usize,
    rows: usize,
    visits: Vec<u32>,
    last_cell: HashMap<u32, (i64, i64)>,
}

impl SpaceUseCollector {
    pub(super) fn new(space: &Space) -> SpaceUseCollector {
        let cols = (space.width_m / WALK_CELL_M).ceil().max(1.0) as usize;
        let rows = (space.depth_m / WALK_CELL_M).ceil().max(1.0) as usize;
        SpaceUseCollector {
            acc: vec![Acc::default(); space.zones.len() + 1],
            samples: 0,
            next_sample: SAMPLE_S,
            next_walk: WALK_SAMPLE_S,
            clash_s: 0.0,
            clash_person_s: 0.0,
            cols,
            rows,
            visits: vec![0; cols * rows],
            last_cell: HashMap::new(),
        }
    }
}

fn p90(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let k = ((v.len() as f64 * 0.9).ceil() as usize).clamp(1, v.len()) - 1;
    v[k]
}

impl Sim {
    /// Called every step: samples occupancy every 5 s and the walking map every second.
    pub(super) fn sample_space_use(&mut self) {
        let t = self.t;
        let Some(mut u) = self.ext.use_.take() else {
            return;
        };
        let people: Vec<(u32, Pt)> = self
            .agents
            .iter()
            .filter(|a| a.kind != PersonKind::Staff)
            .map(|a| (a.id, a.pos))
            .collect();
        if t >= u.next_walk {
            u.next_walk = t + WALK_SAMPLE_S;
            let mut seen: Vec<u32> = Vec::with_capacity(people.len());
            for &(id, p) in &people {
                seen.push(id);
                let cell = ((p[0] / WALK_CELL_M).floor() as i64, (p[1] / WALK_CELL_M).floor() as i64);
                if u.last_cell.get(&id) != Some(&cell) {
                    u.last_cell.insert(id, cell);
                    if cell.0 >= 0 && cell.1 >= 0 && (cell.0 as usize) < u.cols && (cell.1 as usize) < u.rows {
                        u.visits[cell.1 as usize * u.cols + cell.0 as usize] += 1;
                    }
                }
            }
            if u.last_cell.len() > seen.len() * 2 + 32 {
                let keep: std::collections::HashSet<u32> = seen.into_iter().collect();
                u.last_cell.retain(|id, _| keep.contains(id));
            }
        }
        if t >= u.next_sample {
            u.next_sample = t + SAMPLE_S;
            u.samples += 1;
            for z in 0..u.acc.len() {
                let ids: Vec<u32> = if z == 0 {
                    people.iter().map(|p| p.0).collect()
                } else {
                    let poly = &self.space.zones[z - 1].poly;
                    people.iter().filter(|(_, p)| contains(poly, *p)).map(|p| p.0).collect()
                };
                let a = &mut u.acc[z];
                let n = ids.len() as u32;
                a.sum += n as u64;
                a.peak = a.peak.max(n);
                if n == 0 {
                    a.zero += 1;
                }
                // whoever was inside before and is not now has left: their stay is a dwell
                let now: std::collections::HashSet<u32> = ids.iter().copied().collect();
                let left: Vec<u32> = a.inside.keys().filter(|id| !now.contains(id)).copied().collect();
                for id in left {
                    if let Some(since) = a.inside.remove(&id) {
                        a.dwell.push(t - since);
                    }
                }
                for id in ids {
                    a.inside.entry(id).or_insert(t);
                }
            }
            let in_line: std::collections::HashSet<u32> = self
                .agents
                .iter()
                .filter(|a| matches!(a.goal, Goal::Queue) && self.layout.in_passage(a.pos))
                .map(|a| a.id)
                .collect();
            if !in_line.is_empty() {
                u.clash_s += SAMPLE_S;
                u.clash_person_s += SAMPLE_S * in_line.len() as f64;
            }
        }
        self.ext.use_ = Some(u);
    }

    /// The space-use numbers of the run so far.
    pub fn space_use(&self) -> Option<SpaceUse> {
        let u = self.ext.use_.as_ref()?;
        let n = u.samples.max(1) as f64;
        let build = |id: String, label: String, kind: Option<ZoneKind>, area_m2: f64, a: &Acc| {
            let capacity = area_m2 * CAPACITY_P_M2;
            let mut dwell = a.dwell.clone();
            // people still inside count with the time so far
            dwell.extend(a.inside.values().map(|since| self.t - since));
            let mean_dwell = if dwell.is_empty() {
                0.0
            } else {
                dwell.iter().sum::<f64>() / dwell.len() as f64
            };
            let mean = a.sum as f64 / n;
            let round = |v: f64| (v * 100.0).round() / 100.0;
            ZoneUse {
                id,
                label,
                kind,
                area_m2: round(area_m2),
                capacity: round(capacity),
                occupancy_sum: a.sum,
                mean_occupancy: round(mean),
                peak_occupancy: a.peak,
                mean_ratio: if capacity > 0.0 { round(mean / capacity) } else { 0.0 },
                peak_ratio: if capacity > 0.0 {
                    round(a.peak as f64 / capacity)
                } else {
                    0.0
                },
                mean_dwell_s: (mean_dwell * 10.0).round() / 10.0,
                p90_dwell_s: (p90(&mut dwell) * 10.0).round() / 10.0,
                dwell_count: dwell.len() as u32,
                unused_share: round(a.zero as f64 / n),
            }
        };
        let floor = build(
            "floor".into(),
            "Whole floor".into(),
            None,
            self.space.width_m * self.space.depth_m,
            &u.acc[0],
        );
        let zones = self
            .space
            .zones
            .iter()
            .enumerate()
            .map(|(i, z)| {
                build(
                    z.id.clone(),
                    z.label.clone(),
                    Some(z.kind),
                    area(&z.poly),
                    &u.acc[i + 1],
                )
            })
            .collect();
        Some(SpaceUse {
            sample_s: SAMPLE_S,
            samples: u.samples,
            floor,
            zones,
            clash_s: u.clash_s,
            clash_person_s: u.clash_person_s,
            walk: WalkGrid {
                cell_m: WALK_CELL_M,
                cols: u.cols,
                rows: u.rows,
                visits: u.visits.clone(),
            },
        })
    }
}
