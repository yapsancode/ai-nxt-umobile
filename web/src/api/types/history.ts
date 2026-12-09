// History store (spec w1 B2): day summaries, read-only. The old GET /api/history (live event log)
// is `HistoryEvent`; the new one answers with these when asked with ?site=.

export interface HistoryDay {
  date: string
  synthetic?: boolean
  arrivals_15min?: number[]
  served?: number
  mean_wait_s?: number
  p90_wait_s?: number
  peak_line?: number
  peak_time?: string
  walkway_blocked_min?: number
  service_mean_s?: number
  staffing_15min?: number[]
}

/** GET /api/staffing?weekday=sat&target_wait_s=60: a staffing plan per 15 min from the stored
 *  history, checked by simulating the day with the plan and with peak staffing all day. */
export interface StaffBlock {
  start: string // "HH:MM"
  customers_per_min: number
  checkouts: number // staffed checkouts open
  wait_est_s: number // Erlang C estimate; -1 = cannot keep up
}
export interface StaffChange {
  at: string
  from: number
  to: number
  words: string
}
export interface DayOutcome {
  policy: 'fixed' | 'adaptive'
  staff_min: number
  avg_wait_s: number
  p90_wait_s: number
  walkway_blocked_min: number
  gave_up: number
  served: number
  busy_pct: number
}
export interface StaffingPlan {
  site: string
  site_name: string
  weekday: string
  days_used: number
  synthetic: boolean
  plan: {
    target_wait_s: number
    service_s: number
    max_checkouts: number
    blocks: StaffBlock[]
    changes: StaffChange[]
    fixed: DayOutcome
    adaptive: DayOutcome
    staff_min_saved: number
    seed: number
    notes: string[]
  }
}

export interface HistoryProfile {
  weekday?: string
  days_used?: number
  synthetic?: boolean
  arrivals_15min?: number[]
}
