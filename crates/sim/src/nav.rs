//! Navigation: a 0.25 m walkability grid and cached distance fields (Dijkstra, 8-neighbour)
//! toward any target point. Agents steer down the field; fields are shared between forks.

use proto::Pt;
use space::{FixtureKind, Space, contains};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

pub const CELL: f64 = 0.25;

type FieldCache = HashMap<(Mode, usize, usize), Arc<Vec<f32>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Fixtures and the stanchion area are solid (walkers keep out of the queue lane).
    Walk,
    /// Fixtures only (people joining or moving along the queue).
    Queue,
}

#[derive(Debug)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    walk: Vec<bool>,
    queue: Vec<bool>,
}

impl Grid {
    pub fn new(space: &Space) -> Grid {
        let cols = (space.width_m / CELL).round() as usize;
        let rows = (space.depth_m / CELL).round() as usize;
        let mut walk = vec![true; cols * rows];
        let mut queue = vec![true; cols * rows];
        let inflate = 0.12; // keep a little clearance from fixture edges
        for r in 0..rows {
            for c in 0..cols {
                let p = [(c as f64 + 0.5) * CELL, (r as f64 + 0.5) * CELL];
                let near = |poly: &[Pt]| {
                    contains(poly, p)
                        || [[inflate, 0.0], [-inflate, 0.0], [0.0, inflate], [0.0, -inflate]]
                            .iter()
                            .any(|o| contains(poly, [p[0] + o[0], p[1] + o[1]]))
                };
                for f in &space.fixtures {
                    if f.kind == FixtureKind::Barrier {
                        if contains(&f.poly, p) {
                            walk[r * cols + c] = false;
                        }
                    } else if near(&f.poly) {
                        walk[r * cols + c] = false;
                        queue[r * cols + c] = false;
                    }
                }
            }
        }
        Grid {
            cols,
            rows,
            walk,
            queue,
        }
    }

    pub fn cell_of(&self, p: Pt) -> (usize, usize) {
        let c = ((p[0] / CELL).floor().max(0.0) as usize).min(self.cols - 1);
        let r = ((p[1] / CELL).floor().max(0.0) as usize).min(self.rows - 1);
        (c, r)
    }

    pub fn free(&self, mode: Mode, c: usize, r: usize) -> bool {
        let i = r * self.cols + c;
        match mode {
            Mode::Walk => self.walk[i],
            Mode::Queue => self.queue[i],
        }
    }

    pub fn free_at(&self, mode: Mode, p: Pt) -> bool {
        if p[0] < 0.0 || p[1] < 0.0 || p[0] >= self.cols as f64 * CELL || p[1] >= self.rows as f64 * CELL {
            return false;
        }
        let (c, r) = self.cell_of(p);
        self.free(mode, c, r)
    }

    fn field(&self, mode: Mode, target: (usize, usize)) -> Vec<f32> {
        let n = self.cols * self.rows;
        let mut dist = vec![f32::INFINITY; n];
        let mut heap = std::collections::BinaryHeap::new();
        let ti = target.1 * self.cols + target.0;
        dist[ti] = 0.0;
        heap.push(std::cmp::Reverse((0u32, ti)));
        let d1 = CELL as f32;
        let d2 = d1 * std::f32::consts::SQRT_2;
        while let Some(std::cmp::Reverse((dk, i))) = heap.pop() {
            let d = dk as f32 / 1000.0;
            if d > dist[i] + 1e-4 {
                continue;
            }
            let (c, r) = ((i % self.cols) as i64, (i / self.cols) as i64);
            for (dc, dr) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let (nc, nr) = (c + dc, r + dr);
                if nc < 0 || nr < 0 || nc >= self.cols as i64 || nr >= self.rows as i64 {
                    continue;
                }
                let (ncu, nru) = (nc as usize, nr as usize);
                if !self.free(mode, ncu, nru) {
                    continue;
                }
                // no corner cutting
                if dc != 0
                    && dr != 0
                    && (!self.free(mode, (c + dc) as usize, r as usize)
                        || !self.free(mode, c as usize, (r + dr) as usize))
                {
                    continue;
                }
                let ni = nru * self.cols + ncu;
                let nd = d + if dc != 0 && dr != 0 { d2 } else { d1 };
                if nd < dist[ni] {
                    dist[ni] = nd;
                    heap.push(std::cmp::Reverse(((nd * 1000.0) as u32, ni)));
                }
            }
        }
        dist
    }
}

/// Shared, thread-safe navigation: grid + lazily computed distance fields.
#[derive(Clone)]
pub struct Nav {
    pub grid: Arc<Grid>,
    cache: Arc<Mutex<FieldCache>>,
    /// Only walk straight at the target when the straight line is really free. Plans with walls
    /// and tight counter rows need it (people would hug a counter edge); it is off for the
    /// open concourse so its results stay as they were.
    line_of_sight: bool,
}

