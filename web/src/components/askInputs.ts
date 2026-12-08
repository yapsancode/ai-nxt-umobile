import type { AskAnswer } from '../api/types'

/** What "Open in Simulate" hands over: the question and the inputs the server used. */
export interface AskLoad {
  question: string
  /** busiest arrivals per minute in the profile (customers/min), when the profile is known */
  peak_per_min: number | null
  days_used: number | null
  synthetic: boolean
  expected_people: number | null
  weekday: string | null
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
  return {
    question,
    // the profile is arrivals per 15 min
    peak_per_min: vals.length > 0 ? Math.max(...vals) / 15 : null,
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
