import { useEffect, useRef, useState } from 'react'
import { api } from '../api/client'
import type { PlanRequest } from '../api/types'
import { useTheme } from '../theme'
import { mmss, useApp } from '../util'
import { venueWords } from '../venueWords'
import { DataTag } from './DataTag'

// Mirrors crates/sim/src/engine/space_use.rs
interface ZoneUse {
  id: string
  label: string
  kind: string | null
  area_m2: number
  capacity: number
  mean_occupancy: number
  peak_occupancy: number
  mean_ratio: number
  peak_ratio: number
  mean_dwell_s: number
  p90_dwell_s: number
  dwell_count: number
  unused_share: number
}
interface SpaceUse {
  sample_s: number
  samples: number
  floor: ZoneUse
  zones: ZoneUse[]
  clash_s: number
  clash_person_s: number
  walk: { cell_m: number; cols: number; rows: number; visits: number[] }
}
interface Busy {
  id: string
  label: string
  open_min: number
  busy_pct: number
}
interface Loaded {
  use: SpaceUse | null
  busy: Busy[]
}

const REQ: PlanRequest = { from: 'fresh', situation: 'lunch_rush', crowd_pct: 0, lanes: 1, minutes: 30, space_use: true, seed: 42 }
const HARDLY = 0.8
const xy = (p: unknown): [number, number] => (Array.isArray(p) ? [p[0], p[1]] : [(p as { x: number }).x, (p as { y: number }).y])
const poly = (p: unknown[]) => p.map((q) => xy(q).join(',')).join(' ')