/// A hash of everything the walkability grid and the straight-line test depend on.
fn geometry_hash(space: &Space) -> u64 {
    use std::hash::{Hash, Hasher};
    fn pts(h: &mut impl Hasher, poly: &[Pt]) {
        for p in poly {
            p[0].to_bits().hash(h);
            p[1].to_bits().hash(h);
        }
        poly.len().hash(h);
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in &space.fixtures {
        pts(&mut h, &f.poly);
        (f.kind == FixtureKind::Barrier).hash(&mut h);
    }
    for w in &space.walls {
        pts(&mut h, &[w.a, w.b]);
    }
    h.finish()
}

/// Navigation is a pure function of the floor plan, so every `Sim` (a plan's fresh start, each
/// what-if fork, a rebuilt floor) of the same plan shares one grid and one cache of distance fields.
static SHARED: OnceLock<Mutex<HashMap<String, Nav>>> = OnceLock::new();

impl Nav {
    pub fn new(space: &Space) -> Nav {
        // A plan edited in the floor-plan editor keeps its id, so the key covers the geometry itself.
        let key = format!(
            "{}|{}|{}|{:x}",
            space.id,
            space.width_m,
            space.depth_m,
            geometry_hash(space)
        );
        let shared = SHARED.get_or_init(|| Mutex::new(HashMap::new()));
        let mut map = shared.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= 12 && !map.contains_key(&key) {
            // plans edited many times: forget the old grids (running sims keep their own copy)
            map.clear();
        }
        map.entry(key).or_insert_with(|| Nav::build(space)).clone()
    }

    /// Distance fields computed so far (a memory gauge: each is one f32 per grid cell).
    pub fn cached_fields(&self) -> usize {
        self.cache.lock().expect("nav cache").len()
    }

    fn build(space: &Space) -> Nav {
        Nav {
            grid: Arc::new(Grid::new(space)),
            cache: Arc::new(Mutex::new(HashMap::new())),
            line_of_sight: space.interior_walls().next().is_some(),
        }
    }

    /// Is the straight segment from `a` to `b` free of obstacles (sampled every 0.2 m)?
    fn clear_line(&self, mode: Mode, a: Pt, b: Pt) -> bool {
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = (len / 0.2).ceil() as usize;
        (1..n).all(|k| {
            let f = k as f64 / n as f64;
            self.grid
                .free_at(mode, [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f])
        })
    }

    fn field_for(&self, mode: Mode, target: Pt) -> Arc<Vec<f32>> {
        // Big plans (walls, a crowd, hundreds of browse spots and queue slots): one field per metre
        // instead of per quarter metre keeps the cache small; agents within 1.2 m walk straight at
        // the real target anyway.
        let target = if self.line_of_sight {
            [(target[0]).floor() + 0.5, (target[1]).floor() + 0.5]
        } else {
            target
        };
        let mut t = self.grid.cell_of(target);
        // if the target cell is blocked (e.g. a slot touching a fixture), use the nearest free cell
        if !self.grid.free(mode, t.0, t.1) {
            let mut best = None;
            for r in t.1.saturating_sub(4)..(t.1 + 5).min(self.grid.rows) {
                for c in t.0.saturating_sub(4)..(t.0 + 5).min(self.grid.cols) {
                    if self.grid.free(mode, c, r) {
                        let d = (c as i64 - t.0 as i64).pow(2) + (r as i64 - t.1 as i64).pow(2);
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, (c, r)));
                        }
                    }
                }
            }
            if let Some((_, cell)) = best {
                t = cell;
            }
        }
        let key = (mode, t.0, t.1);
        if let Some(f) = self.cache.lock().expect("nav cache").get(&key) {
            return f.clone();
        }
        let f = Arc::new(self.grid.field(mode, t));
        self.cache.lock().expect("nav cache").insert(key, f.clone());
        f
    }

    /// Unit direction to walk from `from` toward `target`, and remaining path length (m).
    pub fn direction(&self, mode: Mode, from: Pt, target: Pt) -> (Pt, f64) {
        let dx = target[0] - from[0];
        let dy = target[1] - from[1];
        let straight = (dx * dx + dy * dy).sqrt();
        if straight < 1e-6 {
            return ([0.0, 0.0], 0.0);
        }
        let field = self.field_for(mode, target);
        let g = &self.grid;
        let (c, r) = g.cell_of(from);
        let here = field[r * g.cols + c] as f64;
        // close and (roughly) unobstructed: go straight
        if straight < 1.2
            || (here.is_finite()
                && here < straight * 1.05 + 0.2
                && (!self.line_of_sight || self.clear_line(mode, from, target)))
        {
            return ([dx / straight, dy / straight], straight);
        }
        let mut best = (here, None);
        for (dc, dr) in [
            (-1i64, 0i64),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ] {
            let (nc, nr) = (c as i64 + dc, r as i64 + dr);
            if nc < 0 || nr < 0 || nc >= g.cols as i64 || nr >= g.rows as i64 {
                continue;
            }
            let v = field[nr as usize * g.cols + nc as usize] as f64;
            if v < best.0 {
                best = (v, Some((nc as usize, nr as usize)));
            }
        }
        match best.1 {
            Some((nc, nr)) => {
                let tx = (nc as f64 + 0.5) * CELL - from[0];
                let ty = (nr as f64 + 0.5) * CELL - from[1];
                let l = (tx * tx + ty * ty).sqrt().max(1e-6);
                ([tx / l, ty / l], if here.is_finite() { here } else { straight })
            }
            None => ([dx / straight, dy / straight], straight),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_around_a_shelf() {
        let space = Space::demo_concourse();
        let nav = Nav::new(&space);
        // from below shelf S1 to above it: must not point straight up into the shelf
        let (dir, len) = nav.direction(Mode::Walk, [4.3, 3.6], [4.3, 1.2]);
        assert!(len > 2.4, "path goes around, len {len}");
        assert!(dir[0].abs() > 0.3, "turns sideways first: {dir:?}");
    }

    #[test]
    fn barrier_blocks_walkers_not_queuers() {
        let space = Space::demo_concourse();
        let g = Grid::new(&space);
        assert!(!g.free_at(Mode::Walk, [15.0, 9.0]));
        assert!(g.free_at(Mode::Queue, [15.0, 9.0]));
    }
}
