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
const makeWords = (lane: LaneNoun): VenueWords => ({ lane, lanes: `${lane}s`, Lane: cap(lane), Lanes: `${cap(lane)}s`, line: 'line' })
export const CHECKOUT_WORDS: VenueWords = makeWords('checkout')

/** The staffed lanes of a plan (kind left out means staffed). */
const staffedLanes = (space: Lanes) => space.service_points.flatMap((p) => p.lanes).filter((l) => !SELF_SERVICE.has(l.kind ?? 'staffed'))

type Lane = Space['service_points'][number]['lanes'][number]

/** The noun a lane's own label names ("Kiosk 3" -> kiosk); an unlabelled kiosk is still a kiosk. */
const nounOf = (l: Lane): LaneNoun | null => {
  const w = (l.label ?? '').replace(/[\d\s]+$/, '').trim().toLowerCase() as LaneNoun
  if (NOUNS.includes(w)) return w
  return !l.label && l.kind === 'kiosk' ? 'kiosk' : null
}

/** Noun of all the lanes' labels without the trailing number (the venue's word: a hall of 7 kiosks and 2 help counters is "kiosks");
 * the majority wins, 'checkout' when unclear. */
export function venueWords(space: Lanes | null | undefined): VenueWords {
  return majorityWords(space ? space.service_points.flatMap((p) => p.lanes) : null)
}

/** Same, but only the lanes a person staffs: for wording about staff ("counters open", "another counter"). */
export function staffedVenueWords(space: Lanes | null | undefined): VenueWords {
  return majorityWords(space ? staffedLanes(space) : null)
}

function majorityWords(lanes: Lane[] | null): VenueWords {
  if (!lanes) return CHECKOUT_WORDS
  const n = new Map<LaneNoun, number>()
  for (const l of lanes) {
    const w = nounOf(l)
    if (w) n.set(w, (n.get(w) ?? 0) + 1)
  }
  let best: LaneNoun = 'checkout'
  let top = 0
  for (const w of NOUNS) if ((n.get(w) ?? 0) > top) [best, top] = [w, n.get(w) ?? 0]
  return makeWords(best)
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
