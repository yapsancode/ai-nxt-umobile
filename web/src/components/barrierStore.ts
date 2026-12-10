// One shared status of the line barrier for the floor views, the Live chip, the Team card and Results.
// GET /api/barrier every 2 s while at least one of them is on screen. A server without the endpoint
// (404 / solo mode) gives `null` and the feature stays hidden.
import { useSyncExternalStore } from 'react'
import { api } from '../api/client'
import type { BarrierMode, BarrierStatus } from '../api/types'

let status: BarrierStatus | null = null
let watchers = 0
let timer: number | undefined
let missing = false
const subs = new Set<() => void>()
const emit = () => subs.forEach((f) => f())

const poll = () => {
  api
    .barrier()
    .then((s) => {
      if (s === null) {
        missing = true
        window.clearInterval(timer) // an older server: stop asking
        timer = undefined
      } else status = s
      emit()
    })
    .catch(() => undefined) // a blip keeps the last answer
}

const sub = (f: () => void) => {
  subs.add(f)
  if (++watchers === 1) {
    missing = false
    poll()
    timer = window.setInterval(poll, 2000)
  }
  return () => {
    subs.delete(f)
    if (--watchers === 0) {
      window.clearInterval(timer)
      timer = undefined
    }
  }
}

/** The barrier status, or null when the server has none (older server, solo mode) or has not answered yet. */
const noSub = () => () => undefined
export const useBarrier = (enabled = true): BarrierStatus | null => useSyncExternalStore(enabled ? sub : noSub, () => (enabled ? status : null), () => null)
export const barrierMissing = () => missing

/** Change the mode (manager). Updates the shared status at once from the answer. */
export async function setBarrierMode(mode: BarrierMode): Promise<void> {
  status = await api.setBarrier(mode)
  emit()
}

/** The barrier is drawn on the floor only when it is switched on and the plan has a place for it. */
export const barrierOnFloor = (b: BarrierStatus | null): b is BarrierStatus & { pos: [number, number] } => !!b && b.mode !== 'off' && b.pos !== null

export const MODE_WORD: Record<BarrierMode, string> = { off: 'off', auto: 'automatic', open: 'open', closed: 'closed' }

/** What the mode does, in plain words. */
export function modeSentence(b: BarrierStatus): string {
  switch (b.mode) {
    case 'auto':
      return `Automatic: lets people in while the line has room for about ${b.hold_at}.`
    case 'open':
      return 'Open: everyone walks in; the line is not held.'
    case 'closed':
      return 'Closed: nobody is let in until you change this.'
    default:
      return 'Off: customers can check in, but nothing holds the line.'
  }
}

/** True for the short moment after the barrier moved (the server sets pulse_until). */
export const pulsing = (b: BarrierStatus | null): boolean => !!b?.pulse_until && Date.parse(b.pulse_until) > Date.now()

// ---- the little text card that opens when the gate on the floor is tapped (shared by the 2D and 3D views)
let cardOpen = false
const cardSubs = new Set<() => void>()
const cardSub = (f: () => void) => {
  cardSubs.add(f)
  return () => void cardSubs.delete(f)
}
export function setBarrierCard(v: boolean): void {
  if (cardOpen === v) return
  cardOpen = v
  cardSubs.forEach((f) => f())
}
export const useBarrierCard = () => useSyncExternalStore(cardSub, () => cardOpen, () => cardOpen)

/** The one line the tap card and the chip read: "Barrier · automatic · open · holds the line at about 5 · 2 waiting to be called". */
export function barrierLine(b: BarrierStatus): string {
  const parts = ['Barrier', MODE_WORD[b.mode], b.state === 'open' ? 'open' : 'closed']
  if (b.mode === 'auto') parts.push(`holds the line at about ${b.hold_at}`)
  parts.push(`${b.waiting} waiting to be called`)
  return parts.join(' · ')
}
