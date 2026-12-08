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

export interface HistoryProfile {
  weekday?: string
  days_used?: number
  synthetic?: boolean
  arrivals_15min?: number[]
}
