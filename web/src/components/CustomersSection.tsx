import { useEffect, useState } from 'react'
import { api } from '../api/client'
import type { CheckinInsights } from '../api/types'
import { DataTag } from './DataTag'

const SPEND_KEY = 'flowline.avg_spend_rm'
const readSpend = (): number => {
  try {
    const v = Number(localStorage.getItem(SPEND_KEY))
    return Number.isFinite(v) && v > 0 ? v : 25
  } catch {
    return 25
  }
}
// a share of the step before; '–' when there is nothing to compare with or the counts do not nest (e.g. check-ins made without a scan)
const pct = (a: number, b: number) => (b > 0 && a <= b ? `${Math.round((a / b) * 100)}%` : '–')
const rm = (v: number) => `RM ${Math.round(v).toLocaleString()}`
const hourWord = (h: number) => `${String(h).padStart(2, '0')}:00 to ${String((h + 1) % 24).padStart(2, '0')}:00`

/** Two-tone bars: the whole bar is `total`, the darker part is `part`. X labels are thinned so they never collide. */
function Bars({ items, unit, aria }: { items: { label: string; total: number; part: number; title: string }[]; unit: string; aria: string }) {
  const top = Math.max(4, ...items.map((i) => i.total))
  const ceil = Math.ceil(top / 4) * 4
  const step = Math.ceil(items.length / 10)
  return (
    <>
      <div className="ck-chart" role="img" aria-label={aria}>
        <div className="ck-yax" aria-hidden="true">
          <span>{ceil}</span>
          <span>{ceil / 2}</span>
          <span>0</span>
        </div>
        {items.map((it, i) => (
          <div key={`${it.label}-${i}`} className="ck-col" title={it.title}>
            <i className="m" style={{ height: `${(it.part / ceil) * 100}%` }} />
            <i className="g" style={{ height: `${(Math.max(0, it.total - it.part) / ceil) * 100}%` }} />
            {i % step === 0 && <em>{it.label}</em>}
          </div>
        ))}
      </div>
      <div className="ck-legend">
        <span>
          <i style={{ background: 'var(--blue)', border: '1px solid var(--link)' }} />
          Returning
        </span>
        <span>
          <i style={{ background: 'var(--link)', opacity: 0.55 }} />
          First-time
        </span>
        <span className="mono">{unit}</span>
      </div>
    </>
  )
}

