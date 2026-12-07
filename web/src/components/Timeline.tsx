import type { Level, PlanResult, PlanRun } from '../api/types'
import { LEVEL_COLOR, owner } from '../util'

const W = 1000
const H = 330
const L = 48
const R = 16
const T = 28
const PLOT_B = 220 // bottom of the line plot
const BAND_H = 14

const BAND_OP: Record<Level, number> = { clear: 0.5, busy: 0.7, crowded: 1, blocked: 1 }

function niceMax(v: number): number {
  if (v <= 5) return 5
  if (v <= 10) return 10
  const step = v <= 30 ? 5 : v <= 60 ? 10 : 20
  return Math.ceil(v / step) * step
}

function bands(run: PlanRun, x: (i: number) => number, y0: number) {
  const out: { x: number; w: number; lv: Level }[] = []
  const s = run.samples
  let start = 0
  for (let i = 1; i <= s.length; i++) {
    if (i === s.length || s[i].walkway_level !== s[start].walkway_level) {
      out.push({ x: x(start), w: Math.max(1, x(Math.min(i, s.length - 1)) - x(start)), lv: s[start].walkway_level })
      start = i
    }
  }
  return out.map((b, i) => <rect key={`${y0}-${i}`} x={b.x} y={y0} width={b.w} height={BAND_H} fill={LEVEL_COLOR[b.lv]} opacity={BAND_OP[b.lv]} />)
}

export function Timeline({ result, cursor }: { result: PlanResult; cursor?: number }) {
  const a = result.baseline
  const b = result.suggested
  const n = Math.max(a.samples.length, b.samples.length)
  if (n < 2) return null
  const maxQ = Math.max(...a.samples.map((s) => s.queue), ...b.samples.map((s) => s.queue))
  const yMax = niceMax(maxQ)
  const x = (i: number) => L + (i / (n - 1)) * (W - L - R)
  const y = (v: number) => T + (1 - v / yMax) * (PLOT_B - T)
  const path = (run: PlanRun) => run.samples.map((s, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)},${y(s.queue).toFixed(1)}`).join(' ')

  const yTicks = [0, 1, 2, 3, 4].map((k) => (yMax * k) / 4)
  // clock ticks about every 5 minutes (150 samples at 2 s)
  const stepI = n > 700 ? 300 : n > 400 ? 150 : 75
  const xTicks: number[] = []
  for (let i = 0; i < n; i += stepI) xTicks.push(i)
  const clockAt = (i: number) => (a.samples[Math.min(i, a.samples.length - 1)]?.clock ?? '').slice(0, 5)

  let actI: number | null = null
  if (b.action_at_s !== null && b.action !== 'do_nothing') actI = Math.min(n - 1, Math.round(b.action_at_s / 2))
  const bandA = PLOT_B + 50
  const bandB = bandA + BAND_H + 22
  const markLabel = owner(b.label)
  const markRight = actI !== null && x(actI) > W * 0.62

  return (
    <div>
      <svg className="timeline" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="People waiting over time, with and without the suggestion">
        {yTicks.map((v) => (
          <g key={v}>
            <line x1={L} x2={W - R} y1={y(v)} y2={y(v)} stroke="#2F2F2C" />
            <text x={L - 8} y={y(v) + 3.5} textAnchor="end" className="axis">{Math.round(v)}</text>
          </g>
        ))}
        <text x={4} y={14} className="axis">People waiting in line (number of people)</text>
        {xTicks.map((i) => (
          <g key={i}>
            <line x1={x(i)} x2={x(i)} y1={PLOT_B} y2={PLOT_B + 4} stroke="#6E6E67" />
            <text x={x(i)} y={PLOT_B + 16} textAnchor="middle" className="axis">{clockAt(i)}</text>
          </g>
        ))}
        <line x1={L} x2={W - R} y1={PLOT_B} y2={PLOT_B} stroke="#6E6E67" />
        <text x={W - R} y={PLOT_B + 32} textAnchor="end" className="axis">Time of day (hh:mm)</text>

        <path d={path(a)} fill="none" stroke="#A6A69E" strokeWidth={2.2} strokeDasharray="6 4" />
        <path d={path(b)} fill="none" stroke="#7FA2FF" strokeWidth={2.6} />

        <text x={L} y={bandA - 4} className="axis">Walkway if you do nothing</text>
        <rect x={L} y={bandA} width={W - L - R} height={BAND_H} fill="#232321" />
        {bands(a, x, bandA)}
        <text x={L} y={bandB - 4} className="axis">Walkway with the suggestion</text>
        <rect x={L} y={bandB} width={W - L - R} height={BAND_H} fill="#232321" />
        {bands(b, x, bandB)}

        {actI !== null && (
          <g>
            <line x1={x(actI)} x2={x(actI)} y1={T - 6} y2={bandB + BAND_H} stroke="#F3F3EE" strokeDasharray="3 3" strokeOpacity={0.8} />
            <text x={x(actI) + (markRight ? -6 : 6)} y={T + 6} textAnchor={markRight ? 'end' : 'start'} className="axis mark">{markLabel}</text>
          </g>
        )}
        {cursor !== undefined && (
          <line x1={x(Math.min(cursor, n - 1))} x2={x(Math.min(cursor, n - 1))} y1={T - 6} y2={bandB + BAND_H} stroke="#F3F3EE" strokeWidth={1.5} />
        )}
      </svg>
      <div className="legend">
        <span><i className="ln dash" />If you do nothing</span>
        <span><i className="ln solid" />With the suggestion</span>
        <span className="sep" />
        <span>Walkway:</span>
        {(['clear', 'busy', 'crowded', 'blocked'] as Level[]).map((l) => (
          <span key={l}><i className="sq" style={{ background: LEVEL_COLOR[l], opacity: BAND_OP[l] }} />{l[0].toUpperCase() + l.slice(1)}</span>
        ))}
      </div>
    </div>
  )
}
