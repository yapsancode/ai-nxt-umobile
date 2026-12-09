// Live frame: alerts, forecast, tasks, devices, rooms.
import type { Grade, Los, Person, ZoneRecord } from './floor'
import type { CheckoutKind, WhatIfId } from './scenario'

export type AlertLevel = 'ok' | 'watch' | 'review' | 'alert' | 'critical'

export interface Alert {
  level: AlertLevel
  title: string
  reason: string
  zone: string
  since: string | null
  overlap_s: number
  confidence: number
  frame_age_s: number
  ai_text?: string | null
}

export interface Forecast {
  arrivals_per_min: number
  capacity_per_min: number
  queue_now: number
  queue_in_3min: number
  spill_in_s: number | null // null = not expected
  passage_los_in_3min: Los
}

/** The walkway and entrance one minute after a task was done; a zone with no camera reading is null. */
export interface TaskRouteCheck {
  task_ids: number[]
  checked_at: string
  passage: Grade | null
  entrance: Grade | null
}

export interface Task {
  id: number
  action: WhatIfId
  title: string
  zone: string
  status: 'sent' | 'acknowledged' | 'done' | 'declined'
  created: string
  ack: string | null
  done: string | null
  /** Recorded check of the walkway and entrance after Done; absent until it has run. */
  route_check?: TaskRouteCheck
  /** Session name of whoever sent it (absent when the server is open, i.e. no room code). */
  sent_by?: string
  /** Who pressed Got it. */
  ack_by?: string
  /** Who made the latest change (Got it, Done or Can't). */
  acted_by?: string
  /** W1 team: who it was sent to (absent = everyone), where to go, and the card state. */
  assignee?: number | string | null
  assignee_name?: string | null
  /** Pin for the phone card: either nested or flat x/y/label. */
  pin?: { x: number; y: number; label?: string } | null
  x?: number
  y?: number
  label?: string
  state?: 'sent' | 'accepted' | 'on_way' | 'done' | 'cant'
  cant_reason?: string | null
}

export type Role = 'manager' | 'staff'

/** A device with an open live stream. */
export interface Device {
  name: string
  role: Role
  since: string // ISO-8601 UTC, when it joined
}

/** GET /api/me and POST /api/join. `room` is null when the server is open (no room code). */
export interface Me {
  name: string
  role: Role
  room: string | null
}

/** GET /api/health: public, never contains the room code. */
export interface Health {
  ok: boolean
  room_required: boolean
  started_at: string
  devices: number
}

/** The quiet-time advice: the floor has been calm for 2+ min and one open checkout can close. */
export interface StaffingAdvice {
  kind: 'close'
  lane_id: string
  label: string
  busy_pct: number
  customers_per_min: number
  capacity_after_per_min: number
  since: string
  title: string
  reason: string
}

export interface Frame {
  t: number // sim seconds since start
  clock: string // "12:06:14"
  scenario: boolean
  paused: boolean
  speed: number
  people: Person[]
  site_id: string // which built-in site is running
  lanes_open: number
  /** One entry per checkout (staffed or self-checkout); the count is not always 2. */
  /** busy_pct: how busy over about the last 5 min it was open, 0-100 (missing on an older server). */
  lanes: { id: string; label: string; kind: CheckoutKind; open: boolean; queue: number; serving: boolean; busy: boolean; service_s: number; busy_pct?: number }[]
  /** Quiet time: a checkout that could close. Absent when there is none (and on an older server). */
  staffing?: StaffingAdvice
  barrier: 'straight' | 'folded'
  reroute: boolean
  records: ZoneRecord[]
  passage: Grade
  entrance: Grade
  alert: Alert
  forecast: Forecast
  queue: { length: number; est_wait_s: number; abandoned: number }
  link: { mode: '5g' | 'wifi'; latency_ms: number; frame_age_s: number; dropped_pct: number }
  trend: { clock: string; queue: number; passage_density: number }[] // last 10 min, one point per 10 s
  heat: { cell_m: number; cols: number; rows: number; values: number[] } // density p/m², row-major, row 0 at y=0
  tasks: Task[]
  devices: Device[] // sessions with an open stream; empty when the server is open
}
