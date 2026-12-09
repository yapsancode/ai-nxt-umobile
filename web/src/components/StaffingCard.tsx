import { useEffect, useState } from 'react'
import { api } from '../api/client'
import type { DayOutcome, StaffingPlan } from '../api/types'
import { mmss, useStaffedVenue } from '../util'
import { venueText, type VenueWords } from '../venueWords'

const DAYS: { v: string; t: string }[] = [
  { v: 'sat', t: 'Saturday' },
  { v: 'wed', t: 'Wednesday' },
  { v: 'weekday', t: 'Any weekday' },
]
const TARGETS = [60, 120]
const DAY_NAME: Record<string, string> = {
  mon: 'Monday',
  tue: 'Tuesday',
  wed: 'Wednesday',
  thu: 'Thursday',
  fri: 'Friday',
  sat: 'Saturday',
  sun: 'Sunday',
  weekday: 'weekday',
}
const dayName = (d: string) => DAY_NAME[d] ?? d

const ROWS: { t: string; u: string; f: (o: DayOutcome) => string }[] = [
  { t: 'Cashier time at checkouts', u: 'h', f: (o) => (o.staff_min / 60).toFixed(1) },
  { t: 'Checkouts busy (share of open time)', u: '%', f: (o) => String(Math.round(o.busy_pct)) },
  { t: 'Average wait', u: 'm:ss', f: (o) => mmss(o.avg_wait_s) },
  { t: '9 in 10 customers wait under', u: 'm:ss', f: (o) => mmss(o.p90_wait_s) },
  { t: 'Walkway blocked', u: 'min', f: (o) => o.walkway_blocked_min.toFixed(1) },
  { t: 'Customers who gave up', u: 'people', f: (o) => String(o.gave_up) },
]

/** Checkouts open per 15 min (bars) over the day, with axes and units. */
function PlanChart({ p, vw }: { p: StaffingPlan['plan']; vw: VenueWords }) {
  const W = 640
  const H = 150
  const L = 34
  const B = 22
  const T = 8
  const n = p.blocks.length
  const maxC = Math.max(1, p.max_checkouts)
  const bw = (W - L - 4) / Math.max(1, n)
  const y = (c: number) => T + (H - T - B) * (1 - c / maxC)
  const maxRate = Math.max(0.1, ...p.blocks.map((b) => b.customers_per_min))
  const ry = (r: number) => T + (H - T - B) * (1 - r / maxRate)
  return (
    <svg viewBox={`0 0 ${W} ${H}`} className="staff-chart" role="img" aria-label={`${vw.Lanes} open per 15 minutes over the day`}>
      {Array.from({ length: maxC + 1 }, (_, c) => (
        <g key={c}>
          <line x1={L} x2={W - 2} y1={y(c)} y2={y(c)} className="grid" />
          <text x={L - 6} y={y(c) + 4} textAnchor="end" className="axis">
            {c}
          </text>
        </g>
      ))}
      {p.blocks.map((b, i) => (
        <rect key={b.start} x={L + i * bw + 0.5} y={y(b.checkouts)} width={Math.max(1, bw - 1)} height={H - B - y(b.checkouts)} className="bar">
          <title>{`${b.start}: ${b.checkouts} open · ${b.customers_per_min}/min · est. wait ${b.wait_est_s < 0 ? 'too long' : mmss(b.wait_est_s)}`}</title>
        </rect>
      ))}
      <polyline className="rate" fill="none" points={p.blocks.map((b, i) => `${L + (i + 0.5) * bw},${ry(b.customers_per_min)}`).join(' ')} />
      {p.blocks.map((b, i) =>
        i % 8 === 0 ? (
          <text key={`x${b.start}`} x={L + i * bw} y={H - 6} className="axis">
            {b.start}
          </text>
        ) : null,
      )}
      <text x={4} y={T + 2} className="axis" transform={`rotate(90 4 ${T + 2})`}>
        {vw.lanes}
      </text>
    </svg>
  )
}

/** Resource utilisation over a whole day: open just in time, close when demand drops, against
 *  staffing for the peak all day, both simulated on the same customers. */
export function StaffingCard() {
  const vw = useStaffedVenue()
  const [day, setDay] = useState('sat')
  const [target, setTarget] = useState(60)
  const [res, setRes] = useState<StaffingPlan | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    let alive = true
    setBusy(true)
    setErr(null)
    api
      .staffing(day, target)
      .then((r) => alive && setRes(r))
      .catch((e: Error) => alive && setErr(e.message))
      .finally(() => alive && setBusy(false))
    return () => {
      alive = false
    }
  }, [day, target])

  const p = res?.plan
  return (
    <div className="card staffing">
      <div className="kicker">Staffing a whole day: open {vw.lanes} when it gets busy, close them when it gets quiet</div>
      <div className="fr tight">
        <div className="seg" role="group" aria-label="Day">
          {DAYS.map((d) => (
            <button key={d.v} type="button" className={day === d.v ? 'on' : ''} onClick={() => setDay(d.v)}>
              {d.t}
            </button>
          ))}
        </div>
        <div className="seg" role="group" aria-label="Wait target">
          {TARGETS.map((t) => (
            <button key={t} type="button" className={target === t ? 'on' : ''} onClick={() => setTarget(t)}>
              Wait ≤ {t / 60} min
            </button>
          ))}
        </div>
        {busy && <i className="spin" role="status" aria-label="Running" />}
      </div>
      {err && <div className="muted small">{err}</div>}
      {p && res && (
        <>
          <div className="headline">
            <b>
              {p.staff_min_saved >= 30
                ? `Saves ${(p.staff_min_saved / 60).toFixed(1)} cashier-hours on a typical ${dayName(res.weekday)}`
                : `About the same cashier time on a typical ${dayName(res.weekday)}`}
            </b>
            <span className="muted small">
              {' '}
              · average wait {mmss(p.fixed.avg_wait_s)} → {mmss(p.adaptive.avg_wait_s)}
            </span>
          </div>
          <PlanChart p={p} vw={vw} />
          <div className="muted small">
            Bars: staffed {vw.lanes} open per 15 min (left axis). Line: customers per minute (peak {Math.max(...p.blocks.map((b) => b.customers_per_min)).toFixed(1)}/min). From {res.days_used} past {dayName(res.weekday)} days{res.synthetic ? ' (synthetic history)' : ''}.
          </div>
          <table className="tbl compact">
            <thead>
              <tr>
                <th />
                <th className="num" title="Staffed for the busiest 15 minutes, all day">Before: fixed ({Math.max(...p.blocks.map((b) => b.checkouts))} all day)</th>
                <th className="num" title="Following the plan">After: open and close with demand</th>
              </tr>
            </thead>
            <tbody>
              {ROWS.map((r) => (
                <tr key={r.t}>
                  <td>
                    {venueText(r.t, vw)} <span className="muted">({r.u})</span>
                  </td>
                  <td className="num">{r.f(p.fixed)}</td>
                  <td className="num">{r.f(p.adaptive)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {p.changes.length > 0 && (
            <div className="muted small changes">
              {p.changes.slice(0, 8).map((c) => (
                <span key={c.at + c.words}>
                  <b className="mono">{c.at}</b> {c.words}
                </span>
              ))}
              {p.changes.length > 8 && <span>+{p.changes.length - 8} more</span>}
            </div>
          )}
          <p className="footer-note">
            Seeded simulation (seed {p.seed}), {p.service_s.toFixed(0)} s per customer. {p.notes.join(' ')}
          </p>
        </>
      )}
    </div>
  )
}
