// Pure geometry for the Network layer: where the devices stand and which zones each camera sees.
// Metres in plan coordinates (x right, y down the plan), same as Space.
import type { Pt, Space } from '../../api/types'
import { bbox } from '../../util'

export type Cam = Space['cameras'][number]

const rad = (d: number) => (d * Math.PI) / 180

/** Zone centre (bounding-box centre, same rule the labels use). */
export function zoneCentre(poly: Pt[]): Pt {
  const b = bbox(poly)
  return [(b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2]
}

/** Is the point inside the camera's field-of-view wedge (angle within fov/2 of dir, distance within range)? */
export function inWedge(cam: Cam, p: Pt): boolean {
  const dx = p[0] - cam.pos[0]
  const dy = p[1] - cam.pos[1]
  const d = Math.hypot(dx, dy)
  if (d > cam.range_m) return false
  if (d < 1e-6) return true
  let diff = ((Math.atan2(dy, dx) * 180) / Math.PI - cam.dir_deg) % 360
  if (diff > 180) diff -= 360
  if (diff < -180) diff += 360
  return Math.abs(diff) <= cam.fov_deg / 2
}

/** Ids of the zones whose centre the camera sees. */
export function coverage(cam: Cam, zones: Space['zones']): string[] {
  return zones.filter((z) => inWedge(cam, zoneCentre(z.poly))).map((z) => z.id)
}

/** Wedge outline as plan points: apex, then an arc, each point kept inside the floor rectangle. */
export function wedgePoints(cam: Cam, W: number, D: number, steps = 14): Pt[] {
  const out: Pt[] = [[cam.pos[0], cam.pos[1]]]
  const a0 = cam.dir_deg - cam.fov_deg / 2
  for (let i = 0; i <= steps; i++) {
    const a = rad(a0 + (cam.fov_deg * i) / steps)
    const x = Math.min(W, Math.max(0, cam.pos[0] + cam.range_m * Math.cos(a)))
    const y = Math.min(D, Math.max(0, cam.pos[1] + cam.range_m * Math.sin(a)))
    out.push([x, y])
  }
  return out
}

export interface Placement {
  edge: Pt
  router: Pt
  /** end of the arrow that leaves the floor through the back wall */
  server: Pt
}

/** Edge box on the back wall (y = 0) at the camera centroid's x, router beside it on the side with more room.
 * Falls back to the middle of the back wall when the space has no cameras. Deterministic. */
export function placeBackbone(space: Space): Placement {
  const W = space.width_m
  const cams = space.cameras
  const cx = cams.length ? cams.reduce((s, c) => s + c.pos[0], 0) / cams.length : W / 2
  const ex = Math.min(W - 2.4, Math.max(1.6, cx))
  const edge: Pt = [ex, 0.75]
  const rx = ex + 1.5 <= W - 0.9 ? ex + 1.5 : ex - 1.5
  const router: Pt = [rx, 0.75]
  return { edge, router, server: [rx, -0.6] }
}

/** Point `t` (0..1) of the way along a polyline. */
export function along(path: Pt[], t: number): Pt {
  const segs = path.slice(1).map((p, i) => Math.hypot(p[0] - path[i][0], p[1] - path[i][1]))
  const total = segs.reduce((a, b) => a + b, 0) || 1
  let d = Math.min(1, Math.max(0, t)) * total
  for (let i = 0; i < segs.length; i++) {
    if (d <= segs[i] || i === segs.length - 1) {
      const f = segs[i] === 0 ? 0 : Math.min(1, d / segs[i])
      return [path[i][0] + (path[i + 1][0] - path[i][0]) * f, path[i][1] + (path[i + 1][1] - path[i][1]) * f]
    }
    d -= segs[i]
  }
  return path[path.length - 1]
}

/** Points for a dashed/dotted line: [start, end] pairs of the drawn pieces. */
export function pieces(a: Pt, b: Pt, on: number, off: number): [Pt, Pt][] {
  const len = Math.hypot(b[0] - a[0], b[1] - a[1])
  if (len < 1e-6) return []
  const ux = (b[0] - a[0]) / len
  const uy = (b[1] - a[1]) / len
  const out: [Pt, Pt][] = []
  for (let s = 0; s < len; s += on + off) {
    const e = Math.min(len, s + on)
    out.push([[a[0] + ux * s, a[1] + uy * s], [a[0] + ux * e, a[1] + uy * e]])
  }
  return out
}

/** Where a line leaves the floor: straight through the nearest wall, 0.6 m outside it. */
export function exitPoint(p: Pt, W: number, D: number): Pt {
  const d = [p[1], D - p[1], p[0], W - p[0]]
  const i = d.indexOf(Math.min(...d))
  return i === 0 ? [p[0], -0.6] : i === 1 ? [p[0], D + 0.6] : i === 2 ? [-0.6, p[1]] : [W + 0.6, p[1]]
}

const WALL_INSET = 0.3

/** Which wall is nearest: 0 back (y = 0), 1 right, 2 front, 3 left. */
function nearestWall(p: Pt, W: number, D: number): number {
  const d = [p[1], W - p[0], D - p[1], p[0]]
  return d.indexOf(Math.min(...d))
}

/** Distance along the inset rectangle (clockwise from the back-left corner) of the point on wall `w` closest to p. */
function perimeterS(p: Pt, w: number, W: number, D: number): number {
  const i = WALL_INSET
  const a = W - 2 * i
  const b = D - 2 * i
  const cl = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v))
  if (w === 0) return cl(p[0] - i, 0, a)
  if (w === 1) return a + cl(p[1] - i, 0, b)
  if (w === 2) return a + b + cl(W - i - p[0], 0, a)
  return 2 * a + b + cl(D - i - p[1], 0, b)
}

