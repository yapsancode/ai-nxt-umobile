//! Path and geometry helpers shared by the layout builders (metres).

use super::*;

pub(super) fn seg(a: Pt, b: Pt, step: f64) -> Vec<Pt> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    let n = (len / step).round().max(1.0) as usize;
    (0..=n)
        .map(|i| [a[0] + dx * i as f64 / n as f64, a[1] + dy * i as f64 / n as f64])
        .collect()
}

pub(super) fn path(segments: &[(Pt, Pt)]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::new();
    for &(a, b) in segments {
        for p in seg(a, b, 0.6) {
            if out
                .last()
                .is_none_or(|l| ((l[0] - p[0]).powi(2) + (l[1] - p[1]).powi(2)).sqrt() > 0.3)
            {
                out.push(p);
            }
        }
    }
    out
}

/// Points every `step` metres of arc length along a polyline (corners carry the remainder over).
pub(super) fn polyline(pts: &[Pt], step: f64) -> Vec<Pt> {
    let Some(&first) = pts.first() else { return vec![] };
    let mut out = vec![first];
    let mut carry = 0.0;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = libm::hypot(b[0] - a[0], b[1] - a[1]);
        if len < 1e-9 {
            continue;
        }
        let mut s = step - carry;
        while s <= len + 1e-9 {
            out.push([a[0] + (b[0] - a[0]) * s / len, a[1] + (b[1] - a[1]) * s / len]);
            s += step;
        }
        carry = len - (s - step);
    }
    out
}

pub(super) fn double_file(head: Pt, dir: Pt, len: f64) -> Vec<Pt> {
    let perp = [-dir[1], dir[0]];
    let rows = (len / 0.6).floor() as usize;
    let mut out = vec![head];
    for r in 1..=rows {
        let c = [head[0] + dir[0] * 0.6 * r as f64, head[1] + dir[1] * 0.6 * r as f64];
        for side in [-1.0, 1.0] {
            out.push([c[0] + perp[0] * 0.32 * side, c[1] + perp[1] * 0.32 * side]);
        }
    }
    out
}

/// Where the cashier stands: behind the checkout counter next to the customer's lane (the nearest
/// counter labelled "Checkout"), or straight behind the customer if the plan has none.
pub(super) fn staff_post(space: &Space, stand: Pt, dir: Pt) -> Pt {
    let best = space
        .fixtures
        .iter()
        .filter(|f| f.kind == FixtureKind::Counter && f.label.starts_with("Checkout") && f.poly.len() >= 3)
        .map(|f| bbox(&f.poly))
        .min_by(|a, b| {
            let d = |c: &(f64, f64, f64, f64)| libm::hypot((c.0 + c.2) / 2.0 - stand[0], (c.1 + c.3) / 2.0 - stand[1]);
            d(a).total_cmp(&d(b))
        });
    match best {
        Some((x0, y0, x1, y1)) => {
            let behind = if dir[1] < 0.0 { y1 + 0.7 } else { y0 - 0.7 };
            [(x0 + x1) / 2.0, behind]
        }
        None => [stand[0], stand[1] - dir[1] * 2.1],
    }
}

pub(super) fn clear(space: &Space, p: Pt, r: f64) -> bool {
    !space.solid_at(p)
        && [[r, 0.0], [-r, 0.0], [0.0, r], [0.0, -r]]
            .iter()
            .all(|o| !space.solid_at([p[0] + o[0], p[1] + o[1]]))
}

#[derive(Clone, Copy)]
pub(super) struct Gate {
    /// Centre of the opening.
    pub(super) c: Pt,
    /// Unit axis vector pointing out of the shop (away from the queue area).
    pub(super) n: Pt,
}

/// Which way the lines run: along y or x, away from the row of checkouts toward the queue area.
/// The row is the direction the checkouts are spread along; lines run across it. With one checkout
/// (or a square spread) the queue area's centre decides, on its dominant axis.
pub(super) fn line_dir(space: &Space) -> Pt {
    let pos: Vec<Pt> = space.checkouts().iter().map(|c| c.pos).collect();
    let Some(&first) = pos.first() else { return [0.0, -1.0] };
    let Some(q) = space.first_zone(ZoneKind::Queue).filter(|z| z.poly.len() >= 3) else {
        return [0.0, -1.0];
    };
    let (qx0, qy0, qx1, qy1) = bbox(&q.poly);
    let (qc_x, qc_y) = ((qx0 + qx1) / 2.0, (qy0 + qy1) / 2.0);
    let (b0, b1) = (
        pos.iter()
            .fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p[0]), a.1.min(p[1]))),
        pos.iter()
            .fold((f64::MIN, f64::MIN), |a, p| (a.0.max(p[0]), a.1.max(p[1]))),
    );
    let (sx, sy) = (b1.0 - b0.0, b1.1 - b0.1);
    let vertical = if sx > sy + 1e-9 {
        true
    } else if sy > sx + 1e-9 {
        false
    } else {
        (qc_x - first[0]).abs() <= (qc_y - first[1]).abs()
    };
    if vertical {
        [0.0, if qc_y < first[1] { -1.0 } else { 1.0 }]
    } else {
        [if qc_x < first[0] { -1.0 } else { 1.0 }, 0.0]
    }
}

/// The plan with x and y swapped (a mirror image), so lines that run along x can be built with the
/// rules for lines along y.
pub(super) fn transposed(space: &Space) -> Space {
    let sw = |p: Pt| [p[1], p[0]];
    let mut t = space.clone();
    t.width_m = space.depth_m;
    t.depth_m = space.width_m;
    for w in &mut t.walls {
        (w.a, w.b) = (sw(w.a), sw(w.b));
    }
    for o in &mut t.openings {
        (o.a, o.b) = (sw(o.a), sw(o.b));
    }
    for f in &mut t.fixtures {
        f.poly = f.poly.iter().map(|&p| sw(p)).collect();
    }
    for z in &mut t.zones {
        z.poly = z.poly.iter().map(|&p| sw(p)).collect();
    }
    for sp in &mut t.service_points {
        for l in &mut sp.lanes {
            l.pos = sw(l.pos);
        }
    }
    for c in &mut t.cameras {
        c.pos = sw(c.pos);
    }
    t
}
