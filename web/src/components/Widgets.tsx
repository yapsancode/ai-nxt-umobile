import { useEffect, useState } from 'react'
import { api } from '../api/client'
import type { Alert, DataKept as DataKeptT, Frame, HistoryEvent, Space, ZoneRecord } from '../api/types'
import { TONE_COLOR, f1, f2, mmss, recordFor } from '../util'

export function Pill({ tone, children, title }: { tone: 'neutral' | 'amber' | 'red' | 'green'; children: React.ReactNode; title?: string }) {
  return (
    <span className={`pill ${tone}`} title={title}>
      {children}
    </span>
  )
}

export function AlertCard({ alert }: { alert: Alert }) {
  const tone = alert.level === 'ok' ? 'neutral' : alert.level === 'watch' || alert.level === 'review' ? 'amber' : 'red'
  return (
    <div className={`card alert-card ${tone}`}>
      <div className="alert-top">
        <span className="kicker">{alert.level.toUpperCase()}</span>
        <span className="mono muted">{alert.since ? `since ${alert.since}` : 'no active alert'}</span>
      </div>
      <h3>{alert.title}</h3>
      <p>{alert.reason}</p>
      {alert.ai_text && <p className="ai-text">{alert.ai_text}</p>}
      <dl className="kv">
        <dt>Zone</dt>
        <dd>{alert.zone || '–'}</dd>
        <dt>Overlap</dt>
        <dd>{f1(alert.overlap_s)} s</dd>
        <dt>Confidence</dt>
        <dd>{Math.round(alert.confidence * 100)}%</dd>
        <dt>Frame age</dt>
        <dd>{f1(alert.frame_age_s)} s</dd>
      </dl>
      <a className="btn primary" href="#/simulate">
        Simulate responses
      </a>
    </div>
  )
}

function Tile({ label, value, unit, sub, tone }: { label: string; value: string; unit?: string; sub?: string; tone?: 'amber' | 'red' | 'dim' }) {
  return (
    <div className={`tile ${tone ?? ''}`}>
      <div className="tile-label">{label}</div>
      <div className="tile-value">
        {value}
        {unit && <small>{unit}</small>}
      </div>
      {sub && <div className="tile-sub">{sub}</div>}
    </div>
  )
}

function measure(rec: ZoneRecord | null, key: 'waiting_est' | 'arrivals_per_min' | 'passing_per_min') {
  if (!rec) return { value: 'unknown', sub: 'no record', tone: 'dim' as const }
  const v = rec[key]
  if (rec.status === 'unknown' || v === null) return { value: 'unknown', sub: 'no count', tone: 'dim' as const }
  if (rec.status === 'uncertain') return { value: f1(v), sub: `uncertain · last obs ${Math.round(rec.last_obs_age_s)}s`, tone: 'amber' as const }
  return { value: key === 'waiting_est' ? String(Math.round(v)) : f1(v), sub: `conf ${Math.round(rec.confidence * 100)}%`, tone: undefined }
}

export function Measures({ frame, space }: { frame: Frame; space: Space | null }) {
  const q = recordFor(space, frame.records, 'queue')
  const p = recordFor(space, frame.records, 'passage')
  const arr = measure(q, 'arrivals_per_min')
  const wait = measure(q, 'waiting_est')
  const pass = measure(p, 'passing_per_min')
  return (
    <>
      <div className="tiles three">
        <Tile label="Arrivals / min" value={arr.value} sub={arr.sub} tone={arr.tone} />
        <Tile label="Waiting" value={wait.value} sub={wait.sub} tone={wait.tone} />
        <Tile label="Passing / min" value={pass.value} sub={pass.sub} tone={pass.tone} />
      </div>
      <div className="tiles three">
        <Tile label="Queue" value={String(frame.queue.length)} unit="people" />
        <Tile label="Est. wait" value={mmss(frame.queue.est_wait_s)} unit="m:ss" />
        <Tile label="Abandoned" value={String(frame.queue.abandoned)} unit="people" />
      </div>
    </>
  )
}

