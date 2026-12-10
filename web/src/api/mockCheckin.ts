// MOCKCHECKIN: viewing aid only, off by default. Open the page with `?mockcheckin` in the address
// (e.g. /?mockcheckin#/checkin) and the check-in calls answer from here instead of the server.
// A ticket goes waiting -> called after ~10 s -> entered when the customer presses the button.
// To remove: delete this file and the lines marked MOCKCHECKIN in api/client.ts.
import type { BarrierMode, BarrierStatus, CheckinInfo, CheckinInsights, CheckinRecords, CheckinRequest, Ticket } from './types'

export const mockOn = (): boolean => {
  try {
    return new URLSearchParams(window.location.search).has('mockcheckin')
  } catch {
    return false
  }
}

const notFound = () => Object.assign(new Error('Not found'), { mockStatus: 404 })
let mode: BarrierMode = 'auto'
let pulseUntil = 0
let t: { token: string; number: string; at: number; entered: number; left: boolean; memberId?: string; name?: string } | null = null
const visits: Record<string, number> = {}
const gate = () => ({ mode, state: (mode === 'open' || (mode === 'auto' && Date.now() % 20000 < 14000) ? 'open' : 'closed') as 'open' | 'closed' })

function ticket(): Ticket {
  if (!t) throw notFound()
  const age = (Date.now() - t.at) / 1000
  const status = t.entered ? 'entered' : t.left ? 'left' : age >= 70 ? 'expired' : age >= 10 ? 'called' : 'waiting'
  const iso = (ms: number) => new Date(ms).toISOString()
  return {
    token: t.token,
    number: t.number,
    status,
    ahead: status === 'waiting' ? Math.max(0, 6 - Math.floor(age / 2)) : 0,
    est_wait_s: status === 'waiting' ? Math.max(5, 180 - age * 18) : 0,
    created_at: iso(t.at),
    called_at: age >= 10 ? iso(t.at + 10000) : undefined,
    enter_by: age >= 10 ? iso(t.at + 70000) : undefined,
    entered_at: t.entered ? iso(t.entered) : undefined,
    member: t.memberId ? { id: t.memberId, name: t.name, visits: visits[t.memberId] ?? 1 } : undefined,
    barrier: gate(),
  }
}

export const mockCheckin = {
  info: (): CheckinInfo => ({ site_name: 'Demo mini-mart', lane_noun: 'checkout', barrier: gate(), waiting: 6, in_line: 9, hold_at: 5, est_wait_s: 190, simulated: true }),
  create: (b: CheckinRequest): Ticket => {
    const memberId = b.member_id ?? (b.join ? `m-${Math.random().toString(36).slice(2, 8)}` : undefined)
    if (memberId) visits[memberId] = (visits[memberId] ?? 0) + 1
    t = { token: `tok${Date.now()}`, number: 'A-014', at: Date.now(), entered: 0, left: false, memberId, name: b.join?.name?.trim() || undefined }
    return ticket()
  },
  get: (token: string): Ticket => (t && t.token === token ? ticket() : (() => { throw notFound() })()),
  enter: (): Ticket => {
    const s = ticket()
    if (s.status !== 'called') throw Object.assign(new Error('It is not your turn yet'), { mockStatus: 409 })
    t!.entered = Date.now()
    return ticket()
  },
  leave: (): Ticket => {
    if (t) t.left = true
    return ticket()
  },
  barrier: (): BarrierStatus => ({
    ...gate(),
    hold_at: 5,
    in_line: 9,
    waiting: 6,
    called: 1,
    pos: [10, 8.5],
    pulse_until: Date.now() < pulseUntil ? new Date(pulseUntil).toISOString() : undefined,
    held_sim: 3,
    today: { checkins: 42, entered: 36, left_or_expired: 4, members: 11, returning: 5, avg_wait_s: 148 },
    by_hour: [9, 10, 11, 12, 13, 14, 15, 16].map((hour, i) => ({ hour, checkins: [3, 5, 8, 12, 7, 4, 2, 1][i], members: [1, 1, 3, 4, 2, 0, 0, 0][i] })),
    stored: 'memory',
    checkin_path: '/#/checkin',
  }),
  insights: (days: number): CheckinInsights => {
    const n = Math.min(days, 30)
    const d = Array.from({ length: n }, (_, i) => {
      const scans = 40 + ((i * 7) % 23)
      const checkins = Math.round(scans * 0.62)
      return { date: new Date(Date.now() - (n - 1 - i) * 86400000).toISOString().slice(0, 10), scans, checkins, entered: Math.round(checkins * 0.9), new_members: 2 + (i % 3), returning: 3 + ((i * 5) % 7) }
    })
    const sum = (k: 'scans' | 'checkins' | 'entered' | 'new_members' | 'returning') => d.reduce((a, x) => a + x[k], 0)
    const hrs = [9, 10, 11, 12, 13, 14, 15, 16, 17, 18]
    return {
      stored: 'memory',
      days: d,
      totals: { scans: sum('scans'), checkins: sum('checkins'), entered: sum('entered'), new_members: sum('new_members'), returning: sum('returning'), left_or_expired: sum('checkins') - sum('entered') },
      members: { total: sum('new_members'), returning: Math.round(sum('new_members') * 0.55), avg_visits: 2.4 },
      by_hour: hrs.map((hour, i) => ({ hour, checkins: [10, 22, 41, 78, 52, 30, 24, 36, 61, 40][i] * Math.ceil(n / 14), returning: [3, 6, 12, 25, 15, 8, 6, 11, 20, 12][i] * Math.ceil(n / 14) })),
      busiest_hour: 12,
      avg_wait_s: 148,
      kept: Math.round(sum('entered') * 0.18),
    }
  },
  records: (): CheckinRecords => {
    const ago = (m: number) => new Date(Date.now() - m * 60000).toISOString()
    return {
      stored: 'memory',
      totals: { members: 11, checkins: 42 },
      members: [0, 1, 2, 3].map((i) => ({ id_short: `M-${4821 + i * 17}`, name: i % 2 ? undefined : ['Aina', 'Raj'][i / 2], joined_at: ago(900 - i * 120), visits: 4 - i, last_visit: ago(i * 25 + 3), terms: 'v1' })),
      checkins: [0, 1, 2, 3, 4].map((i) => ({ number: `A-0${14 - i}`, status: (['waiting', 'called', 'entered', 'entered', 'left'] as const)[i], member: i % 2 === 0, created_at: ago(i * 6 + 1), called_at: i > 0 ? ago(i * 6) : undefined, entered_at: i > 1 && i < 4 ? ago(i * 6 - 0.5) : undefined, waited_s: i > 1 ? 95 + i * 20 : undefined, terms: 'v1' })),
    }
  },
  setMode: (m: BarrierMode): BarrierStatus => {
    mode = m
    pulseUntil = Date.now() + 2500
    return mockCheckin.barrier()
  },
}
