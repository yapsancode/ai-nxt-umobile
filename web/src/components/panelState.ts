import type { CheckoutPatch, CheckoutPlan, CheckoutState, Frame, LineMode, PlanEvent, PlanEventKind, PlanRequest, PlanStart, ScenarioControls } from '../api/types'
import type { ScenarioPatch } from '../api/client'
import { isSelfService } from '../api/types'
import { CHECKOUT_WORDS, type VenueWords } from '../venueWords'

/** What the owner has changed in the Simulate panel, on top of the starting point. */
export interface CheckoutEdit {
  open?: boolean
  service_s?: number
  /** seconds from the start of the run; 0 = right away */
  at_s: number
}
export interface PanelEdits {
  customers: number | null
  passers: number | null
  checkouts: Record<string, CheckoutEdit>
  line: LineMode | null
  lineAt: number
  events: PlanEvent[]
  /** A named behaviour bundle from the engine (weekday_lunch ...). null = today's behaviour. */
  behaviourPreset: string | null
  /** Advice from the Ask box: keep each line to about this many people (the layout's own queue capacity). Guidance only; the simulation does not enforce it. */
  lineLimit?: number | null
  /** From the Ask box's plan: hold the line at this many people (enforced in the After run: people who see a longer line are asked to come back). */
  lineHold?: number | null
  /** From the Ask box's plan: no new joiners until the line is down to this many, then it opens again. Simulate only. */
  cutoffUntil?: number | null
}
export const NO_EDITS: PanelEdits = { customers: null, passers: null, checkouts: {}, line: null, lineAt: 0, events: [], behaviourPreset: null }

/** The floor as the panel starts from. */
export interface PanelStart {
  clock: string
  customers: number
  passers: number
  checkouts: CheckoutState[]
  line: LineMode
}

export const AT_CHOICES: { v: number; t: string }[] = [
  { v: 0, t: 'now' },
  { v: 60, t: '+1 min' },
  { v: 120, t: '+2 min' },
  { v: 300, t: '+5 min' },
]
export const EVENT_AT_CHOICES: { v: number; t: string }[] = [
  { v: 0, t: '+0 min' },
  { v: 60, t: '+1 min' },
  { v: 120, t: '+2 min' },
  { v: 180, t: '+3 min' },
  { v: 300, t: '+5 min' },
  { v: 480, t: '+8 min' },
]

export const EVENT_WORD: Record<PlanEventKind, string> = {
  tour_group: 'Tour group',
  lunch_rush: 'Lunch rush',
  cashier_break: 'Cashier break',
  group_in_walkway: 'Group stops in walkway',
}
export const EVENT_HINT: Record<PlanEventKind, string> = {
  tour_group: 'About 25 extra customers over 2 minutes',
  lunch_rush: 'Customers per minute ramp to double over 5 minutes',
  cashier_break: 'The first open checkout closes for 2 minutes',
  group_in_walkway: '6 people stand in the walkway for 90 seconds',
}

const hasOwn = <T extends object>(o: T, k: string) => Object.prototype.hasOwnProperty.call(o, k)

/** Change one checkout; going back to its starting value drops the edit. */
export function editCheckout(edits: PanelEdits, start: PanelStart, id: string, patch: { open?: boolean; service_s?: number; at_s?: number }): PanelEdits {
  const base = start.checkouts.find((c) => c.id === id)
  if (!base) return edits
  const cur: CheckoutEdit = { at_s: 0, ...(hasOwn(edits.checkouts, id) ? edits.checkouts[id] : {}), ...patch }
  if (cur.open === base.open) {
    delete cur.open
  }
  if (cur.service_s === base.service_s) delete cur.service_s
  const next = { ...edits.checkouts }
  if (cur.open === undefined && cur.service_s === undefined) delete next[id]
  else next[id] = cur
  return { ...edits, checkouts: next }
}

export function effectiveCheckout(edits: PanelEdits, c: CheckoutState): CheckoutState & { changed: boolean; at_s: number } {
  const e = hasOwn(edits.checkouts, c.id) ? edits.checkouts[c.id] : undefined
  return { ...c, open: isSelfService(c.kind) ? true : (e?.open ?? c.open), service_s: e?.service_s ?? c.service_s, changed: e?.open !== undefined, at_s: e?.at_s ?? 0 }
}

