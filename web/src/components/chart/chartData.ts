import type { Frame, Level, PlanRun } from '../../api/types'
import { losOf } from '../../util'

/** One point of a run: seconds from the start, line length, wait, walkway density and its owner level. */
export interface ChartPoint {
  t: number
  clock: string
  queue: number
  /** estimated wait for someone joining now, seconds (null when the source has none) */
  wait_s: number | null
  /** walkway density, people per m² (smoothed) */
  density: number
  level: Level
}

export interface ChartRun {
  label: string
  points: ChartPoint[]
}

export interface ChartMarker {
  /** seconds from the start */
  at_s: number
  label: string
}

/** What `clears at` says for a run. */
export interface ClearInfo {
  /** seconds from the start when the walkway stays clear (null = never clears inside the run) */
  at_s: number | null
  clock: string | null
  never_crowded: boolean
}

export const isBlocked = (l: Level) => l === 'crowded' || l === 'blocked'

export function fromPlanRun(run: PlanRun): ChartRun {
  return {
    label: run.label,
    points: run.samples.map((s) => ({ t: s.t, clock: s.clock.slice(0, 5), queue: s.queue, wait_s: s.wait_s, density: s.walkway, level: s.walkway_level })),
  }
}

export function clearInfo(run: PlanRun): ClearInfo {
  const s = run.summary
  return { at_s: s.walkway_clear_from_s, clock: s.walkway_clear_clock ? s.walkway_clear_clock.slice(0, 5) : null, never_crowded: s.walkway_clear_from_s === 0 }
}

/** The live trend (last 10 min, one point per 10 s) as a run; t counts from the oldest point. */
export function fromTrend(trend: Frame['trend']): ChartRun {
  const levelOf = (d: number): Level => {
    const l = losOf(d)
    return l === 'A' || l === 'B' ? 'clear' : l === 'C' ? 'busy' : l === 'D' ? 'crowded' : 'blocked'
  }
  return {
    label: 'Live',
    points: trend.map((p, i) => ({ t: i * 10, clock: p.clock.slice(0, 5), queue: p.queue, wait_s: null, density: p.passage_density, level: levelOf(p.passage_density) })),
  }
}

/** Round an axis maximum up to a tidy number and give about `n` ticks. */
export function niceAxis(v: number, floor: number, n = 4): { max: number; ticks: number[] } {
  const m = Math.max(v, floor)
  const raw = m / n
  const mag = Math.pow(10, Math.floor(Math.log10(raw)))
  const step = [1, 2, 2.5, 5, 10].map((k) => k * mag).find((s) => s >= raw) ?? mag * 10
  const max = Math.ceil(m / step - 1e-9) * step
  const ticks: number[] = []
  for (let x = 0; x <= max + 1e-9; x += step) ticks.push(Math.round(x * 1000) / 1000)
  return { max, ticks }
}

/** Minute ticks for a run of `totalS` seconds: whole minutes, thinned to about 8. */
export function minuteTicks(totalS: number): number[] {
  const mins = totalS / 60
  const step = [1, 2, 5, 10, 15].find((k) => mins / k <= 9) ?? 30
  const out: number[] = []
  for (let m = 0; m <= mins + 1e-9; m += step) out.push(m)
  return out
}

/** Index of the point nearest to `t` seconds. */
export function nearest(points: ChartPoint[], t: number): number {
  if (points.length === 0) return 0
  const dt = points.length > 1 ? points[1].t - points[0].t : 1
  return Math.max(0, Math.min(points.length - 1, Math.round((t - points[0].t) / (dt || 1))))
}

export const LOS_BANDS: { l: string; from: number; to: number }[] = [
  { l: 'A', from: 0, to: 0.31 },
  { l: 'B', from: 0.31, to: 0.43 },
  { l: 'C', from: 0.43, to: 0.72 },
  { l: 'D', from: 0.72, to: 1.08 },
  { l: 'E', from: 1.08, to: 2.15 },
  { l: 'F', from: 2.15, to: Infinity },
]

export const LEVEL_PLAIN: Record<Level, string> = { clear: 'clear', busy: 'busy', crowded: 'crowded', blocked: 'blocked' }

/** Contiguous [from,to] second ranges where the walkway is crowded or blocked. */
export function blockedRanges(run: ChartRun): [number, number][] {
  const out: [number, number][] = []
  let start: number | null = null
  const dt = run.points.length > 1 ? run.points[1].t - run.points[0].t : 2
  for (const p of run.points) {
    if (isBlocked(p.level)) {
      if (start === null) start = p.t
    } else if (start !== null) {
      out.push([start, p.t])
      start = null
    }
  }
  if (start !== null && run.points.length > 0) out.push([start, run.points[run.points.length - 1].t + dt * 0])
  return out
}
