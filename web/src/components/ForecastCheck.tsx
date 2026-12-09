import { useEffect, useMemo, useState } from 'react'
import { api } from '../api/client'
import type { HistoryDay } from '../api/types'
import { useApp } from '../util'

const MIN_ARRIVALS = 20 // hours busier than this count towards the headline MAPE (near-empty hours blow up a % error)

/** 15-minute arrivals (48 of them from the day's start) summed into hours. */
const perHour = (d: HistoryDay): number[] | null => {
  const a = d.arrivals_15min
  if (!a || a.length < 4) return null
  const out: number[] = []
  for (let i = 0; i + 3 < a.length; i += 4) out.push(a[i] + a[i + 1] + a[i + 2] + a[i + 3])
  return out
}

export interface ForecastResult {
  days: number
  hours: number
  startHour: number
  mape: number | null
  /** total absolute error / total recorded arrivals, over every hour */
  wape: number | null
  byHour: { hour: number; mae: number; actual: number; forecast: number }[]
  synthetic: boolean
}

/** Forecast each of the last 7 days from the earlier days with the same weekday (mean per hour), compare with what was recorded. Deterministic. */
export function checkForecast(all: HistoryDay[]): ForecastResult | null {
  const days = [...all].filter((d) => perHour(d)).sort((a, b) => a.date.localeCompare(b.date))
  if (days.length < 8) return null
  const wd = (d: HistoryDay) => new Date(`${d.date}T00:00:00Z`).getUTCDay()
  const held = days.slice(-7)
  const nHours = Math.min(...held.map((d) => perHour(d)!.length))
  const sums = Array.from({ length: nHours }, () => ({ absErr: 0, actual: 0, fc: 0, days: 0 }))
  let absAll = 0
  let actAll = 0
  let ape = 0
  let n = 0
  let used = 0
  for (const d of held) {
    const prior = days.filter((p) => p.date < d.date && wd(p) === wd(d))
    if (prior.length === 0) continue
    used += 1
    const act = perHour(d)!
    for (let h = 0; h < nHours; h++) {
      const f = prior.reduce((s, p) => s + (perHour(p)![h] ?? 0), 0) / prior.length
      const s = sums[h]
      s.actual += act[h]
      s.fc += f
      s.days += 1
      s.absErr += Math.abs(f - act[h])
      absAll += Math.abs(f - act[h])
      actAll += act[h]
      if (act[h] >= MIN_ARRIVALS) {
        ape += Math.abs(f - act[h]) / act[h]
        n += 1
      }
    }
  }
  if (used === 0) return null
  const startHour = Number(((held[0] as { start?: string }).start ?? '09:00').slice(0, 2)) || 9
  return {
    days: used,
    hours: n,
    startHour,
    mape: n > 0 ? (ape / n) * 100 : null,
    wape: actAll > 0 ? (absAll / actAll) * 100 : null,
    byHour: sums.map((s, h) => ({ hour: startHour + h, mae: s.absErr / Math.max(1, s.days), actual: s.actual / Math.max(1, s.days), forecast: s.fc / Math.max(1, s.days) })),
    synthetic: held.some((d) => d.synthetic),
  }
}

function niceMax(v: number): number {
  const steps = [10, 20, 50, 100, 200, 400, 500, 1000]
  return steps.find((s) => s >= v) ?? Math.ceil(v / 100) * 100
}

export function ForecastCheck() {
  const { frame } = useApp()
  const site = frame?.site_id
  const [days, setDays] = useState<HistoryDay[] | null | undefined>(undefined)
  useEffect(() => {
    let dead = false
    api
      .historyDays(site ? { site } : {})
      .then((d) => !dead && setDays(d))
      .catch(() => !dead && setDays(null))
    return () => {
      dead = true
    }
  }, [site])
  const r = useMemo(() => (days ? checkForecast(days) : null), [days])

  const W = 640
  const H = 200
  const L = 44
  const B = 34
  const T = 10
  const yMax = r ? niceMax(Math.max(10, ...r.byHour.map((h) => h.mae))) : 100
  const bw = r ? (W - L - 8) / r.byHour.length : 0
  const y = (v: number) => T + (1 - v / yMax) * (H - T - B)

  return (
    <div className="card fc-check">
      <div className="kicker">Forecast check · held-out days{r?.synthetic ? ' · synthetic history' : ''}</div>
      {days === undefined && <div className="muted small">Loading history…</div>}
      {days !== undefined && !r && <div className="muted small">Needs at least 8 recorded days from the history store; this server has none to check against.</div>}
      {r && (
        <>
          <div className="acc-grid">
            <div><b>{r.mape === null ? 'n/a' : `${r.mape.toFixed(1)}%`}</b><span>MAPE, hours with {MIN_ARRIVALS}+ arrivals</span></div>
            <div><b>{r.wape === null ? 'n/a' : `${r.wape.toFixed(1)}%`}</b><span>total error ÷ total arrivals, every hour</span></div>
            <div><b>{r.days}</b><span>days forecast, each from earlier same weekdays</span></div>
          </div>
          <svg className="fc-chart" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Forecast error by hour of day, arrivals per hour">
            {[0, 0.5, 1].map((t) => (
              <g key={t}>
                <line x1={L} x2={W - 8} y1={y(yMax * t)} y2={y(yMax * t)} stroke="var(--line)" />
                <text x={L - 6} y={y(yMax * t) + 3} textAnchor="end">{Math.round(yMax * t)}</text>
              </g>
            ))}
            {r.byHour.map((h, i) => {
              const x = L + i * bw + bw * 0.15
              const top = y(h.mae)
              return (
                <g key={h.hour}>
                  <rect x={x} y={top} width={bw * 0.7} height={H - B - top} rx={2} fill="var(--link)">
                    <title>{`${String(h.hour).padStart(2, '0')}:00  off by ${Math.round(h.mae)} arrivals/h on average (mean forecast ${Math.round(h.forecast)}, mean recorded ${Math.round(h.actual)}, ${r.days} days)`}</title>
                  </rect>
                  <text x={x + bw * 0.35} y={H - B + 13} textAnchor="middle">{String(h.hour).padStart(2, '0')}</text>
                </g>
              )
            })}
            <text x={(L + W) / 2} y={H - 4} textAnchor="middle">Hour of day (start of hour)</text>
            <text transform={`translate(11 ${(T + H - B) / 2}) rotate(-90)`} textAnchor="middle">Error, arrivals/hour</text>
          </svg>
          <p className="muted small">
            Each of the last 7 recorded days is forecast as the hourly mean of the earlier days with the same weekday, then compared with what was recorded. MAPE is the average of |forecast − recorded| ÷ recorded. Bars show the average miss per hour. Large misses mean that day did not look like earlier same weekdays. Computed in this browser from the history store; nothing typed in.
            {r.synthetic ? ' The history is synthetic (generated for the demo), so this checks the method, not a real mall.' : ''}
          </p>
        </>
      )}
    </div>
  )
}
