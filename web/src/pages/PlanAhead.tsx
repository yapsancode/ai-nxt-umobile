import { useState } from 'react'
import { api } from '../api/client'
import type { PlanResult, PlanSummary, Situation } from '../api/types'
import { Icon, type IconName } from '../components/Icon'
import { planErrorText } from '../components/Owner'
import { Timeline } from '../components/Timeline'
import { minutes, mmss, owner, useApp } from '../util'

const SITUATIONS: { v: Exclude<Situation, 'as_now'>; t: string; d: string; icon: IconName }[] = [
  { v: 'normal', t: 'Normal weekday', d: 'Quiet, about 5 customers a minute at the till', icon: 'sun' },
  { v: 'lunch_rush', t: 'Lunch rush', d: 'Builds up to 12 customers a minute', icon: 'clock' },
  { v: 'weekend', t: 'Weekend', d: 'Steady, about 9 customers a minute', icon: 'calendar' },
  { v: 'sale_day', t: 'Sale day', d: 'About 11 a minute, peaking at 14', icon: 'tag' },
  { v: 'bus_group', t: 'Tour group arrives', d: 'A normal day, then a big group walks in', icon: 'bus' },
  { v: 'staff_break', t: 'Cashier on break', d: 'Lunch-rush crowd while the only cashier steps away for 2 min', icon: 'cup' },
]

export function crowdWords(p: number): string {
  if (p === 0) return 'As busy as usual'
  return p > 0 ? `${p}% busier than usual` : `${-p}% quieter than usual`
}

function Row({ label, a, b }: { label: string; a: string; b: string }) {
  return (
    <div className="cmp">
      <div className="cmp-label">{label}</div>
      <div className="cmp-vals">
        <span className="from">{a}</span>
        <span className="arrow">→</span>
        <span className="to">{b}</span>
      </div>
    </div>
  )
}

export function summaryRows(a: PlanSummary, b: PlanSummary) {
  const m = (n: number) => minutes(n)
  return [
    { label: 'Walkway blocked', a: m(a.blocked_min), b: m(b.blocked_min) },
    { label: 'Average wait', a: mmss(a.avg_wait_s), b: mmss(b.avg_wait_s) },
    { label: 'Extra staff', a: `${Math.round(a.extra_staff_min)}`, b: `${Math.round(b.extra_staff_min)} staff-minutes` },
    { label: 'Customers who gave up', a: String(a.gave_up), b: String(b.gave_up) },
  ]
}

