// Scenario Lab controls: checkouts, line layout, presets and events.
import type { Pt } from './floor'

export interface ScenarioControls {
  checkout_per_min: number // arrivals joining the checkout queue (organisers' slider, default 6)
  passers_per_min: number // people walking through the passage
  service_s: number // seconds per customer (default 10)
  walk_speed: number // m/s
  lane2: boolean
  /** Staffed tills open is the authority; lane2 mirrors tills >= 2. */
  tills: number
  single_line: boolean
  barrier: 'straight' | 'folded'
  reroute: boolean
  link: '5g' | 'wifi'
  speed: number // 1, 2, 5
  paused: boolean
  seed: number
  /** How people behave (patience, balking ...); the line hold sets `balk_at` here. */
  behaviour?: Record<string, unknown>
  /** Every checkout on the floor, in display order (staffed first, then self-checkouts). */
  checkouts: CheckoutState[]
}

/** Same list as the Rust `LaneKind`. Self-service: self_checkout and kiosk (always open); the rest are staffed. */
export type CheckoutKind = 'staffed' | 'self_checkout' | 'kiosk' | 'registration' | 'ticket_check' | 'clinic_desk' | 'food_stall'

/** People serve themselves here: always open, nobody opens or closes it. */
export const isSelfService = (k: CheckoutKind | undefined): boolean => k === 'self_checkout' || k === 'kiosk'

/** One checkout as the owner sees it. service_s = average seconds per customer at this checkout. */
export interface CheckoutState {
  id: string
  label: string // "Checkout 1", "Self-checkout 2"
  kind: CheckoutKind
  open: boolean // self-checkouts are always open
  service_s: number
}

/** POST /api/scenario may carry `checkouts`: change some checkouts by id (fields left out stay as they are). */
export interface CheckoutPatch {
  id: string
  open?: boolean
  service_s?: number
}

/** How the line is laid out. 'shared' = one snake line feeding every open checkout (sites with 3+ checkouts). */
export type LineMode = 'normal' | 'folded' | 'into_aisle' | 'shared'

/** GET /api/line-paths: where people would stand in each line layout on the active floor plan, so the
 *  UI can show the destination before the owner picks it. One entry per mode the site offers.
 *  `paths`: one polyline per line (standing spots in order, front of the line first), metres.
 *  `overflow`: where people stand once the lines are full (toward the walkway, or into the aisle). */
export interface LinePreview {
  mode: LineMode
  paths: Pt[][]
  overflow: Pt[]
}

export type Preset = 'observe' | 'spot' | 'respond'
export type ScenarioEvent = 'rush' | 'stationary_group' | 'camera_drop' | 'staff_break'

/** close_checkout: quiet time, close the least busy open checkout (from the quiet-time advice; never a what-if option). */
export type WhatIfId = 'do_nothing' | 'open_lane_2' | 'fold_line' | 'reroute' | 'single_line' | 'close_checkout'