function perimeterPoint(s: number, W: number, D: number): Pt {
  const i = WALL_INSET
  const a = W - 2 * i
  const b = D - 2 * i
  const L = 2 * (a + b)
  const t = ((s % L) + L) % L
  if (t <= a) return [i + t, i]
  if (t <= a + b) return [W - i, i + (t - a)]
  if (t <= 2 * a + b) return [W - i - (t - a - b), D - i]
  return [i, D - i - (t - 2 * a - b)]
}

/** An Ethernet run from `from` to `to` that follows the walls: straight out to the nearest wall, along the
 * wall line (0.3 m inside the plan boundary, round the corners the short way), then in to `to`.
 * Only horizontal and vertical segments; consecutive duplicates and collinear points are dropped. */
export function wallRoute(from: Pt, to: Pt, W: number, D: number): Pt[] {
  const i = WALL_INSET
  const a = W - 2 * i
  const b = D - 2 * i
  const L = 2 * (a + b)
  const wf = nearestWall(from, W, D)
  const wt = nearestWall(to, W, D)
  const s0 = perimeterS(from, wf, W, D)
  const s1 = perimeterS(to, wt, W, D)
  // clockwise distance s0 -> s1; go the other way when that is shorter
  const cw = (((s1 - s0) % L) + L) % L
  const ccw = L - cw
  const corners = [0, a, a + b, 2 * a + b]
  const along: Pt[] = []
  const steps = cw <= ccw ? cw : -ccw
  const lo = Math.min(s0, s0 + steps)
  const hi = Math.max(s0, s0 + steps)
  const hits: number[] = []
  for (let k = -1; k <= 1; k++) for (const c of corners) if (c + k * L > lo + 1e-6 && c + k * L < hi - 1e-6) hits.push(c + k * L)
  hits.sort((x, y) => (steps >= 0 ? x - y : y - x))
  const sPts = [s0, ...hits, s0 + steps]
  for (const s of sPts) along.push(perimeterPoint(s, W, D))
  const raw: Pt[] = [from, ...along, to]
  const out: Pt[] = []
  for (const p of raw) {
    const q = out[out.length - 1]
    if (q && Math.hypot(p[0] - q[0], p[1] - q[1]) < 1e-3) continue
    out.push(p)
  }
  // drop middle points that sit on a straight line between their neighbours
  const clean = out.filter((p, k) => {
    if (k === 0 || k === out.length - 1) return true
    const q = out[k - 1]
    const r = out[k + 1]
    const cross = (p[0] - q[0]) * (r[1] - p[1]) - (p[1] - q[1]) * (r[0] - p[0])
    return Math.abs(cross) > 1e-6
  })
  return clean.length >= 2 ? clean : [from, to]
}