export function SpaceUseCard() {
  const { space } = useApp()
  const P = useTheme().palette
  const [data, setData] = useState<Loaded | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const reqId = useRef(0)
  const siteId = space?.id

  useEffect(() => {
    const id = ++reqId.current
    setData(null)
    setErr(null)
    api
      .plan(REQ)
      .then((r) => {
        if (id !== reqId.current) return
        const s = r.baseline.summary
        setData({ use: (s.space_use as SpaceUse | undefined) ?? null, busy: s.checkout_busy ?? [] })
      })
      .catch((e: Error) => id === reqId.current && setErr(e.message))
  }, [siteId])

  const kicker = (
    <>
      How the floor is used · lunch rush, 30 min · <DataTag kind="simulated" /> (seed 42)
    </>
  )
  if (err) return <div className="card"><div className="kicker">{kicker}</div><div className="err">{err}</div></div>
  if (!data || !space)
    return (
      <div className="card">
        <div className="kicker">{kicker}</div>
        <div className="empty"><span className="spin" /> Running a 30 minute simulated lunch rush</div>
      </div>
    )
  const u = data.use
  if (!u || !u.walk || !u.zones)
    return (
      <div className="card">
        <div className="kicker">{kicker}</div>
        <div className="empty">Space use needs a newer engine build</div>
      </div>
    )

  const max = Math.max(1, ...u.walk.visits)
  const cell = u.walk.cell_m
  const unused = u.zones.filter((z) => z.unused_share >= HARDLY)
  const busiest = u.zones.reduce<ZoneUse | null>((a, z) => (!a || z.mean_ratio > a.mean_ratio ? z : a), null)
  const clash = u.clash_s > 0
  const kindOf = new Map(space.zones.map((z) => [z.id, z.kind]))
  const ideas: string[] = []
  if (u.clash_s > 60) ideas.push('Turn the line away from the walkway (try Folded or Into aisle).')
  if (unused[0]) ideas.push(`Use ${unused[0].label} for a display or a pop-up.`)
  if (ideas.length < 2 && busiest && busiest.mean_ratio >= 0.9) ideas.push(`${busiest.label} runs at ${Math.round(busiest.mean_ratio * 100)}% of its capacity: widen it or open another ${venueWords(space).lane}.`)
  if (ideas.length === 0) ideas.push('Nothing stands out in this run. Try a busier situation in Simulate.')

  return (
    <div className="card spaceuse">
      <div className="kicker">{kicker}</div>
      <div className="su-grid">
        <div>
          <svg viewBox={`-0.3 -0.3 ${space.width_m + 0.6} ${space.depth_m + 0.6}`} className="su-svg" role="img" aria-label="Floor plan with walking heat map">
            <defs>
              <pattern id="su-hatch" width="0.5" height="0.5" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
                <line x1="0" y1="0" x2="0" y2="0.5" stroke={P.red} strokeWidth="0.14" />
              </pattern>
            </defs>
            <rect x="0" y="0" width={space.width_m} height={space.depth_m} style={{ fill: "var(--sunk)" }} />
            {u.walk.visits.map((v, i) =>
              v > 0 ? (
                <rect key={i} x={(i % u.walk.cols) * cell} y={Math.floor(i / u.walk.cols) * cell} width={cell} height={cell} fill="#7FA2FF" opacity={0.08 + 0.8 * (v / max)} />
              ) : null,
            )}
            {space.zones.map((z) => {
              const zu = u.zones.find((q) => q.id === z.id)
              const hard = !!zu && zu.unused_share >= HARDLY
              const hit = clash && kindOf.get(z.id) === 'passage'
              return (
                <g key={z.id}>
                  {hit && <polygon points={poly(z.poly)} fill="url(#su-hatch)" opacity={0.7} />}
                  <polygon points={poly(z.poly)} fill="none" stroke={hit ? P.red : hard ? P.amber : P.sub} strokeWidth={hard || hit ? 0.1 : 0.05} strokeDasharray={hard ? '0.35 0.25' : undefined} opacity={hard || hit ? 1 : 0.6} />
                </g>
              )
            })}
            {space.fixtures.map((f) => (
              <polygon key={f.id} points={poly(f.poly)} fill="#6B6B65" stroke="#8A8A82" strokeWidth={0.04} opacity={0.9} />
            ))}
            {space.walls.map((w, i) => {
              const [ax, ay] = xy(w.a)
              const [bx, by] = xy(w.b)
              return <line key={i} x1={ax} y1={ay} x2={bx} y2={by} style={{ stroke: "var(--text)" }} strokeWidth={Math.max(0.1, w.thickness_m)} strokeLinecap="square" />
            })}
            {space.zones.map((z) => {
              const zu = u.zones.find((q) => q.id === z.id)
              const hard = !!zu && zu.unused_share >= HARDLY
              const hit = clash && kindOf.get(z.id) === 'passage'
              if (!hard && !hit) return null
              const c = z.poly.map(xy)
              const cx = c.reduce((s, p) => s + p[0], 0) / c.length
              const cy = c.reduce((s, p) => s + p[1], 0) / c.length
              return (
                <text key={z.id} x={cx} y={cy} textAnchor="middle" fontSize={0.55} fontFamily="IBM Plex Mono, monospace" fill={hit ? P.red : P.amber} style={{ stroke: "var(--bg)" }} strokeWidth={0.12} paintOrder="stroke">
                  {hit ? 'line meets walkway' : 'hardly used'}
                </text>
              )
            })}
          </svg>
          <div className="su-legend">
            <span><i className="sw heat" /> Where people walked (visits per {cell} m × {cell} m cell; darkest = {max} visits)</span>
            <span><i className="sw dash" /> Hardly used: empty in 80% or more of the samples (every {u.sample_s} s)</span>
            <span><i className="sw hatch" /> Line meets walkway: someone waited in the walkway</span>
          </div>
        </div>
        <div>
          <table className="tbl plain">
            <tbody>
              <tr>
                <td>Busiest area</td>
                <td className="num">{busiest ? `${busiest.label} · ${Math.round(busiest.mean_ratio * 100)}% of its capacity` : 'n/a'}</td>
              </tr>
              <tr>
                <td>Hardly used</td>
                <td className="num">{unused.length ? unused.map((z) => `${z.label} (empty ${Math.round(z.unused_share * 100)}%)`).join(', ') : 'none'}</td>
              </tr>
              <tr>
                <td>Time people spend in the store <span className="muted">(m:ss)</span></td>
                <td className="num mono">{mmss(u.floor.mean_dwell_s)}</td>
              </tr>
              <tr>
                <td>Time the line stood in the walkway <span className="muted">(m:ss)</span></td>
                <td className="num mono">{mmss(u.clash_s)}</td>
              </tr>
            </tbody>
          </table>
          {data.busy.length > 0 && (
            <div className="su-busy">
              <div className="kicker">{venueWords(space).Lanes} busy (% of open time)</div>
              {data.busy.map((b) => (
                <div key={b.id} className="su-bar">
                  <span>{b.label}</span>
                  <div className="bar-track"><div className="bar-fill" style={{ width: `${Math.min(100, b.busy_pct)}%`, background: P.link }} /></div>
                  <span className="mono bar-val">{Math.round(b.busy_pct)}%</span>
                </div>
              ))}
            </div>
          )}
          <div className="su-ideas">
            <div className="kicker">Ideas to try in Simulate</div>
            <ul>{ideas.slice(0, 2).map((t) => <li key={t}>{t}</li>)}</ul>
            <a className="btn" href="#/simulate">Open Simulate</a>
          </div>
        </div>
      </div>
    </div>
  )
}