/** Results page, 'Customers': from the QR scan to repeat visits, and what it may be worth. Hidden on a server without the endpoint. */
export function CustomersSection() {
  const [days, setDays] = useState(14)
  const [d, setD] = useState<CheckinInsights | null | undefined>(undefined) // undefined: loading, null: no such endpoint
  const [spend, setSpend] = useState(readSpend)
  const [spendText, setSpendText] = useState(() => String(readSpend()))

  useEffect(() => {
    let dead = false
    const load = () =>
      api
        .checkinInsights(days)
        .then((x) => !dead && setD(x))
        .catch(() => undefined)
    load()
    const id = window.setInterval(load, 10000)
    return () => {
      dead = true
      window.clearInterval(id)
    }
  }, [days])

  const ready = d !== undefined
  // arriving on #/evaluation?customers (or tapping the link while here) scrolls to this section
  useEffect(() => {
    const go = () => {
      if (window.location.hash.includes('customers')) document.getElementById('customers')?.scrollIntoView({ block: 'start' })
    }
    const t = window.setTimeout(go, 150)
    window.addEventListener('hashchange', go)
    return () => {
      window.clearTimeout(t)
      window.removeEventListener('hashchange', go)
    }
  }, [ready])

  if (d === null || d === undefined) return null
  const t = d.totals
  const empty = t.checkins === 0 && t.scans === 0
  const setSpendVal = (txt: string) => {
    setSpendText(txt)
    const v = Number(txt)
    if (Number.isFinite(v) && v > 0) {
      setSpend(v)
      try {
        localStorage.setItem(SPEND_KEY, String(v))
      } catch {
        /* private mode */
      }
    }
  }

  return (
    <section id="customers" className="customers" aria-label="Customers">
      <div className="page-head">
        <div>
          <h2 className="cust-title">Customers</h2>
          <p className="muted small" style={{ margin: 0 }}>
            From the QR code to repeat visits. Counts come from check-ins on this server.
          </p>
        </div>
        <div className="seg" role="group" aria-label="Period">
          {[7, 14, 30].map((n) => (
            <button key={n} type="button" className={days === n ? 'on' : ''} aria-pressed={days === n} onClick={() => setDays(n)}>
              {n} days
            </button>
          ))}
        </div>
      </div>
      {empty ? (
        <div className="card muted">No check-ins yet. Show the QR code on the Team page.</div>
      ) : (
        <>
          <div className="cust-funnel">
            <div className="tile">
              <div className="tile-label">Scanned the QR</div>
              <div className="tile-value">{t.scans}</div>
            </div>
            <div className="tile">
              <div className="tile-label">Checked in</div>
              <div className="tile-value">{t.checkins}<small>{pct(t.checkins, t.scans)} of scans</small></div>
            </div>
            <div className="tile">
              <div className="tile-label">Entered</div>
              <div className="tile-value">{t.entered}<small>{pct(t.entered, t.checkins)} of check-ins</small></div>
            </div>
            <div className="tile">
              <div className="tile-label">Joined as member</div>
              <div className="tile-value">{t.new_members}<small>{pct(t.new_members, t.checkins)} of check-ins</small></div>
            </div>
          </div>

          <div className="card">
            <div className="kicker">Returning customers</div>
            <div className="cust-funnel">
              <div className="tile"><div className="tile-label">Members</div><div className="tile-value">{d.members.total}</div></div>
              <div className="tile"><div className="tile-label">Returning members</div><div className="tile-value">{d.members.returning}</div></div>
              <div className="tile"><div className="tile-label">Average visits</div><div className="tile-value">{(d.members.avg_visits ?? 0).toFixed(1)}</div></div>
              <div className="tile"><div className="tile-label">Returning check-ins</div><div className="tile-value">{pct(t.returning, t.checkins)}<small>of check-ins</small></div></div>
            </div>
            <Bars
              aria={`Check-ins per day for the last ${days} days`}
              unit="x: day of month · y: check-ins per day"
              items={(d.days ?? []).map((x) => ({ label: x.date.slice(8), total: x.checkins, part: Math.min(x.returning, x.checkins), title: `${x.date} · ${x.checkins} check-ins · ${x.returning} returning` }))}
            />
          </div>

          <div className="card">
            <div className="kicker">When they come</div>
            <Bars
              aria={`Check-ins by hour of day over the last ${days} days`}
              unit="x: hour of day · y: check-ins in that hour"
              items={[...(d.by_hour ?? [])].sort((a, b) => a.hour - b.hour).map((x) => ({ label: String(x.hour), total: x.checkins, part: Math.min(x.returning, x.checkins), title: `${x.hour}:00 · ${x.checkins} check-ins · ${x.returning} returning` }))}
            />
            <p style={{ marginBottom: 4 }}>
              {d.busiest_hour === null ? 'No busiest hour yet.' : `Busiest hour: ${hourWord(d.busiest_hour)}.`}
              {d.avg_wait_s > 0 && <span className="muted"> Average wait {Math.floor(d.avg_wait_s / 60)}:{String(Math.round(d.avg_wait_s % 60)).padStart(2, '0')} (m:ss).</span>}
            </p>
            <p className="muted small" style={{ margin: 0 }}>Staff the busiest hours first: the staffing plan can use these real arrival times in place of simulated history.</p>
          </div>

          <div className="card">
            <div className="kicker">What it is worth (estimate)</div>
            <label className="cust-spend">
              <span>Average spend per customer <DataTag kind="assumed" /></span>
              <span className="cust-rm">
                RM
                <input className="input" type="number" inputMode="decimal" min={1} step={1} value={spendText} onChange={(e) => setSpendVal(e.target.value)} aria-label="Average spend per customer in RM (assumed)" />
              </span>
            </label>
            <p style={{ margin: '8px 0 4px' }}>
              <b>Sales kept:</b> {d.kept ?? 0} customers waited for the barrier and still came in, about {rm((d.kept ?? 0) * spend)} <span className="muted">(estimate)</span>
            </p>
            <p style={{ margin: '0 0 4px' }}>
              <b>Repeat visits:</b> {t.returning} returning check-ins, about {rm(t.returning * spend)} <span className="muted">(estimate)</span>
            </p>
            <p className="muted small" style={{ margin: 0 }}>Estimate: counts are from check-ins on this server, spend is assumed, the floor is simulated.</p>
          </div>
        </>
      )}
    </section>
  )
}
