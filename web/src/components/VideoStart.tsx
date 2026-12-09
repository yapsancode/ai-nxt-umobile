import { useEffect, useMemo, useState } from 'react'
import clip from '../clips/clip-auckland.json'
import { api } from '../api/client'
import type { VideoSite } from '../api/types/video'

/** What scripts/vision/clip_to_sim.py measured from a checkout clip (box coordinates only). */
export interface ClipMeasured {
  clip: string
  source: string | null
  licence: string | null
  duration_s: number
  people_tracked: number
  privacy: string
  observed: { people_waiting_mean: number; people_waiting_max: number; checkout_busy_pct: number; cashiers_on_duty: number }
  service_time: { value_s: number | null; samples: number; status: string; why: string }
  arrivals: { value_per_min: number | null; samples: number; status: string; why: string }
  walk_speed: { value_m_s: number | null; status: string; why: string }
  sim_start: { checkouts_open: number; people_in_line: number; service_s: number | null; customers_per_min: number | null; steady_line: boolean; notes: string[] }
  line_per_second: number[]
  zones: Record<string, [number, number][]>
  aspect: number
  /** [t seconds, track id, x 0..1, y 0..1 (box centre), zone: p paying | l line | c cashier] */
  replay: [number, number, number, number, string][]
}

export const CLIP = clip as unknown as ClipMeasured

/** Customers a minute to start Simulate with: measured if the clip showed arrivals; otherwise, if
 *  the line held steady with the counter busy, about what one checkout serves (an inference). */
export function clipCustomers(m: ClipMeasured, serviceS: number): { n: number; how: 'measured' | 'inferred' } | null {
  if (m.arrivals.value_per_min !== null) return { n: Math.round(m.arrivals.value_per_min), how: 'measured' }
  if (!m.sim_start.steady_line) return null
  const svc = m.service_time.value_s ?? serviceS
  return { n: Math.max(1, Math.round(((60 / svc) * m.observed.checkout_busy_pct) / 100) * m.sim_start.checkouts_open), how: 'inferred' }
}

const ZONE_CLASS: Record<string, string> = { serving: 'z-serving', line: 'z-line', staff: 'z-staff' }

/** Dots of the tracked people over the clip, in the camera's view (no picture). */
export function ClipReplay({ m }: { m: ClipMeasured }) {
  const [t, setT] = useState(0)
  const [play, setPlay] = useState(true)
  useEffect(() => {
    if (!play) return
    const id = window.setInterval(() => setT((v) => (v + 0.2 > m.duration_s ? 0 : Math.round((v + 0.2) * 10) / 10)), 200)
    return () => window.clearInterval(id)
  }, [play, m.duration_s])
  const W = 320
  const H = W / m.aspect
  const now = useMemo(() => m.replay.filter((p) => Math.abs(p[0] - t) < 0.11), [m.replay, t])
  const trail = useMemo(() => m.replay.filter((p) => p[0] < t && p[0] > t - 3), [m.replay, t])
  const waiting = m.line_per_second[Math.min(m.line_per_second.length - 1, Math.floor(t))] ?? 0
  return (
    <div className="clip-replay">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Tracked people from the clip, as dots">
        <rect x={0} y={0} width={W} height={H} className="frame" />
        {Object.entries(m.zones).map(([k, poly]) => (
          <g key={k}>
            <polygon points={poly.map(([x, y]) => `${x * W},${y * H}`).join(' ')} className={ZONE_CLASS[k] ?? ''} />
            <text x={poly[0][0] * W + 4} y={poly[0][1] * H + 11} className="zl">
              {k === 'serving' ? 'paying' : k === 'line' ? 'line' : 'cashier'}
            </text>
          </g>
        ))}
        {trail.map((p, i) => (
          <circle key={`t${i}`} cx={p[2] * W} cy={p[3] * H} r={1.4} className="trail" />
        ))}
        {now.map((p) => (
          <circle key={p[1]} cx={p[2] * W} cy={p[3] * H} r={4} className={p[4] === 'p' ? 'dot serving' : p[4] === 'l' ? 'dot line' : 'dot staff'} />
        ))}
      </svg>
      <div className="fr tight">
        <button type="button" className="btn small" onClick={() => setPlay((p) => !p)} aria-label={play ? 'Pause' : 'Play'}>
          {play ? 'Pause' : 'Play'}
        </button>
        <input type="range" min={0} max={m.duration_s} step={0.2} value={t} onChange={(e) => (setPlay(false), setT(Number(e.target.value)))} aria-label="Time in the clip" />
        <span className="mono small">
          {t.toFixed(1)} s · {waiting} waiting
        </span>
      </div>
    </div>
  )
}

