// Owner planning: "what if it gets busier?" and "will the suggestion help?"
import type { CheckoutState, LineMode, WhatIfId } from './scenario'

// ---------------------------------------------------------------------------------------------
// Owner-facing planning: "what if it gets busier?" and "will the suggestion help?"
// ---------------------------------------------------------------------------------------------

/** Owner words for the walkway/entrance grade: A-B clear, C busy, D crowded, E-F blocked. */
export type Level = 'clear' | 'busy' | 'crowded' | 'blocked'

export type Situation =
  | 'as_now' // keep today's live demand (only with from: 'live')
  | 'normal' // quiet weekday, ~5 customers/min to the till
  | 'lunch_rush' // builds to 12/min between minutes 5 and 20
  | 'weekend' // steady 9/min
  | 'sale_day' // 11/min with a 14/min peak
  | 'bus_group' // normal, then a tour group: 25/min for 2 minutes at minute 8
  | 'staff_break' // lunch-rush demand and the only cashier takes a 2 min break at minute 6

export interface PlanRequest {
  from: 'live' | 'fresh' // start from the current floor, or an empty shop at 12:00
  situation: Situation
  crowd_pct: number // -50..100: scales customers and passers-by (+30 = 30% busier)
  lanes: number // 1..site's staffed till count
  minutes: number // 10..30
  service_s?: number // seconds per customer, default 10
  /** The owner's own change, applied at action_at_s (default 0 = straight away). Omit to let Flowline choose. */
  action?: WhatIfId
  action_at_s?: number
  /** from 'live': take a new frozen copy of the live floor (otherwise reuse the last copy) */
  recopy?: boolean

  // ---- Control panel mode. When `checkouts` or `line` is present the request is in panel mode:
  // ---- `situation`, `crowd_pct`, `lanes` and `action` are ignored, and two futures run with the
  // ---- same customers and the same random numbers: "Do nothing" (the floor as copied/started)
  // ---- and "Your change" (the checkouts and line below). `others` still holds the stock responses.
  /** Customers heading to the checkouts per minute (absolute). Default: as copied (live) or the site default. */
  customers_per_min?: number
  /** People walking through the walkway per minute. Default: as copied or the site default. */
  passers_per_min?: number
  /** Things that happen during the run, both futures. */
  events?: PlanEvent[]
  /** The owner's change: the wanted state of each listed checkout from `at_s` (default 0 = right away).
   *  `service_s` is how fast that checkout serves and applies to BOTH futures (a condition, not a change). */
  checkouts?: CheckoutPlan[]
  /** Line layout in "Your change" from `line_at_s` (default 0). "Do nothing" keeps the copied layout. */
  line?: LineMode
  line_at_s?: number
}

export type PlanEventKind = 'tour_group' | 'lunch_rush' | 'cashier_break' | 'group_in_walkway'
/** tour_group: ~25 extra customers over 2 min. lunch_rush: arrivals ramp to double over 5 min and stay.
 *  cashier_break: the first open staffed checkout closes for 2 min. group_in_walkway: 6 people stand in the walkway 90 s. */
export interface PlanEvent {
  kind: PlanEventKind
  at_s: number
}

export interface CheckoutPlan {
  id: string
  open: boolean
  service_s?: number
  at_s?: number
}

/** The starting point of a plan, so the control panel can show "now" values and reset to them. */
export interface PlanStart {
  clock: string
  customers_per_min: number
  passers_per_min: number
  checkouts: CheckoutState[]
  line: LineMode
}

/** people: [x, y, code] with code 0 shopper, 1 passer-by, 2 staff, 3 group, 4 waiting in line. */
export interface PlanSample {
  t: number // seconds from the start of the plan
  clock: string // "12:06:30"
  queue: number
  walkway: number // people per m², smoothed
  walkway_level: Level
  entrance_level: Level
  wait_s: number // estimated wait for someone joining now
  lanes_open: number
  people: [number, number, number][]
}

export interface PlanSummary {
  blocked_min: number // minutes the walkway was crowded or blocked (LOS D or worse)
  first_block_clock: string | null // when it first got crowded or blocked
  avg_wait_s: number // for people who joined during the plan
  peak_queue: number
  worst_entrance: Level
  extra_staff_min: number // staff-minutes beyond one cashier
  gave_up: number // people who left the line
  walkway_clear_from_s: number | null // stays clear from here to the end (0 = never crowded; null = still crowded)
  walkway_clear_clock: string | null // "12:06:30"
}

export interface PlanRun {
  label: string // "Do nothing" / "Open lane 2 at 12:04"
  action: WhatIfId
  action_at_s: number | null // when the action is taken (s from start); null = never
  samples: PlanSample[] // one every 2 s
  summary: PlanSummary
}

export interface PlanResult {
  situation_label: string // "Lunch rush, 30% busier, 1 till"
  demand_note: string // "Customers to the till: 6 → 16 per min; one till serves 6 per min"
  baseline: PlanRun // do nothing
  suggested: PlanRun // the best response, taken when Flowline would raise it
  others: { action: WhatIfId; label: string; summary: PlanSummary }[] // the remaining responses
  verdict: string // one plain sentence: "Opening checkout 2 at 12:04 keeps the walkway clear: blocked 9 min → 1 min; waits 4:10 → 1:20."
  computed_ms: number
  /** Always present: the state the plan started from (copied live floor or fresh site). */
  start: PlanStart
}