export const editsActive = (e: PanelEdits) => Object.keys(e.checkouts).length > 0 || e.line !== null || e.lineHold != null || e.cutoffUntil != null

/** The `checkouts` of a plan request: the wanted state of each changed checkout. */
export function planCheckouts(edits: PanelEdits, start: PanelStart): CheckoutPlan[] {
  const out: CheckoutPlan[] = []
  for (const c of start.checkouts) {
    const e = hasOwn(edits.checkouts, c.id) ? edits.checkouts[c.id] : undefined
    if (!e) continue
    const open = e.open ?? c.open
    out.push({ id: c.id, open, ...(e.service_s !== undefined ? { service_s: e.service_s } : {}), ...(e.open !== undefined ? { at_s: e.at_s } : {}) })
  }
  return out
}

/** Stock responses the panel can send to the floor team, for the changes made right away. */
export type SendAction = 'open_lane_2' | 'fold_line' | 'reroute' | 'single_line' | 'close_checkout'

export function sendActions(edits: PanelEdits, start: PanelStart): { actions: (SendAction)[]; later: boolean; unsendable: boolean } {
  const actions: (SendAction)[] = []
  let later = false
  let unsendable = false
  for (const c of start.checkouts) {
    const e = hasOwn(edits.checkouts, c.id) ? edits.checkouts[c.id] : undefined
    if (!e || e.open === undefined) continue
    if (e.at_s !== 0) later = true
    else if (e.open && !isSelfService(c.kind)) actions.push('open_lane_2')
    else if (!e.open && !isSelfService(c.kind)) actions.push('close_checkout')
    else unsendable = true
  }
  if (edits.line !== null && edits.line !== start.line) {
    if (edits.lineAt !== 0) later = true
    else {
      const a = edits.line === 'folded' ? 'fold_line' : edits.line === 'into_aisle' ? 'reroute' : edits.line === 'shared' ? 'single_line' : null
      if (a) actions.push(a)
      else unsendable = true
    }
  }
  return { actions, later, unsendable }
}

// ---------------------------------------------------------------- starting point from the live floor

/** Checkout rows for the live floor: the server's list, or (older server) made from the frame's lanes. */
export function checkoutRows(c: ScenarioControls | null, frame: Frame | null, w: VenueWords = CHECKOUT_WORDS): CheckoutState[] {
  if (c?.checkouts && c.checkouts.length > 0) return c.checkouts
  const lanes = frame?.lanes ?? []
  const svc = c?.service_s ?? 10
  let staffed = 0
  let self = 0
  return lanes.map((l, i) => {
    const kind = l.kind ?? 'staffed'
    const n = isSelfService(kind) ? ++self : ++staffed
    return {
      id: l.id && l.label ? l.id : `c${i + 1}`,
      label: l.label ?? (kind === 'self_checkout' ? `Self-checkout ${n}` : kind === 'kiosk' ? `Kiosk ${n}` : `${w.Lane} ${n}`),
      kind,
      open: isSelfService(kind) ? true : l.open,
      service_s: l.service_s ?? svc,
    } as CheckoutState
  })
}

export function lineOf(c: Pick<ScenarioControls, 'single_line' | 'reroute' | 'barrier'> | null): LineMode {
  if (!c) return 'normal'
  if (c.single_line) return 'shared'
  if (c.reroute) return 'into_aisle'
  return c.barrier === 'folded' ? 'folded' : 'normal'
}

/** An older server does not know `line`: send the three fields it does know. */
export const legacyLine = (m: LineMode): ScenarioPatch => ({ single_line: m === 'shared', reroute: m === 'into_aisle', barrier: m === 'folded' ? 'folded' : 'straight' })

export const fromPlanStart = (s: PlanStart): PanelStart => ({ clock: s.clock.slice(0, 5), customers: Math.round(s.customers_per_min), passers: Math.round(s.passers_per_min), checkouts: s.checkouts, line: s.line })

