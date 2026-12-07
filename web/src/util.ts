import { createContext, useContext } from 'react'
import type { Frame, Los, Pt, Space, ZoneRecord } from './api/types'

export interface AppState {
  frame: Frame | null
  online: boolean
  space: Space | null
}
export const AppCtx = createContext<AppState>({ frame: null, online: false, space: null })
export const useApp = () => useContext(AppCtx)

export function losOf(d: number): Los {
  if (d < 0.31) return 'A'
  if (d < 0.43) return 'B'
  if (d < 0.72) return 'C'
  if (d < 1.08) return 'D'
  if (d < 2.15) return 'E'
  return 'F'
}

export type Tone = 'neutral' | 'amber' | 'red' | 'green'
/** Passage LOS: watch at C, alert at D, critical at E. */
export function losTone(l: Los): Tone {
  if (l === 'A' || l === 'B') return 'neutral'
  if (l === 'C') return 'amber'
  return 'red'
}
export const TONE_COLOR: Record<Tone, string> = {
  neutral: '#7FA2FF',
  amber: '#EDB045',
  red: '#FF6B5E',
  green: '#7ED79B',
}

export function mmss(s: number): string {
  const t = Math.max(0, Math.round(s))
  return `${Math.floor(t / 60)}:${String(t % 60).padStart(2, '0')}`
}

export const f1 = (n: number) => n.toFixed(1)
export const f2 = (n: number) => n.toFixed(2)

export function pointInPoly(p: Pt, poly: Pt[]): boolean {
  let inside = false
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [xi, yi] = poly[i]
    const [xj, yj] = poly[j]
    if (yi > p[1] !== yj > p[1] && p[0] < ((xj - xi) * (p[1] - yi)) / (yj - yi) + xi) inside = !inside
  }
  return inside
}

export function bbox(poly: Pt[]) {
  const xs = poly.map((p) => p[0])
  const ys = poly.map((p) => p[1])
  return { x0: Math.min(...xs), x1: Math.max(...xs), y0: Math.min(...ys), y1: Math.max(...ys) }
}

export function recordFor(space: Space | null, records: ZoneRecord[], kind: string): ZoneRecord | null {
  const z = space?.zones.find((q) => q.kind === kind)
  if (!z) return null
  return (
    records.find((r) => r.zone === z.id) ??
    records.find((r) => r.zone === z.label) ??
    records.find((r) => r.zone.toLowerCase().includes(kind)) ??
    null
  )
}

export const ACTION_LABEL: Record<string, string> = {
  do_nothing: 'Do nothing',
  open_lane_2: 'Open lane 2',
  fold_line: 'Fold the line',
  reroute: 'Reroute passers',
}
