import type { AskAnswer, AskProposal } from '../api/types'

/** What "Open in Simulate" hands over: the question and the inputs the server used. */
export interface AskLoad {
  question: string
  /** busiest arrivals per minute in the profile (customers/min), when the profile is known */
  peak_per_min: number | null
  days_used: number | null
  synthetic: boolean
  expected_people: number | null
  weekday: string | null
  /** A control plan to apply to the AFTER side of Simulate and run at once ("Yes, apply it"). Nothing reaches the live floor. */
  proposal?: AskProposal | null
  /** Who worded the answer ('hy4', 'cli', 'template'...), for the banner's label. */
  source?: string | null
  /** From a capacity answer: Simulate starts from an empty shop with this many customers a minute (one more than the safe rate). */
  capacity?: { safe_per_min: number } | null
}

const KEY = 'flowline.ask.inputs'
export const ASK_EVENT = 'flowline:ask-inputs'

function profileValues(a: AskAnswer): number[] {
  const p = a.inputs_used?.profile
  if (!Array.isArray(p)) return []
  return p.map((v) => (typeof v === 'number' ? v : typeof v === 'object' && v && typeof v.arrivals === 'number' ? v.arrivals : NaN)).filter((v) => Number.isFinite(v))
}

export function toLoad(question: string, a: AskAnswer): AskLoad {
  const vals = profileValues(a)
  const d = a.inputs_used?.days_used
  const cap = a.intent?.kind === 'capacity' ? a.capacity : null
  return {
    question,
    // the profile is arrivals per 15 min; a capacity answer hands over one more than the safe rate, to watch where it starts to fail
    peak_per_min: cap ? cap.safe_per_min + 1 : vals.length > 0 ? Math.max(...vals) / 15 : null,
    capacity: cap ? { safe_per_min: cap.safe_per_min } : null,
    days_used: Array.isArray(d) ? d.length : typeof d === 'number' ? d : null,
    synthetic: a.inputs_used?.synthetic !== false,
    expected_people: a.intent?.expected_people ?? null,
    weekday: a.intent?.weekday ? a.intent.weekday.charAt(0).toUpperCase() + a.intent.weekday.slice(1) : null,
  }
}

/** Hand the answer's inputs to Simulate and go there (Simulate reads them on open or on the event). */
export function askToSimulate(question: string, a: AskAnswer) {
  const load = toLoad(question, a)
  try {
    window.sessionStorage.setItem(KEY, JSON.stringify(load))
  } catch {
    /* private mode: the event below still reaches an open Simulate */
  }
  if (window.location.hash.startsWith('#/simulate')) window.dispatchEvent(new CustomEvent(ASK_EVENT, { detail: load }))
  else window.location.hash = '#/simulate'
}

/** "Yes, apply it": hand the plan to Simulate (open or already open) to apply to the After side and run. */
export function proposalToSimulate(question: string, a: AskAnswer) {
  if (!a.proposal) return
  const load: AskLoad = { ...toLoad(question, a), peak_per_min: null, proposal: a.proposal, source: a.source ?? null }
  try {
    window.sessionStorage.setItem(KEY, JSON.stringify(load))
  } catch {
    /* private mode: the event below still reaches an open Simulate */
  }
  if (window.location.hash.startsWith('#/simulate')) window.dispatchEvent(new CustomEvent(ASK_EVENT, { detail: load }))
  else window.location.hash = '#/simulate'
}

/** Take (and clear) what was handed over, if anything. */
export function takeAskLoad(): AskLoad | null {
  try {
    const s = window.sessionStorage.getItem(KEY)
    if (!s) return null
    window.sessionStorage.removeItem(KEY)
    return JSON.parse(s) as AskLoad
  } catch {
    return null
  }
}
