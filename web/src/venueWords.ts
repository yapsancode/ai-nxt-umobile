// One source of truth for the nouns the owner reads: "Checkout", "Counter", "Gate", "Kiosk" or "Till",
// taken from the labels of the plan's staffed lanes (the plan decides, never a site id).
import type { Space } from './api/types'

export type LaneNoun = 'checkout' | 'counter' | 'gate' | 'kiosk' | 'till'
export interface VenueWords {
  lane: LaneNoun
  lanes: string
  Lane: string
  Lanes: string
  line: 'line'
}

const NOUNS: LaneNoun[] = ['checkout', 'counter', 'gate', 'kiosk', 'till']
/** Kinds people serve themselves at (no staff opens or closes them). */
const SELF_SERVICE = new Set(['self_checkout', 'kiosk'])
type Lanes = Pick<Space, 'service_points'>

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)
export const makeWords = (lane: LaneNoun): VenueWords => ({ lane, lanes: `${lane}s`, Lane: cap(lane), Lanes: `${cap(lane)}s`, line: 'line' })
export const CHECKOUT_WORDS: VenueWords = makeWords('checkout')

/** The staffed lanes of a plan (kind left out means staffed). */
const staffedLanes = (space: Lanes) => space.service_points.flatMap((p) => p.lanes).filter((l) => !SELF_SERVICE.has(l.kind ?? 'staffed'))

/** Noun of the staffed lanes' labels without the trailing number; the majority wins, 'checkout' when unclear. */
export function venueWords(space: Lanes | null | undefined): VenueWords {
  if (!space) return CHECKOUT_WORDS
  const n = new Map<LaneNoun, number>()
  for (const l of staffedLanes(space)) {
    const w = (l.label ?? '').replace(/[\d\s]+$/, '').trim().toLowerCase() as LaneNoun
    if (NOUNS.includes(w)) n.set(w, (n.get(w) ?? 0) + 1)
  }
  let best: LaneNoun = 'checkout'
  let top = 0
  for (const w of NOUNS) if ((n.get(w) ?? 0) > top) [best, top] = [w, n.get(w) ?? 0]
  return makeWords(best)
}

/** The plan's own label for a lane id ("Counter 2"); falls back to the venue noun plus its place in the list. */
export function laneLabel(space: Lanes | null | undefined, laneId: string): string {
  const w = venueWords(space)
  const all = space?.service_points.flatMap((p) => p.lanes) ?? []
  const i = all.findIndex((l) => l.id === laneId)
  if (i < 0) return w.Lane
  return all[i].label ?? `${SELF_SERVICE.has(all[i].kind ?? 'staffed') ? (all[i].kind === 'kiosk' ? 'Kiosk' : 'Self-checkout') : w.Lane} ${i + 1}`
}

/** Words written for checkouts, in this venue's noun ("self-checkout" stays). Checkout venues pass through unchanged. */
export function venueText(text: string, w: VenueWords): string {
  if (w.lane === 'checkout') return text
  return text
    .split(/(self-checkout)/i)
    .map((part, i) =>
      i % 2 === 1
        ? part
        : part
            .replace(/checkouts/g, w.lanes)
            .replace(/checkout/g, w.lane)
            .replace(/Checkouts/g, w.Lanes)
            .replace(/Checkout/g, w.Lane),
    )
    .join('')
}