export function PlanAhead() {
  const { plan, setPlan } = useApp()
  const [situation, setSituation] = useState<Exclude<Situation, 'as_now'>>('lunch_rush')
  const [crowd, setCrowd] = useState(0)
  const [lanes, setLanes] = useState<1 | 2>(1)
  const [mins, setMins] = useState(30)
  const [svc, setSvc] = useState(10)
  const [more, setMore] = useState(false)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<string | null>(null)
  const [result, setResult] = useState<PlanResult | null>(plan)

  const run = () => {
    setBusy(true)
    setErr(null)
    api
      .plan({ from: 'fresh', situation, crowd_pct: crowd, lanes, minutes: mins, ...(svc !== 10 ? { service_s: svc } : {}) })
      .then((r) => {
        setResult(r)
        setPlan(r)
      })
      .catch((e) => setErr(planErrorText(e)))
      .finally(() => setBusy(false))
  }

  const pct = ((crowd + 50) / 150) * 100

  return (
    <div className="page plan-page">
      <div className="page-head">
        <div>
          <h1>Plan ahead</h1>
          <p className="muted lead">What if it gets busier or quieter? Pick a situation and see what happens, with and without Flowline's suggestion.</p>
        </div>
      </div>

      <section className="card">
        <h2>1. What kind of day?</h2>
        <div className="sit-grid">
          {SITUATIONS.map((s) => (
            <button key={s.v} type="button" className={`sit ${situation === s.v ? 'on' : ''}`} aria-pressed={situation === s.v} onClick={() => setSituation(s.v)}>
              <Icon name={s.icon} size={26} />
              <b>{s.t}</b>
              <span>{s.d}</span>
            </button>
          ))}
        </div>
      </section>

      <section className="card setup">
        <div className="setup-col">
          <h2>2. How busy?</h2>
          <div className="big-readout">{crowdWords(crowd)}</div>
          <input type="range" min={-50} max={100} step={5} value={crowd} style={{ ['--pct' as string]: `${pct}%` }} onChange={(e) => setCrowd(Number(e.target.value))} aria-label="How busy" aria-valuetext={crowdWords(crowd)} />
          <div className="range-ends"><span>Quieter</span><span>Busier</span></div>
        </div>
        <div className="setup-col">
          <h2>3. Tills staffed at the start</h2>
          <div className="seg big" role="group" aria-label="Tills staffed">
            {([1, 2] as const).map((n) => (
              <button key={n} type="button" className={lanes === n ? 'on' : ''} onClick={() => setLanes(n)}>{n} {n === 1 ? 'till' : 'tills'}</button>
            ))}
          </div>
          <h2 style={{ marginTop: 18 }}>4. How far ahead?</h2>
          <div className="seg big" role="group" aria-label="How far ahead">
            {[10, 15, 30].map((n) => (
              <button key={n} type="button" className={mins === n ? 'on' : ''} onClick={() => setMins(n)}>{n} min</button>
            ))}
          </div>
        </div>
        <div className="setup-wide">
          <button type="button" className="linkbtn" onClick={() => setMore(!more)} aria-expanded={more}>{more ? 'Hide more settings' : 'More settings'}</button>
          {more && (
            <label className="inline-field">
              Seconds per customer at the till
              <input className="input num" type="number" min={4} max={60} value={svc} onChange={(e) => setSvc(Math.max(4, Math.min(60, Number(e.target.value) || 10)))} />
            </label>
          )}
          <button type="button" className="btn primary xl" onClick={run} disabled={busy}>
            <Icon name="play" size={18} />{busy ? 'Running the simulation' : `Run the next ${mins} minutes`}
          </button>
        </div>
        {err && <div className={err.startsWith('Planner is starting') ? 'notice' : 'err'}>{err}</div>}
      </section>

      {busy && <div className="card empty loading">Simulating several futures side by side. This takes a few seconds.</div>}

      {result && !busy && <Result r={result} />}
    </div>
  )
}

function Result({ r }: { r: PlanResult }) {
  const rows = summaryRows(r.baseline.summary, r.suggested.summary)
  return (
    <>
      <section className="card verdict">
        <div className="kicker">{owner(r.situation_label)}</div>
        <div className="verdict-text">{owner(r.verdict)}</div>
        <div className="muted">{owner(r.demand_note)}</div>
      </section>

      <section className="card">
        <h2>How the line grows</h2>
        <Timeline result={r} />
      </section>

      <section className="cmp-grid">
        {rows.map((x) => <Row key={x.label} {...x} />)}
      </section>
      <div className="cmp-note muted">Left: if you do nothing. Right: with {owner(r.suggested.label)}.</div>

      <div className="row-actions">
        <a className="btn primary xl" href="#/compare"><Icon name="columns" size={18} />Watch both side by side</a>
      </div>

      {r.others.length > 0 && (
        <section className="card">
          <h2>Other responses</h2>
          <div className="table-wrap">
            <table className="tbl plain">
              <thead>
                <tr><th>Response</th><th className="num">Walkway blocked</th><th className="num">Average wait</th><th className="num">Gave up</th></tr>
              </thead>
              <tbody>
                {r.others.map((o) => (
                  <tr key={o.action}>
                    <td>{owner(o.label)}</td>
                    <td className="num">{minutes(o.summary.blocked_min)}</td>
                    <td className="num">{mmss(o.summary.avg_wait_s)}</td>
                    <td className="num">{o.summary.gave_up}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
      <p className="footer-note">Simulated from a model of your floor. Real days will differ.</p>
    </>
  )
}
