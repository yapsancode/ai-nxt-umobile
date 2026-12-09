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
