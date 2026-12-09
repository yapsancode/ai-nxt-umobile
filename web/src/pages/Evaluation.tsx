import { useEffect, useState } from 'react'
import { api } from '../api/client'
import type { EvalPolicy, Evaluation as Ev } from '../api/types'
import { useTheme, type Palette } from '../theme'
import { StaffingCard } from '../components/StaffingCard'
import { SpaceUseCard } from '../components/SpaceUseCard'
import { ForecastCheck } from '../components/ForecastCheck'

const SHOW_FORECAST_CHECK = new URLSearchParams(window.location.search).has('forecastcheck')

type Key = 'blocked_s' | 'obstruction_to_alert_s' | 'missed_alerts' | 'false_alerts' | 'avg_wait_s' | 'abandoned' | 'staff_min'
const METRICS: { k: Key; t: string; tech: string; u: string }[] = [
  { k: 'blocked_s', t: 'Time the walkway was blocked', tech: 'passage blocked', u: 's' },
  { k: 'obstruction_to_alert_s', t: 'Time from problem to warning', tech: 'obstruction to alert', u: 's' },
  { k: 'missed_alerts', t: 'Problems nobody was warned about', tech: 'missed alerts', u: '' },
  { k: 'false_alerts', t: 'Warnings that were not needed', tech: 'false alerts', u: '' },
  { k: 'avg_wait_s', t: 'Average wait in line', tech: 'avg wait', u: 's' },
  { k: 'abandoned', t: 'Customers who gave up', tech: 'abandoned', u: 'people' },
  { k: 'staff_min', t: 'Extra staff time', tech: 'staff minutes', u: 'min' },
]
const colorOf = (p: Palette): Record<EvalPolicy['policy'], string> => ({ none: p.barNone, rule: p.link, flowline: p.blue })

interface CountAccuracy {
  dataset: string
  detector: string
  frames: number
  mae: number
  mape: number
  bias: number
  mean_gt_count: number
  licence_note: string
}

const fmt = (v: number | null) => (v === null ? 'n/a' : Number.isInteger(v) ? String(v) : v.toFixed(1))

export function Evaluation() {
  const P = useTheme().palette
  const COLOR = colorOf(P)
  const [ev, setEv] = useState<Ev | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [acc, setAcc] = useState<CountAccuracy | null>(null)
  useEffect(() => {
    api.evaluation().then(setEv).catch((e: Error) => setErr(e.message))
    fetch(`${import.meta.env.BASE_URL}count-accuracy.json`)
      .then((r) => (r.ok ? r.json() : null))
      .then((d: CountAccuracy | null) => setAcc(d))
      .catch(() => setAcc(null))
  }, [])

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>Results: three ways of running the same floor</h1>
          <p className="muted">Seeded simulated runs, not field data. Lower is better for every row.</p>
        </div>
      </div>
      {err && <div className="err">{err}</div>}
      {!ev && !err && <div className="card empty">Running seeded simulations (about 1-2 s)</div>}
      {ev && (
        <>
          <div className="card">
            <div className="kicker">
              {ev.scenario} · {ev.runs} runs per policy
            </div>
            <div className="table-wrap">
              <table className="tbl">
                <thead>
                  <tr>
                    <th>What we measured</th>
                    {ev.policies.map((p) => (
                      <th key={p.policy} className="num">
                        {p.label}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {METRICS.map((m) => (
                    <tr key={m.k}>
                      <td>
                        {m.t} {m.u && <span className="muted">({m.u})</span>}
                        <div className="tech">{m.tech}</div>
                      </td>
                      {ev.policies.map((p) => (
                        <td key={p.policy} className="num">
                          {fmt(p[m.k])}
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>

          <div className="card">
            <div className="kicker">Comparison (lower is better; bars scaled per metric)</div>
            <div className="legend">
              {ev.policies.map((p) => (
                <span key={p.policy}>
                  <i style={{ background: COLOR[p.policy], border: `1px solid ${P.link}` }} />
                  {p.label}
                </span>
              ))}
            </div>
            <div className="bars">
              {METRICS.map((m) => {
                const max = Math.max(1e-9, ...ev.policies.map((p) => p[m.k] ?? 0))
                return (
                  <div key={m.k} className="bar-group">
                    <div className="bar-title">
                      {m.t} {m.u && <span className="muted">({m.u})</span>}
                      <span className="tech"> · {m.tech}</span>
                    </div>
                    {ev.policies.map((p) => {
                      const v = p[m.k]
                      return (
                        <div key={p.policy} className="bar-row">
                          <span className="bar-name">{p.label}</span>
                          <div className="bar-track">
                            <div className="bar-fill" style={{ width: `${v === null ? 0 : (v / max) * 100}%`, background: COLOR[p.policy] }} />
                          </div>
                          <span className="mono bar-val">{fmt(v)}</span>
                        </div>
                      )
                    })}
                  </div>
                )
              })}
            </div>
          </div>

          <StaffingCard />

          <SpaceUseCard />

          {/* Hidden until there is real history: on the synthetic days (some deliberately odd, e.g. a
              Sunday that empties after 10:00) a same-weekday forecast scores ~96 % MAPE, which says
              more about the generator than about forecasting. Shown with ?forecastcheck. */}
          {SHOW_FORECAST_CHECK && <ForecastCheck />}

          <div className="card">
            <div className="kicker">How fast the supervisor decided</div>
            <div className="tile-value">
              {ev.operator_decision_s === null ? 'not measured yet' : ev.operator_decision_s.toFixed(1)}
              {ev.operator_decision_s !== null && <small>s, from alert to sending the action</small>}
            </div>
            {ev.notes.length > 0 && (
              <ul className="notes">
                {ev.notes.map((n, i) => (
                  <li key={i}>{n}</li>
                ))}
              </ul>
            )}
          </div>
          <div className="card">
            <div className="kicker">Counting real people, checked against hand labels</div>
            {acc ? (
              <>
                <div className="acc-grid">
                  <div><b>{acc.mae.toFixed(2)}</b><span>people average error (MAE)</span></div>
                  <div><b>{acc.mape.toFixed(1)}%</b><span>mean absolute % error</span></div>
                  <div><b>{acc.frames.toLocaleString()}</b><span>frames, all labelled by hand</span></div>
                  <div><b>{acc.bias.toFixed(1)}</b><span>bias (it undercounts)</span></div>
                </div>
                <p className="muted small">
                  {acc.dataset}. {acc.detector}. Mean real count {acc.mean_gt_count.toFixed(1)} people/frame.
                  This is a plain off-the-shelf baseline, not a claim that our counting is accurate — the error grows in denser crowds. It shows the brief's evaluation method working end to end.
                </p>
                <p className="muted small">{acc.licence_note}</p>
              </>
            ) : (
              <div className="muted small">Count-accuracy result not available on this build.</div>
            )}
          </div>
          <p className="footer-note">Seeded simulated runs, not field data.</p>
        </>
      )}
    </div>
  )
}
