// Staff cost and decide-by time. Every number here is an ASSUMPTION shown to the owner as such.
import type { WhatIfId } from './api/types'
import { hhmm } from './util'

/** Assumed hourly wage for a staff member, in ringgit. One constant: change it here only. */
const WAGE_RM_PER_HOUR = 12.5
export const WAGE_NOTE = `assumed wage RM ${WAGE_RM_PER_HOUR.toFixed(2)}/h`

/** Assumed seconds before a move takes effect once the supervisor sends it. */
const SETUP_S_OPEN_CHECKOUT = 120
const SETUP_S_OTHER = 60
const setupSeconds = (action: WhatIfId): number => (action === 'open_lane_2' ? SETUP_S_OPEN_CHECKOUT : SETUP_S_OTHER)

/** "RM 2.08" for a number of staff-minutes at the assumed wage. */
const rmFromStaffMin = (staffMin: number): number => (staffMin * WAGE_RM_PER_HOUR) / 60
const rm = (v: number): string => `RM ${v.toFixed(2)}`
export const staffCostText = (staffMin: number): string => rm(rmFromStaffMin(staffMin))

/**
 * When the supervisor must send the move so it works before the walkway blocks.
 * `spillInS` = seconds until the line is predicted to reach the walkway (null = not expected).
 * Returns null when nothing is predicted, 'now' when it is too late to wait, else the clock time.
 */
export function decideBy(opts: { clockS: number | null; spillInS: number | null; blockingNow: boolean; action: WhatIfId }): { kind: 'now' } | { kind: 'at'; at: string; setupS: number } | null {
  if (opts.blockingNow) return { kind: 'now' }
  if (opts.spillInS === null || opts.clockS === null) return null
  const setupS = setupSeconds(opts.action)
  const slack = opts.spillInS - setupS
  if (slack <= 0) return { kind: 'now' }
  return { kind: 'at', at: hhmm(opts.clockS + slack), setupS }
}