export function ForecastLine({ frame }: { frame: Frame }) {
  const f = frame.forecast
  return (
    <div className="card forecast">
      <div className="kicker">Forecast</div>
      <div className={`fc-main ${f.spill_in_s !== null ? 'amber' : ''}`}>{f.spill_in_s !== null ? `Spill in ~${mmss(f.spill_in_s)}` : 'No spill expected'}</div>
      <div className="mono muted">
        Passage LOS {f.passage_los_in_3min} in 3 min · queue {f.queue_now} → {f.queue_in_3min}
      </div>
    </div>
  )
}

export function RecordsTable({ records }: { records: ZoneRecord[] }) {
  return (
    <div className="card">
      <div className="kicker">Zone records</div>
      <div className="table-wrap">
        <table className="tbl mono">
          <thead>
            <tr>
              <th>window</th>
              <th>zone</th>
              <th>waiting</th>
              <th>arr/min</th>
              <th>pass/min</th>
              <th>overlap s</th>
              <th>frame_ts</th>
              <th>conf</th>
              <th>status</th>
            </tr>
          </thead>
          <tbody>
            {records.map((r) => (
              <tr key={r.zone}>
                <td>{r.window}</td>
                <td>{r.zone}</td>
                <td>{r.waiting_est === null ? 'unknown' : r.waiting_est}</td>
                <td>{r.arrivals_per_min === null ? 'unknown' : f1(r.arrivals_per_min)}</td>
                <td>{r.passing_per_min === null ? 'unknown' : f1(r.passing_per_min)}</td>
                <td>{f1(r.passage_overlap_s)}</td>
                <td>{r.frame_ts}</td>
                <td>{f2(r.confidence)}</td>
                <td className={r.status === 'ok' ? '' : 'amber'}>{r.status === 'uncertain' ? `uncertain · ${Math.round(r.last_obs_age_s)}s` : r.status}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  )
}

export function Trend({ trend }: { trend: Frame['trend'] }) {
  const W = 640
  const H = 220
  const L = 44
  const R = 48
  const T = 14
  const B = 34
  const n = trend.length
  const maxQ = Math.max(10, ...trend.map((t) => t.queue))
  const qMax = Math.ceil(maxQ / 5) * 5
  const maxD = Math.max(1.5, ...trend.map((t) => t.passage_density))
  const dMax = Math.ceil(maxD * 2) / 2
  const x = (i: number) => L + (n <= 1 ? 0 : (i / (n - 1)) * (W - L - R))
  const yq = (v: number) => T + (1 - v / qMax) * (H - T - B)
  const yd = (v: number) => T + (1 - v / dMax) * (H - T - B)
  const qPath = trend.map((t, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)},${yq(t.queue).toFixed(1)}`).join(' ')
  const dPath = trend.map((t, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)},${yd(t.passage_density).toFixed(1)}`).join(' ')
  const ticks = [0, 1, 2, 3, 4].map((k) => k / 4)
  const xTicks = n > 1 ? [0, Math.floor((n - 1) / 3), Math.floor(((n - 1) * 2) / 3), n - 1] : []
  return (
    <div className="card">
      <div className="kicker">Last 10 min</div>
      <svg className="trend" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Queue length and passage density over the last 10 minutes">
        {ticks.map((k) => (
          <g key={k}>
            <line x1={L} x2={W - R} y1={T + k * (H - T - B)} y2={T + k * (H - T - B)} stroke="#2F2F2C" strokeWidth={1} />
            <text x={L - 6} y={T + k * (H - T - B) + 3} textAnchor="end" className="axis">
              {Math.round(qMax * (1 - k))}
            </text>
            <text x={W - R + 6} y={T + k * (H - T - B) + 3} className="axis amber-t">
              {(dMax * (1 - k)).toFixed(1)}
            </text>
          </g>
        ))}
        {dMax >= 0.72 && (
          <g>
            <line x1={L} x2={W - R} y1={yd(0.72)} y2={yd(0.72)} stroke="#EDB045" strokeDasharray="5 4" strokeWidth={1} />
            <text x={L + 4} y={yd(0.72) - 4} className="axis amber-t">
              LOS D 0.72 p/m²
            </text>
          </g>
        )}
        {n > 1 && <path d={qPath} fill="none" stroke="#7FA2FF" strokeWidth={2} />}
        {n > 1 && <path d={dPath} fill="none" stroke="#EDB045" strokeWidth={2} />}
        {xTicks.map((i) => (
          <text key={i} x={x(i)} y={H - B + 16} textAnchor="middle" className="axis">
            {trend[i].clock}
          </text>
        ))}
        <text x={L} y={H - 4} className="axis">
          Time (hh:mm:ss, one point per 10 s)
        </text>
        <text x={4} y={10} className="axis link-t">
          Queue (people)
        </text>
        <text x={W - 4} y={10} textAnchor="end" className="axis amber-t">
          Passage density (p/m²)
        </text>
      </svg>
      <div className="legend">
        <span><i style={{ background: '#7FA2FF' }} />Queue length (people, left axis)</span>
        <span><i style={{ background: '#EDB045' }} />Passage density (p/m², right axis)</span>
      </div>
    </div>
  )
}

const KIND_TONE: Record<HistoryEvent['kind'], 'neutral' | 'amber' | 'red' | 'green'> = {
  alert: 'red',
  review: 'amber',
  dispatch: 'neutral',
  ack: 'neutral',
  done: 'green',
  check: 'green',
  scenario: 'amber',
  link: 'neutral',
}

export function History({ online }: { online: boolean }) {
  const [items, setItems] = useState<HistoryEvent[]>([])
  const [err, setErr] = useState<string | null>(null)
  useEffect(() => {
    if (!online) return
    let alive = true
    const load = () =>
      api
        .history()
        .then((h) => {
          if (alive) {
            setItems(h)
            setErr(null)
          }
        })
        .catch((e: Error) => alive && setErr(e.message))
    load()
    const id = window.setInterval(load, 3000)
    return () => {
      alive = false
      window.clearInterval(id)
    }
  }, [online])
  const list = [...items].reverse()
  return (
    <div className="card">
      <div className="kicker">History</div>
      {err && <div className="err">{err}</div>}
      {list.length === 0 && !err && <p className="muted">No events yet.</p>}
      <ul className="history">
        {list.slice(0, 40).map((h, i) => (
          <li key={`${h.t}-${i}`}>
            <span className="mono muted">{h.clock}</span>
            <span className="dot" style={{ background: TONE_COLOR[KIND_TONE[h.kind]] }} />
            <span className="h-text">
              {h.text}
              {(h.passage_los || h.entrance_los) && (
                <span className="mono muted">
                  {' '}
                  · Passage LOS {h.passage_los ?? '–'} · Entrance LOS {h.entrance_los ?? '–'}
                </span>
              )}
            </span>
            <span className="mono muted tag">{h.kind}</span>
          </li>
        ))}
      </ul>
    </div>
  )
}

export function DataKept({ defaultOpen = false }: { defaultOpen?: boolean }) {
  const [open, setOpen] = useState(defaultOpen)
  const [d, setD] = useState<DataKeptT | null>(null)
  const [err, setErr] = useState<string | null>(null)
  useEffect(() => {
    if (!open || d) return
    api.dataKept().then(setD).catch((e: Error) => setErr(e.message))
  }, [open, d])
  return (
    <div className="card">
      <button type="button" className="collapse" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className="kicker">Data kept</span>
        <span className="mono muted">{open ? 'Hide' : 'Show'}</span>
      </button>
      {open && (
        <div className="datakept">
          {err && <div className="err">{err}</div>}
          {!d && !err && <p className="muted">Loading</p>}
          {d && (
            <>
              <div>
                <h4>Stored</h4>
                <ul>{d.stored.map((s) => <li key={s}>{s}</li>)}</ul>
              </div>
              <div>
                <h4>Never stored</h4>
                <ul>{d.never_stored.map((s) => <li key={s}>{s}</li>)}</ul>
              </div>
              <div>
                <h4>Retention</h4>
                <ul>{d.retention.map((s) => <li key={s}>{s}</li>)}</ul>
              </div>
            </>
          )}
        </div>
      )}
    </div>
  )
}
