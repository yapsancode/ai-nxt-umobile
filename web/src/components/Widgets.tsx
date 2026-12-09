import { useEffect, useState } from 'react'
import { api } from '../api/client'
import type { Alert, ArchiveStatus, DataKept as DataKeptT, Frame, Space, ZoneRecord } from '../api/types'
import { f1, f2, mmss, recordFor } from '../util'

export function Pill({ tone, children, title, className = '' }: { tone: 'neutral' | 'amber' | 'red' | 'green'; children: React.ReactNode; title?: string; className?: string }) {
  return (
    <span className={`pill ${tone} ${className}`} title={title}>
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
      <div className="kicker">Zone records (as sent by the cameras)</div>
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

/** One line on where the live session is kept; the numbers come from GET /api/archive. */
function archiveLine(a: ArchiveStatus): string {
  if (!a.enabled) return 'Database off: this session is kept in memory only'
  const n = (v: number) => v.toLocaleString('en-US')
  const since = a.oldest ? ` · since ${new Date(a.oldest).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })}` : ''
  return `Stored in a SQLite database on this server · ${n(a.events)} events · ${n(a.zone_counts)} zone counts${since}`
}

export function DataKept({ defaultOpen = false }: { defaultOpen?: boolean }) {
  const [open, setOpen] = useState(defaultOpen)
  const [d, setD] = useState<DataKeptT | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [archive, setArchive] = useState<ArchiveStatus | null>(null)
  useEffect(() => {
    if (!open || d) return
    api.dataKept().then(setD).catch((e: Error) => setErr(e.message))
    api.archive().then(setArchive).catch(() => setArchive(null))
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
          {d && archive && <p className="mono muted">{archiveLine(archive)}</p>}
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