export function startFromLive(c: ScenarioControls | null, frame: Frame | null, w: VenueWords = CHECKOUT_WORDS): PanelStart {
  return {
    clock: (frame?.clock ?? '').slice(0, 5),
    customers: Math.round(c?.checkout_per_min ?? frame?.forecast.arrivals_per_min ?? 6),
    passers: Math.round(c?.passers_per_min ?? 12),
    checkouts: checkoutRows(c, frame, w),
    line: lineOf(c),
  }
}

/** Live demo feed: open or close one checkout. Older servers only know the count of staffed checkouts. */
export function liveCheckoutPatch(c: ScenarioControls, rows: CheckoutState[], id: string, patch: Omit<CheckoutPatch, 'id'>): ScenarioPatch {
  if (c.checkouts) return { checkouts: [{ id, ...patch }] }
  if (patch.open === undefined) return { service_s: patch.service_s }
  const staffed = rows.filter((r) => !isSelfService(r.kind))
  const open = staffed.filter((r) => (r.id === id ? patch.open : r.open)).length
  return { tills: Math.max(1, open) }
}

// ---------------------------------------------------------------- one panel request, and the two-situations mode

/** The one PlanRequest the panel builds from its edits. Both Simulate modes use it, so a side in "Two situations" is run exactly like "A fix". */
export function panelRequest(edits: PanelEdits, st: PanelStart | null, from: 'live' | 'fresh', minutes: number, liveLanes: number): PlanRequest {
  // an older server only knows one stock change; panel mode ignores these
  const stock = st
    ? sendActions({ ...edits, checkouts: Object.fromEntries(Object.entries(edits.checkouts).map(([k, v]) => [k, { ...v, at_s: 0 }])) }, st).actions.find((a): a is Exclude<SendAction, 'close_checkout'> => a !== 'close_checkout')
    : undefined
  return {
    from,
    situation: from === 'live' ? 'as_now' : 'normal',
    crowd_pct: 0,
    lanes: from === 'live' ? liveLanes : 1,
    minutes,
    action: stock ?? 'do_nothing',
    action_at_s: 0,
    ...(edits.customers !== null ? { customers_per_min: edits.customers } : {}),
    ...(edits.passers !== null ? { passers_per_min: edits.passers } : {}),
    ...(edits.events.length > 0 ? { events: edits.events } : {}),
    checkouts: st ? planCheckouts(edits, st) : [],
    line: edits.line ?? st?.line ?? 'normal',
    line_at_s: edits.lineAt,
    ...(edits.lineHold != null || edits.cutoffUntil != null
      ? { line_rule: { ...(edits.lineHold != null ? { hold: edits.lineHold } : {}), ...(edits.cutoffUntil != null ? { cutoff_until: edits.cutoffUntil } : {}) }, line_rule_at_s: 0 }
      : {}),
    ...(edits.behaviourPreset ? { behaviour_preset: edits.behaviourPreset } : {}),
    space_use: true,
    seed: 42,
  }
}

/** "Compare" switch on Simulate: one fix against doing nothing, or two situations of your own side by side. */
export type CompareMode = 'fix' | 'two'
export type Side = 'A' | 'B'
export interface TwoSides {
  A: PanelEdits
  B: PanelEdits
}

/** Short heading for one side, e.g. "6/min · 1 checkout"; only what differs from the starting point is added. */
export function sideSummary(edits: PanelEdits, start: PanelStart, lane: string, lanes: string): string {
  const open = start.checkouts.map((c) => effectiveCheckout(edits, c)).filter((c) => !isSelfService(c.kind) && c.open).length
  const parts = [`${edits.customers ?? start.customers}/min`, `${open} ${open === 1 ? lane : lanes}`]
  if (edits.passers !== null && edits.passers !== start.passers) parts.push(`${edits.passers} passing/min`)
  if (edits.events.length > 0) parts.push(edits.events.length === 1 ? EVENT_WORD[edits.events[0].kind].toLowerCase() : `${edits.events.length} events`)
  if (edits.line !== null && edits.line !== start.line) parts.push(`line ${edits.line === 'into_aisle' ? 'in aisle' : edits.line}`)
  return parts.join(' · ')
}
