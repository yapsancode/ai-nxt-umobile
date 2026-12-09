// Pure plan geometry shared by the floor views, the network layer and the team tools.
// Metres in plan coordinates (x right, y down). No React, no DOM.
import type { Pt } from './api/types'

/** Is the point inside the polygon (even-odd rule)? */
export function pointInPoly(p: Pt, poly: Pt[]): boolean {
  let inside = false
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [xi, yi] = poly[i]
    const [xj, yj] = poly[j]
    if (yi > p[1] !== yj > p[1] && p[0] < ((xj - xi) * (p[1] - yi)) / (yj - yi) + xi) inside = !inside
  }
  return inside
}

/** Bounding box as min/max corners. */
export function bbox(poly: Pt[]) {
  const xs = poly.map((p) => p[0])
  const ys = poly.map((p) => p[1])
  return { x0: Math.min(...xs), x1: Math.max(...xs), y0: Math.min(...ys), y1: Math.max(...ys) }
}

/** Zone centre: the middle of its bounding box (the rule every label and pin uses). */
export function zoneCentre(poly: Pt[]): Pt {
  const b = bbox(poly)
  return [(b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2]
}

/** Same as zoneCentre, as {x, y}. */
export function zoneCentreXY(poly: Pt[]): { x: number; y: number } {
  const [x, y] = zoneCentre(poly)
  return { x, y }
}
