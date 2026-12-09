// Live graph data: a small client-side store of measured samples, plus pure helpers that turn it and a
// forecast into the ChartRun the shared FlowChart draws. Nothing here talks to the network.
import type { Frame, Level, Los, PlanResult, Task } from '../../api/types'
import type { ChartMarker, ChartPoint, ChartRun } from '../chart/chartData'
import { clockSecs, hhmm, losOf, owner } from '../../util'

/** Seconds of floor time between two stored samples (the frame's own `trend` is one per 10 s). */
const STEP_S = 10
/** How much measured history is kept. */
const KEEP_S = 3600
/** How far ahead the forecast reaches. */
const AHEAD_S = 900

export interface Sample {
  /** floor clock, seconds of the day */
  cs: number
  queue: number
  density: number
}

export interface SeriesStore {
  site: string
  samples: Sample[]
}

export const emptyStore = (): SeriesStore => ({ site: '', samples: [] })

/** Same mapping the 10-minute trend uses: A-B clear, C busy, D crowded, E-F blocked. */
function levelOfDensity(d: number): Level {
  const l = losOf(d)
  return l === 'A' || l === 'B' ? 'clear' : l === 'C' ? 'busy' : l === 'D' ? 'crowded' : 'blocked'
}

/**
 * Add what this frame carries to the store (returns the same object when nothing was added).
 * The frame's `trend` (last 10 min, one point per 10 s) seeds the history after a reload and bridges short
 * gaps; the store restarts on a site switch, a scenario reset (clock goes back) or a gap longer than the trend.
 */
export function ingest(st: SeriesStore, f: Frame): SeriesStore {
  const cs = clockSecs(f.clock)
  if (cs === null) return st
  const last = st.samples[st.samples.length - 1]
  let base = st
  if (st.site !== f.site_id || (last && (cs < last.cs - 1 || cs - last.cs > 600))) base = { site: f.site_id, samples: [] }
  const cand: Sample[] = []
  for (const p of f.trend) {
    const c = clockSecs(p.clock)
    if (c !== null) cand.push({ cs: c, queue: p.queue, density: p.passage_density })
  }
  cand.push({ cs, queue: f.queue.length, density: f.passage.density })
  cand.sort((a, b) => a.cs - b.cs)
  let samples = base.samples
  let top = samples.length ? samples[samples.length - 1].cs : -Infinity
  let added = false
  for (const c of cand) {
    if (c.cs >= top + STEP_S - 0.5 && c.cs <= cs + 0.5) {
      if (!added) samples = samples.slice()
      samples.push(c)
      top = c.cs
      added = true
    }
  }
  if (!added) return base === st ? st : { ...base }
  const from = cs - KEEP_S
  if (samples[0].cs < from) samples = samples.filter((s) => s.cs >= from)
  return { site: f.site_id, samples }
}

/** Value at `cs`, linear between the two stored samples around it. */
function at(samples: Sample[], cs: number): Sample {
  let lo = 0
  let hi = samples.length - 1
  if (cs <= samples[0].cs) return samples[0]
  if (cs >= samples[hi].cs) return samples[hi]
  while (hi - lo > 1) {
    const m = (lo + hi) >> 1
    if (samples[m].cs <= cs) lo = m
    else hi = m
  }
  const a = samples[lo]
  const b = samples[hi]
  const k = (cs - a.cs) / (b.cs - a.cs || 1)
  return { cs, queue: a.queue + (b.queue - a.queue) * k, density: a.density + (b.density - a.density) * k }
}

export const clockText = (cs: number): string => {
  return hhmm(Math.floor(cs) % 86400)
}

/** One point of the forecast: floor clock, people in line, walkway density and level. */
export interface FcPoint {
  cs: number
  queue: number
  density: number
  level: Level
  wait_s: number | null
}

export interface Forecast15 {
  kind: 'run' | 'short'
  points: FcPoint[]
  /** floor clock the forecast was computed from */
  from_cs: number
}

/**
 * The do-nothing run of POST /api/plan (from the live floor, 15 min) as forecast points, one per STEP_S after `nowCs`.
 * Plan samples come every 2 s with their own clock.
 */
export function forecastFromPlan(res: PlanResult, nowCs: number): Forecast15 | null {
  const s = res.baseline.samples
  if (s.length < 2) return null
  const cs = s.map((x) => clockSecs(x.clock) ?? NaN)
  const out: FcPoint[] = []
  let i = 0
  for (let k = 1; k * STEP_S <= AHEAD_S; k++) {
    const target = nowCs + k * STEP_S
    while (i + 1 < s.length && Math.abs(cs[i + 1] - target) <= Math.abs(cs[i] - target)) i++
    if (!Number.isFinite(cs[i]) || Math.abs(cs[i] - target) > 4) {
      if (target > cs[s.length - 1]) break
      continue
    }
    out.push({ cs: target, queue: s[i].queue, density: s[i].walkway, level: s[i].walkway_level, wait_s: s[i].wait_s })
  }
  return out.length >= 3 ? { kind: 'run', points: out, from_cs: cs[0] } : null
}

const LOS_RANGE: Record<Los, [number, number]> = { A: [0, 0.31], B: [0.31, 0.43], C: [0.43, 0.72], D: [0.72, 1.08], E: [1.08, 2.15], F: [2.15, 3.2] }

