// Staff cost and decide-by time. Every number here is an ASSUMPTION shown to the owner as such.

/** Assumed hourly wage for a staff member, in ringgit. One constant: change it here only. */
export const WAGE_RM_PER_HOUR = 12.5
export const WAGE_NOTE = `assumed wage RM ${WAGE_RM_PER_HOUR.toFixed(2)}/h`

/** Assumed seconds before a move takes effect once the supervisor sends it. */
export const SETUP_S_OPEN_CHECKOUT = 120
export const SETUP_S_OTHER = 60
export const setupSeconds = (action: string): number => (action === 'open_lane_2' ? SETUP_S_OPEN_CHECKOUT : SETUP_S_OTHER)

/** "RM 2.08" for a number of staff-minutes at the assumed wage. */
export const rmFromStaffMin = (staffMin: number): number => (staffMin * WAGE_RM_PER_HOUR) / 60
export const rm = (v: number): string => `RM ${v.toFixed(2)}`
export const staffCostText = (staffMin: number): string => rm(rmFromStaffMin(staffMin))

/** "12:07" from a clock in seconds. */
export const hhmm = (secs: number): string => {
  const s = Math.max(0, Math.round(secs))
  return `${String(Math.floor(s / 3600) % 24).padStart(2, '0')}:${String(Math.floor(s / 60) % 60).padStart(2, '0')}`
}

/**
 * When the supervisor must send the move so it works before the walkway blocks.
 * `spillInS` = seconds until the line is predicted to reach the walkway (null = not expected).
 * Returns null when nothing is predicted, 'now' when it is too late to wait, else the clock time.
 */
export function decideBy(opts: { clockS: number | null; spillInS: number | null; blockingNow: boolean; action: string }): { kind: 'now' } | { kind: 'at'; at: string; setupS: number } | null {
  if (opts.blockingNow) return { kind: 'now' }
  if (opts.spillInS === null || opts.clockS === null) return null
  const setupS = setupSeconds(opts.action)
  const slack = opts.spillInS - setupS
  if (slack <= 0) return { kind: 'now' }
  return { kind: 'at', at: hhmm(opts.clockS + slack), setupS }
}
