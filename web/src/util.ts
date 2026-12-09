import { createContext, useContext } from 'react'
import type { Frame, Level, Los, Me, Space, Task, WhatIfId, ZoneRecord } from './api/types'
import { CHECKOUT_WORDS, staffedVenueWords, venueText, venueWords, type VenueWords } from './venueWords'

export interface AppState {
  frame: Frame | null
  online: boolean
  space: Space | null
}
export const AppCtx = createContext<AppState>({ frame: null, online: false, space: null })
export const useApp = () => useContext(AppCtx)
/** The nouns (checkout / counter / gate / kiosk / till) of the floor on screen. */
export const useVenue = (): VenueWords => venueWords(useApp().space)
/** The noun of the lanes a person staffs, for wording about staff ("counters open"). Same as useVenue except in a mixed hall (kiosks + help counters). */
export const useStaffedVenue = (): VenueWords => staffedVenueWords(useApp().space)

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
const hms = (c: string) => c.slice(0, 8)
/** " (11 s)" between two clock strings, or "". */
const gap = (a: string | null, b: string | null) => {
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

const pad2 = (n: number) => String(n).padStart(2, '0')

/** "3:05" from seconds. */
export function mmss(s: number): string {
  const t = Math.max(0, Math.round(s))
  return `${Math.floor(t / 60)}:${pad2(t % 60)}`
}

/** "12:07" from a clock in seconds of the day. */
export const hhmm = (secs: number): string => {
  const s = Math.max(0, Math.round(secs))
  return `${pad2(Math.floor(s / 3600) % 24)}:${pad2(Math.floor(s / 60) % 60)}`
}

/**
 * The name of whatever wrote an AI text: 'HY4 (WorkBuddy CLI)' for the CLI, 'HY4' for the API with an hy4* model
 * (or none named), the model name for any other API model, 'built-in' when AI is off or the call failed.
 * `source` is what the server sends: 'hy4' (API), 'cli', 'fallback' / 'template' (built-in text).
 */
export function aiLabel(source: string | null | undefined, model?: string | null): string {
  if (source === 'cli' || model?.includes('(WorkBuddy CLI)')) return 'HY4 (WorkBuddy CLI)'
  if (source !== 'hy4') return 'built-in'
  return !model || model.toLowerCase().startsWith('hy4') ? 'HY4' : model
}

/** Middle value (upper middle for an even count); null for an empty list. */
export function median(xs: number[]): number | null {
  return xs.length === 0 ? null : [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)]
}

export const f1 = (n: number) => n.toFixed(1)
export const f2 = (n: number) => n.toFixed(2)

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

export const ACTION_LABEL: Record<WhatIfId, string> = {
  do_nothing: 'Do nothing',
  open_lane_2: 'Open another checkout',
  fold_line: 'Fold the line inside the barriers',
  reroute: 'Send the line into the shop aisle',
  single_line: 'One shared line for all checkouts',
  close_checkout: 'Close the quiet checkout',
}

/** Short owner labels for buttons. */
export const SHORT_LABEL: Record<WhatIfId, string> = {
  do_nothing: 'Do nothing',
  open_lane_2: 'Open another checkout',
  fold_line: 'Fold the line',
  reroute: 'Line into aisle',
  single_line: 'One shared line',
  close_checkout: 'Close a checkout',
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



export function minutes(n: number): string {
  const r = Math.abs(n - Math.round(n)) < 0.05 ? String(Math.round(n)) : n.toFixed(1)
  return `${r} min`
}