/** Fallback with no plan call: only frame.forecast's 3-minute numbers, joined to now by a straight line. */
export function shortForecast(f: Frame, nowCs: number, nowQueue: number, nowDensity: number): Forecast15 {
  const fc = f.forecast
  const [lo, hi] = LOS_RANGE[fc.passage_los_in_3min]
  const endD = Math.min(hi, Math.max(lo, nowDensity))
  const points: FcPoint[] = []
  for (let t = STEP_S; t <= 180; t += STEP_S) {
    const k = t / 180
    const d = nowDensity + (endD - nowDensity) * k
    points.push({ cs: nowCs + t, queue: nowQueue + (fc.queue_in_3min - nowQueue) * k, density: d, level: levelOfDensity(d), wait_s: null })
  }
  return { kind: 'short', points, from_cs: nowCs }
}

export interface LiveRun {
  run: ChartRun
  /** floor clock at t = 0 */
  startCs: number
  /** seconds from the start where the last measured point is */
  nowAt: number
  nowCs: number
}

/** Measured samples on a 10 s grid, followed by the forecast. Null until there are two samples. */
export function buildRun(st: SeriesStore, fc: Forecast15 | null): LiveRun | null {
  const sm = st.samples
  if (sm.length < 2) return null
  const nowCs = sm[sm.length - 1].cs
  // grid anchored at now, so the forecast continues on the same 10 s steps
  const startCs = nowCs - STEP_S * Math.floor((nowCs - sm[0].cs) / STEP_S)
  const points: ChartPoint[] = []
  const push = (cs: number, queue: number, density: number, level: Level, wait: number | null) =>
    points.push({ t: cs - startCs, clock: clockText(cs), queue: Math.round(queue * 10) / 10, wait_s: wait, density, level })
  for (let cs = startCs; cs <= nowCs + 0.01; cs += STEP_S) {
    const v = at(sm, cs)
    push(cs, v.queue, v.density, levelOfDensity(v.density), null)
  }
  const nowAt = points[points.length - 1].t
  if (fc) {
    // the forecast was computed a little while ago: put it on this chart's 10 s grid
    const f = fc.points
    const endCs = f[f.length - 1].cs
    let j = 0
    const now = points[points.length - 1]
    for (let cs = nowCs + STEP_S, first = true; cs <= endCs + 0.01; cs += STEP_S) {
      if (first) {
        // the dashed line starts at what was measured at 'now' (the forecast's own first sample can differ); later samples are untouched
        first = false
        push(cs, now.queue, now.density, now.level, null)
        continue
      }
      while (j + 1 < f.length - 1 && f[j + 1].cs <= cs) j++
      const a = f[j]
      const b = f[Math.min(f.length - 1, j + 1)]
      const k = b.cs > a.cs ? Math.min(1, Math.max(0, (cs - a.cs) / (b.cs - a.cs))) : 0
      const d = a.density + (b.density - a.density) * k
      push(cs, a.queue + (b.queue - a.queue) * k, d, k < 0.5 ? a.level : b.level, a.wait_s === null || b.wait_s === null ? null : a.wait_s + (b.wait_s - a.wait_s) * k)
    }
  }
  return { run: { label: 'Live', points }, startCs, nowAt, nowCs }
}

/** Marks for tasks that were sent or finished inside the plotted range. At most the latest `max`. */
export function taskMarkers(tasks: Task[], startCs: number, endCs: number, max = 4): ChartMarker[] {
  const out: ChartMarker[] = []
  const short = (t: Task) => owner(t.title).replace(/^(open|send|move)\s+/i, '$1 ').slice(0, 22)
  for (const t of tasks) {
    const c = clockSecs(t.created)
    if (c !== null && c >= startCs && c <= endCs) out.push({ at_s: c - startCs, label: `Sent: ${short(t)}` })
    const d = clockSecs(t.done)
    if (d !== null && d >= startCs && d <= endCs && t.status === 'done') out.push({ at_s: d - startCs, label: `Done: ${short(t)}` })
  }
  return out.sort((a, b) => a.at_s - b.at_s).slice(-max)
}

export interface Summary {
  peak: { queue: number; clock: string } | null
  spanMin: number
  /** clock when the forecast first shows the walkway crowded or blocked; null = it does not inside the window */
  blockAt: string | null
  blocking: boolean
  hasForecast: boolean
}

export function summarise(st: SeriesStore, fc: Forecast15 | null): Summary {
  const sm = st.samples
  let peak: Summary['peak'] = null
  for (const s of sm) if (!peak || s.queue > peak.queue) peak = { queue: s.queue, clock: clockText(s.cs) }
  const first = fc?.points.find((p) => p.level === 'crowded' || p.level === 'blocked')
  const nowLevel = sm.length ? levelOfDensity(sm[sm.length - 1].density) : 'clear'
  return {
    peak,
    spanMin: sm.length > 1 ? Math.round((sm[sm.length - 1].cs - sm[0].cs) / 60) : 0,
    blockAt: first ? clockText(first.cs) : null,
    blocking: nowLevel === 'crowded' || nowLevel === 'blocked',
    hasForecast: !!fc,
  }
}

/** The one-line summary shown when the strip is collapsed. */
export function summaryText(s: Summary, fc: Forecast15 | null): string {
  const past = s.peak ? `Last ${s.spanMin || '<1'} min: peak ${s.peak.queue} waiting at ${s.peak.clock}` : 'Collecting history…'
  let next: string
  if (!fc) next = 'forecast not ready'
  else if (s.blocking) next = 'walkway is crowded now'
  else if (s.blockAt) next = `walkway may block at ~${s.blockAt}`
  else next = fc.kind === 'short' ? 'walkway not expected to block in 3 min (short forecast only)' : 'walkway stays clear if nothing changes'
  return `${past} · next ${fc?.kind === 'short' ? 3 : 15} min: ${next}`
}
