// Customer check-in and the automated line barrier (GET/POST /api/checkin..., /api/barrier).
// Times are RFC 3339. The customer endpoints need no login; /api/barrier is manager only.

export type BarrierMode = 'off' | 'auto' | 'open' | 'closed'
export type BarrierGate = 'open' | 'closed'
export interface BarrierBrief {
  mode: BarrierMode
  state: BarrierGate
}

export interface CheckinInfo {
  site_name: string
  /** checkout / counter / gate / kiosk, the venue's own word */
  lane_noun: string
  barrier: BarrierBrief
  waiting: number
  in_line: number
  hold_at: number
  est_wait_s: number
  simulated: true
}

export type TicketStatus = 'waiting' | 'called' | 'entered' | 'left' | 'expired'

export interface TicketMember {
  id: string
  name?: string
  visits: number
}

export interface Ticket {
  token: string
  /** e.g. 'A-014' */
  number: string
  status: TicketStatus
  ahead: number
  est_wait_s: number
  created_at: string
  called_at?: string
  enter_by?: string
  entered_at?: string
  member?: TicketMember
  barrier: BarrierBrief
}

export interface CheckinRequest {
  member_id?: string
  join?: { name?: string }
  /** version of the check-in terms the customer agreed to */
  terms?: string
}

export interface BarrierToday {
  checkins: number
  entered: number
  left_or_expired: number
  members: number
  returning: number
  avg_wait_s: number
}

export interface BarrierHour {
  hour: number
  checkins: number
  members: number
}

export interface BarrierStatus {
  mode: BarrierMode
  state: BarrierGate
  hold_at: number
  in_line: number
  waiting: number
  called: number
  /** where the gate stands on the floor, metres; null when the plan has no place for it */
  pos: [number, number] | null
  pulse_until?: string
  held_sim: number
  today: BarrierToday
  by_hour: BarrierHour[]
  stored: 'sqlite' | 'memory'
  checkin_path: string
}

/** GET /api/checkin/records (manager): what the check-in store holds, newest first. */
export interface CheckinRecords {
  stored: 'sqlite' | 'memory'
  totals: { members: number; checkins: number }
  members: { id_short: string; name?: string; joined_at: string; visits: number; last_visit: string; terms?: string }[]
  checkins: { number: string; status: TicketStatus; member: boolean; created_at: string; called_at?: string; entered_at?: string; waited_s?: number; terms?: string }[]
}

/** GET /api/checkin/insights?days=N (manager): customer numbers for the Results page. `days` is oldest first. */
export interface CheckinInsights {
  stored: 'sqlite' | 'memory'
  days: { date: string; scans: number; checkins: number; entered: number; new_members: number; returning: number }[]
  totals: { scans: number; checkins: number; entered: number; new_members: number; returning: number; left_or_expired: number }
  members: { total: number; returning: number; avg_visits: number }
  by_hour: { hour: number; checkins: number; returning: number }[]
  busiest_hour: number | null
  avg_wait_s: number
  /** waited for the barrier and still came in */
  kept: number
}
