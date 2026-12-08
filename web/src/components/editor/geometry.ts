// Pure geometry helpers for the floor-plan editor. Metres, origin top-left, y down. No React, no DOM.

export type Pt = [number, number]
export interface Rect {
  x: number
  y: number
  w: number
  h: number
}

/** Round to millimetres so saved plans do not carry float noise (and equal points compare equal). */
export const r3 = (v: number): number => {
  const r = Math.round(v * 1000) / 1000
  return r === 0 ? 0 : r
}
export const rpt = (p: Pt): Pt => [r3(p[0]), r3(p[1])]

export const snap = (v: number, step: number): number => (step > 0 ? r3(Math.round(v / step) * step) : r3(v))
export const snapPt = (p: Pt, step: number): Pt => [snap(p[0], step), snap(p[1], step)]

export const clamp = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v))
export const dist = (a: Pt, b: Pt): number => Math.hypot(a[0] - b[0], a[1] - b[1])
export const samePt = (a: Pt, b: Pt, eps = 1e-6): boolean => Math.abs(a[0] - b[0]) <= eps && Math.abs(a[1] - b[1]) <= eps

export function polyBBox(poly: Pt[]): Rect {
  if (poly.length === 0) return { x: 0, y: 0, w: 0, h: 0 }
  let x0 = Infinity
  let y0 = Infinity
  let x1 = -Infinity
  let y1 = -Infinity
  for (const [x, y] of poly) {
    x0 = Math.min(x0, x)
    y0 = Math.min(y0, y)
    x1 = Math.max(x1, x)
    y1 = Math.max(y1, y)
  }
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

export const rectToPoly = (r: Rect): Pt[] => [
  [r3(r.x), r3(r.y)],
  [r3(r.x + r.w), r3(r.y)],
  [r3(r.x + r.w), r3(r.y + r.h)],
  [r3(r.x), r3(r.y + r.h)],
]

/** Axis-aligned rectangle with 4 points (what the editor draws). */
export function isRectPoly(poly: Pt[]): boolean {
  if (poly.length !== 4) return false
  const b = polyBBox(poly)
  const corners: Pt[] = [
    [b.x, b.y],
    [b.x + b.w, b.y],
    [b.x + b.w, b.y + b.h],
    [b.x, b.y + b.h],
  ]
  return corners.every((c) => poly.some((p) => samePt(p, c, 1e-3)))
}

export function normRect(a: Pt, b: Pt): Rect {
  return { x: Math.min(a[0], b[0]), y: Math.min(a[1], b[1]), w: Math.abs(a[0] - b[0]), h: Math.abs(a[1] - b[1]) }
}

export const translatePoly = (poly: Pt[], dx: number, dy: number): Pt[] => poly.map(([x, y]) => [r3(x + dx), r3(y + dy)])

/** Fit a polygon into a new bounding box (scales every point). Degenerate source sizes keep their axis. */
export function setBBox(poly: Pt[], to: Rect): Pt[] {
  const from = polyBBox(poly)
  return poly.map(([x, y]) => [
    r3(to.x + (from.w > 1e-9 ? ((x - from.x) / from.w) * to.w : 0)),
    r3(to.y + (from.h > 1e-9 ? ((y - from.y) / from.h) * to.h : 0)),
  ])
}

/**
 * Resize a rect by dragging one of its 8 handles. hx / hy are -1 (left/top edge), 0 (not moved) or 1 (right/bottom edge).
 * The opposite edge stays put; the rect never gets smaller than `min` and never flips.
 */
export function resizeRect(r: Rect, hx: -1 | 0 | 1, hy: -1 | 0 | 1, p: Pt, min = 0.1): Rect {
  let x0 = r.x
  let x1 = r.x + r.w
  let y0 = r.y
  let y1 = r.y + r.h
  if (hx < 0) x0 = Math.min(p[0], x1 - min)
  if (hx > 0) x1 = Math.max(p[0], x0 + min)
  if (hy < 0) y0 = Math.min(p[1], y1 - min)
  if (hy > 0) y1 = Math.max(p[1], y0 + min)
  return { x: r3(x0), y: r3(y0), w: r3(x1 - x0), h: r3(y1 - y0) }
}

export function pointInPoly(p: Pt, poly: Pt[]): boolean {
  let inside = false
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [xi, yi] = poly[i]
    const [xj, yj] = poly[j]
    if (yi > p[1] !== yj > p[1] && p[0] < ((xj - xi) * (p[1] - yi)) / (yj - yi) + xi) inside = !inside
  }
  return inside
}

