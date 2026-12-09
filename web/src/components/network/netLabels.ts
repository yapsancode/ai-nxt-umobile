// Label placement for the Network layer: no two tags may overlap (in the 2D plan, in metres; in the 3D view, in pixels).
// Highest priority (lowest number) goes first; a tag that fits nowhere is dropped, never stacked on another.

export interface Rect {
  x: number
  y: number
  w: number
  h: number
}
export interface LabelReq {
  id: string
  /** lower wins: router 0, edge 1, cameras 3 */
  prio: number
  w: number
  h: number
  /** the device dot the tag belongs to */
  cx: number
  cy: number
  /** radius of that dot (same unit as the rest) */
  r: number
  /** when none of the spots around the dot is free, take the nearest free spot anywhere inside the bounds */
  scan?: boolean
}
export interface Dot {
  id: string
  x: number
  y: number
  r: number
}

const hit = (a: Rect, b: Rect, gap: number) => a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap

/** Where each tag goes (top-left of its box), or null when it does not fit: below, above, right, left, then the corners.
 * `blocks` are rectangles that must stay free (other labels already on screen, the badge, controls); `dots` are all
 * device icons (a tag never covers another device's icon). Everything stays inside `bounds`. */
export function placeLabels(reqs: LabelReq[], dots: Dot[], blocks: Rect[], bounds: Rect, gap: number): Map<string, Rect | null> {
  const out = new Map<string, Rect | null>()
  const placed: Rect[] = []
  const order = [...reqs].sort((a, b) => a.prio - b.prio || a.id.localeCompare(b.id))
  for (const q of order) {
    const d = q.r + gap
    const cands: Rect[] = [
      { x: q.cx - q.w / 2, y: q.cy + d, w: q.w, h: q.h },
      { x: q.cx - q.w / 2, y: q.cy - d - q.h, w: q.w, h: q.h },
      { x: q.cx + d, y: q.cy - q.h / 2, w: q.w, h: q.h },
      { x: q.cx - d - q.w, y: q.cy - q.h / 2, w: q.w, h: q.h },
      { x: q.cx + d * 0.6, y: q.cy + d * 0.6, w: q.w, h: q.h },
      { x: q.cx - d * 0.6 - q.w, y: q.cy + d * 0.6, w: q.w, h: q.h },
      { x: q.cx + d * 0.6, y: q.cy - d * 0.6 - q.h, w: q.w, h: q.h },
      { x: q.cx - d * 0.6 - q.w, y: q.cy - d * 0.6 - q.h, w: q.w, h: q.h },
    ]
    const free = (c: Rect) =>
      c.x >= bounds.x &&
      c.y >= bounds.y &&
      c.x + c.w <= bounds.x + bounds.w &&
      c.y + c.h <= bounds.y + bounds.h &&
      !placed.some((p) => hit(c, p, gap)) &&
      !blocks.some((p) => hit(c, p, gap)) &&
      !dots.some((p) => p.id !== q.id && hit(c, { x: p.x - p.r, y: p.y - p.r, w: 2 * p.r, h: 2 * p.r }, gap * 0.5))
    let pick: Rect | null = cands.find(free) ?? null
    if (!pick && q.scan) {
      // nearest free spot on a grid over the bounds
      const step = Math.max(q.h / 2, 1e-3)
      let best = Infinity
      for (let y = bounds.y; y + q.h <= bounds.y + bounds.h; y += step) {
        for (let x = bounds.x; x + q.w <= bounds.x + bounds.w; x += step) {
          const c = { x, y, w: q.w, h: q.h }
          const d = Math.hypot(x + q.w / 2 - q.cx, y + q.h / 2 - q.cy)
          if (d < best && free(c)) {
            best = d
            pick = c
          }
        }
      }
    }
    out.set(q.id, pick)
    if (pick) placed.push(pick)
  }
  return out
}

/** Keep a box inside the bounds (used for the uplink label, which must never leave the stage). */
export function clampInto(r: Rect, bounds: Rect): Rect {
  const w = Math.min(r.w, bounds.w)
  return { x: Math.min(Math.max(r.x, bounds.x), bounds.x + bounds.w - w), y: Math.min(Math.max(r.y, bounds.y), bounds.y + bounds.h - r.h), w, h: r.h }
}
