import { createContext, useContext } from 'react'
import type { Frame, Level, Los, Me, Pt, Space, Task, ZoneRecord } from './api/types'
import { CHECKOUT_WORDS, venueText, venueWords, type VenueWords } from './venueWords'

export interface AppState {
  frame: Frame | null
  online: boolean
  space: Space | null
}
export const AppCtx = createContext<AppState>({ frame: null, online: false, space: null })
export const useApp = () => useContext(AppCtx)
/** The nouns (checkout / counter / gate / kiosk / till) of the floor on screen. */
export const useVenue = (): VenueWords => venueWords(useApp().space)

/** Who is signed in (null while open/local) and how to leave. */
export interface Session {
  me: Me
  leave: () => void
}
export const SessionCtx = createContext<Session | null>(null)
export const useSession = () => useContext(SessionCtx)

/** Clock text "12:04:09" → seconds, or null. */
export const clockSecs = (c: string | null | undefined): number | null => {
  if (!c) return null
  const [h, m, s] = c.split(':').map(Number)
  return Number.isFinite(h) && Number.isFinite(m) ? h * 3600 + m * 60 + (s || 0) : null
}
export const hms = (c: string) => c.slice(0, 8)
/** " (11 s)" between two clock strings, or "". */
export const gap = (a: string | null, b: string | null) => {
  const x = clockSecs(a)
  const y = clockSecs(b)
  return x !== null && y !== null && y >= x ? ` (${Math.round(y - x)} s)` : ''
}

/** "sent by Tuan 12:04:09 · Aina got it 12:04:20 (11 s) · done 12:04:41" (names only when the server knows them). */
export function taskLine(t: Task): string {
  const parts = [`${t.sent_by ? `sent by ${t.sent_by} ` : 'sent '}${hms(t.created)}`]
  if (t.ack) parts.push(`${t.ack_by ? `${t.ack_by} got it` : 'got it'} ${hms(t.ack)}${gap(t.created, t.ack)}`)
  if (t.status === 'declined') parts.push(`${t.acted_by ? `${t.acted_by} can't` : "can't"}`)
  if (t.done) {
    const by = t.acted_by && t.acted_by !== t.ack_by ? ` by ${t.acted_by}` : ''
    parts.push(`done${by} ${hms(t.done)}${gap(t.ack ?? t.created, t.done)}`)
  }
  return parts.join(' · ')
}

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
  open_lane_2: 'Open another checkout',
  fold_line: 'Fold the line inside the barriers',
  reroute: 'Send the line into the shop aisle',
  single_line: 'One shared line for all checkouts',
  close_checkout: 'Close the quiet checkout',
}

/** Short owner labels for buttons. */
export const SHORT_LABEL: Record<string, string> = {
  do_nothing: 'Do nothing',
  open_lane_2: 'Open another checkout',
  fold_line: 'Fold the line',
  reroute: 'Line into aisle',
  single_line: 'One shared line',
  close_checkout: 'Close a checkout',
}

export const ACTION_DONE: Record<string, string> = {
  do_nothing: 'Nothing changed',
  open_lane_2: 'Another checkout opened',
  fold_line: 'Line folded inside the barriers',
  reroute: 'Line sent into the shop aisle',
  single_line: 'One shared line started',
  close_checkout: 'Quiet checkout closed; cashier freed',
}

/** Owner words for server text: lane -> checkout, passage -> walkway, queue -> line (and an older server's "till" -> checkout). */
export function owner(text: string, w: VenueWords = CHECKOUT_WORDS): string {
  const t = text
    .replace(/\blane (\d)/gi, (_m, n: string) => `${w.lane} ${n}`)
    .replace(/\bLane (\d)/g, `${w.Lane} $1`)
    .replace(/\bpassage\b/g, 'walkway')
    .replace(/\bPassage\b/g, 'Walkway')
    .replace(/\bqueue\b/g, 'line')
    .replace(/\bQueue\b/g, 'Line')
  // an older server says "till" for a checkout; a venue with its own word keeps it
  return venueText(t.replace(/\btills\b/g, w.lanes).replace(/\bTills\b/g, w.Lanes).replace(/\btill\b/g, w.lane).replace(/\bTill\b/g, w.Lane), w)
}

export function levelOf(l: Los): Level {
  if (l === 'A' || l === 'B') return 'clear'
  if (l === 'C') return 'busy'
  if (l === 'D') return 'crowded'
  return 'blocked'
}

export const LEVEL_WORD: Record<Level, string> = { clear: 'Clear', busy: 'Busy', crowded: 'Crowded', blocked: 'Blocked' }
/** Same colours as the floor legend: clear = blue tint, busy = amber, crowded and blocked = red. */
export const LEVEL_TONE: Record<Level, Tone> = { clear: 'neutral', busy: 'amber', crowded: 'red', blocked: 'red' }

/** "1 min 20 s", "45 s", "2 min". */
export function dur(s: number): string {
  const t = Math.max(0, Math.round(s))
  if (t < 60) return `${t} s`
  const m = Math.floor(t / 60)
  const r = t % 60
  return r === 0 ? `${m} min` : `${m} min ${r} s`
}

/** Wait in owner words: "under a minute", "about 3 min". */
export function waitWords(s: number): string {
  if (s < 45) return 'under a minute'
  return `about ${Math.max(1, Math.round(s / 60))} min`
}

export function minutes(n: number): string {
  const r = Math.abs(n - Math.round(n)) < 0.05 ? String(Math.round(n)) : n.toFixed(1)
  return `${r} min`
}