/** Rows of measured numbers (shared by the sample clip and a floor's own video). */
function MeasuredRows({ m, serviceS, customers }: { m: Pick<ClipMeasured, 'observed' | 'service_time' | 'arrivals'>; serviceS: number; customers: { n: number; how: string } | null }) {
  const svc = m.service_time.value_s
  return (
    <table className="tbl compact">
      <tbody>
        <tr>
          <td>Cashiers on duty</td>
          <td className="num">{m.observed.cashiers_on_duty}</td>
          <td className="tag ok">measured</td>
        </tr>
        <tr>
          <td>People waiting</td>
          <td className="num">
            {m.observed.people_waiting_mean} avg · {m.observed.people_waiting_max} max
          </td>
          <td className="tag ok">measured</td>
        </tr>
        <tr>
          <td>Checkout busy</td>
          <td className="num">{m.observed.checkout_busy_pct}%</td>
          <td className="tag ok">measured</td>
        </tr>
        <tr title={m.service_time.why}>
          <td>Time per customer</td>
          <td className="num">{svc !== null ? `${svc} s` : `${serviceS} s`}</td>
          <td className={`tag ${svc !== null ? 'ok' : 'no'}`}>{svc !== null ? 'measured' : 'not in clip, kept'}</td>
        </tr>
        <tr title={m.arrivals.why}>
          <td>Customers a minute</td>
          <td className="num">{customers ? customers.n : '–'}</td>
          <td className={`tag ${customers?.how === 'measured' ? 'ok' : 'no'}`}>{customers ? (customers.how === 'measured' ? 'measured' : 'estimated') : 'not in clip'}</td>
        </tr>
      </tbody>
    </table>
  )
}

/** "Measured from video" card in Simulate's starting point: this floor's own video if it has one, else the bundled sample. */
export function VideoStart({ siteId, serviceS, onUse }: { siteId: string; serviceS: number; onUse: (customers: number | null, serviceS: number | null) => void }) {
  const [open, setOpen] = useState(false)
  const [own, setOwn] = useState<VideoSite | null>(null)
  useEffect(() => {
    let dead = false
    setOwn(null)
    if (siteId) {
      api
        .videoForSite(siteId)
        .then((v) => !dead && setOwn(v ?? null))
        .catch(() => undefined)
    }
    return () => {
      dead = true
    }
  }, [siteId])

  if (own) {
    const m = own.measured
    const c = m.arrivals.value_per_min !== null ? { n: Math.round(m.arrivals.value_per_min), how: 'measured' } : null
    return (
      <div className="video-start">
        <div className="fr tight">
          <span className="small">
            <b>From this floor's video:</b> {own.clip}
          </span>
          <button type="button" className="linkbtn small" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
            {open ? 'Hide' : 'Show'}
          </button>
        </div>
        {open && (
          <>
            <MeasuredRows m={m} serviceS={serviceS} customers={c} />
            <p className="footer-note">
              {m.duration_s.toFixed(0)} s clip · {m.people_tracked} tracks · positions only, no picture kept
            </p>
          </>
        )}
        <button type="button" className="btn small" onClick={() => onUse(c ? c.n : null, m.service_time.value_s)}>
          Use the video's numbers
        </button>
      </div>
    )
  }

  const m = CLIP
  const c = clipCustomers(m, serviceS)
  return (
    <div className="video-start">
      <div className="fr tight">
        <span className="small">
          <b>From video:</b> {m.clip}
        </span>
        <button type="button" className="linkbtn small" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
          {open ? 'Hide' : 'Show'}
        </button>
      </div>
      <p className="muted footer-note">Sample clip: its numbers, run on this floor plan.</p>
      {open && (
        <>
          <MeasuredRows m={m} serviceS={serviceS} customers={c} />
          <ClipReplay m={m} />
          <p className="footer-note" title={m.sim_start.notes.join(' ')}>
            {m.sim_start.steady_line ? 'Line held steady with the counter busy, so customers a minute ≈ what one checkout serves. ' : ''}
            {m.duration_s.toFixed(0)} s clip · {m.people_tracked} tracks · positions only, no picture kept · {m.source}
          </p>
        </>
      )}
      <button type="button" className="btn small" onClick={() => onUse(c ? c.n : null, null)}>
        Use these numbers
      </button>
    </div>
  )
}