export function polyArea(poly: Pt[]): number {
  let s = 0
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) s += poly[j][0] * poly[i][1] - poly[i][0] * poly[j][1]
  return Math.abs(s) / 2
}

export interface SegHit {
  d: number // distance from p to the segment
  t: number // 0..1 along a→b
  q: Pt // nearest point on the segment
}

export function nearestOnSegment(p: Pt, a: Pt, b: Pt): SegHit {
  const dx = b[0] - a[0]
  const dy = b[1] - a[1]
  const len2 = dx * dx + dy * dy
  const t = len2 < 1e-12 ? 0 : clamp(((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2, 0, 1)
  const q: Pt = [a[0] + dx * t, a[1] + dy * t]
  return { d: dist(p, q), t, q }
}

export interface WallLike {
  a: Pt
  b: Pt
  thickness_m: number
}

/** The wall segment closest to p within maxDist (or null). */
export function nearestWall(walls: WallLike[], p: Pt, maxDist: number): (SegHit & { index: number }) | null {
  let best: (SegHit & { index: number }) | null = null
  walls.forEach((w, index) => {
    const h = nearestOnSegment(p, w.a, w.b)
    if (h.d <= maxDist && (!best || h.d < best.d)) best = { ...h, index }
  })
  return best
}

/**
 * An opening of `width` metres centred at q on wall w, clamped to stay on the wall.
 * With `step` > 0 and an axis-aligned wall the centre snaps to the grid along the wall.
 */
export function openingOnWall(w: WallLike, q: Pt, width: number, step = 0): { a: Pt; b: Pt } | null {
  const len = dist(w.a, w.b)
  if (len < 0.2) return null
  const wid = Math.min(width, len)
  const ux = (w.b[0] - w.a[0]) / len
  const uy = (w.b[1] - w.a[1]) / len
  let c = (q[0] - w.a[0]) * ux + (q[1] - w.a[1]) * uy // distance along the wall
  if (step > 0 && (Math.abs(ux) > 0.999 || Math.abs(uy) > 0.999)) {
    const origin = Math.abs(ux) > 0.999 ? w.a[0] * Math.sign(ux) : w.a[1] * Math.sign(uy)
    c = snap(c + origin, step) - origin
  }
  c = clamp(c, wid / 2, len - wid / 2)
  return {
    a: rpt([w.a[0] + ux * (c - wid / 2), w.a[1] + uy * (c - wid / 2)]),
    b: rpt([w.a[0] + ux * (c + wid / 2), w.a[1] + uy * (c + wid / 2)]),
  }
}

/** An opening from point p to point q along wall w (drag to size), both projected on the wall, min width 0.4 m. */
export function openingBetween(w: WallLike, p: Pt, q: Pt, step = 0): { a: Pt; b: Pt } | null {
  const len = dist(w.a, w.b)
  if (len < 0.2) return null
  const ux = (w.b[0] - w.a[0]) / len
  const uy = (w.b[1] - w.a[1]) / len
  const along = (z: Pt) => (z[0] - w.a[0]) * ux + (z[1] - w.a[1]) * uy
  let s0 = along(p)
  let s1 = along(q)
  if (step > 0 && (Math.abs(ux) > 0.999 || Math.abs(uy) > 0.999)) {
    const origin = Math.abs(ux) > 0.999 ? w.a[0] * Math.sign(ux) : w.a[1] * Math.sign(uy)
    s0 = snap(s0 + origin, step) - origin
    s1 = snap(s1 + origin, step) - origin
  }
  let lo = clamp(Math.min(s0, s1), 0, len)
  let hi = clamp(Math.max(s0, s1), 0, len)
  if (hi - lo < 0.4) {
    const mid = (lo + hi) / 2
    lo = clamp(mid - 0.2, 0, Math.max(0, len - 0.4))
    hi = Math.min(len, lo + 0.4)
  }
  return { a: rpt([w.a[0] + ux * lo, w.a[1] + uy * lo]), b: rpt([w.a[0] + ux * hi, w.a[1] + uy * hi]) }
}

/** Is the segment a→b lying on the wall (both ends within eps of it)? */
export function segmentOnWall(w: WallLike, a: Pt, b: Pt, eps = 0.02): boolean {
  return nearestOnSegment(a, w.a, w.b).d <= eps && nearestOnSegment(b, w.a, w.b).d <= eps
}

/** Replace wall w by the parts outside the opening a→b (0, 1 or 2 pieces). */
export function cutWall(w: WallLike, a: Pt, b: Pt): WallLike[] {
  const len = dist(w.a, w.b)
  if (len < 1e-9) return [w]
  const ux = (w.b[0] - w.a[0]) / len
  const uy = (w.b[1] - w.a[1]) / len
  const along = (z: Pt) => (z[0] - w.a[0]) * ux + (z[1] - w.a[1]) * uy
  const s0 = clamp(Math.min(along(a), along(b)), 0, len)
  const s1 = clamp(Math.max(along(a), along(b)), 0, len)
  const at = (s: number): Pt => rpt([w.a[0] + ux * s, w.a[1] + uy * s])
  const out: WallLike[] = []
  if (s0 > 0.02) out.push({ a: w.a, b: at(s0), thickness_m: w.thickness_m })
  if (len - s1 > 0.02) out.push({ a: at(s1), b: w.b, thickness_m: w.thickness_m })
  return out
}

/** Join touching, collinear walls of the same thickness (undoes cutWall). */
export function mergeWalls<T extends WallLike>(walls: T[]): T[] {
  const out = walls.map((w) => ({ ...w }))
  let changed = true
  while (changed) {
    changed = false
    outer: for (let i = 0; i < out.length; i++) {
      for (let j = i + 1; j < out.length; j++) {
        const A = out[i]
        const B = out[j]
        if (Math.abs(A.thickness_m - B.thickness_m) > 1e-6) continue
        const cross = (P: T, Q: T) => (P.b[0] - P.a[0]) * (Q.b[1] - Q.a[1]) - (P.b[1] - P.a[1]) * (Q.b[0] - Q.a[0])
        const lenA = dist(A.a, A.b)
        const lenB = dist(B.a, B.b)
        if (lenA < 1e-9 || lenB < 1e-9 || Math.abs(cross(A, B)) / (lenA * lenB) > 1e-6) continue
        // endpoints must touch; pick the far ends
        let joined: [Pt, Pt] | null = null
        if (samePt(A.b, B.a, 1e-4)) joined = [A.a, B.b]
        else if (samePt(A.a, B.b, 1e-4)) joined = [B.a, A.b]
        else if (samePt(A.b, B.b, 1e-4)) joined = [A.a, B.a]
        else if (samePt(A.a, B.a, 1e-4)) joined = [A.b, B.b]
        if (!joined) continue
        // a touching pair that folds back on itself is not a straight join
        if (dist(joined[0], joined[1]) < Math.max(lenA, lenB) - 1e-4) continue
        out[i] = { ...A, a: joined[0], b: joined[1] }
        out.splice(j, 1)
        changed = true
        break outer
      }
    }
  }
  return out
}

/** Smallest unused `${prefix}-${n}` (n from 1). */
export function nextId(prefix: string, existing: Iterable<string>): string {
  const used = new Set(existing)
  let n = 1
  while (used.has(`${prefix}-${n}`)) n++
  return `${prefix}-${n}`
}

/** Pick a tick step (metres) so ticks are at least `minPx` apart on screen. */
export function tickStep(pxPerM: number, minPx = 44): number {
  for (const s of [0.5, 1, 2, 5, 10, 20, 50, 100]) if (s * pxPerM >= minPx) return s
  return 100
}
