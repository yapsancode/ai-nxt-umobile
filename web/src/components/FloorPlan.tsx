import { useMemo } from 'react'
import { isSelfService, type Frame, type Level, type Los, type PlanSample, type Pt, type Space } from '../api/types'
import { bbox, pointInPoly } from '../geometry'
import { losOf } from '../util'
import { useTheme, type Palette } from '../theme'
import { venueWords } from '../venueWords'
import { NetworkLayer2D } from './network/NetworkLayer2D'
import type { NetModel } from './network/netModel'
import { useLabelsOn } from './labelStore'
import type { BarrierStatus } from '../api/types'
import { BarrierGate2D } from './BarrierGate'

export type DotKind = 'shopper' | 'passer' | 'staff' | 'group' | 'waiting'
export interface Dot {
  x: number
  y: number
  k: DotKind
  serving?: boolean
  /** Stable person id. Without it React reuses dots by list position, so when anyone enters or
   * leaves, every later dot slides to someone else's spot (people appear to teleport). */
  id?: number
}
export interface FloorView {
  dots: Dot[]
  lanesOpen: number
  /** Open state per checkout id, from the live stream. Any checkout can be opened or closed by
   *  name, so "the first N are open" is wrong; replays without it fall back to that rule. */
  openById?: Record<string, boolean>
  walkway: Level
  entrance: Level
  heat?: Frame['heat'] | null
  smooth?: boolean
  spillLabel?: boolean
  /** Team members with a known spot (metres), drawn as lettered markers. */
  team?: TeamMarker[]
  /** Where open tasks want someone to go. */
  pins?: TaskPin[]
  /** A line option's path in metres (head first), drawn faintly: the Simulate preview. */
  preview?: [number, number][] | null
}
export interface TeamMarker {
  id: string
  name: string
  x: number
  y: number
  status: 'free' | 'on_task' | 'offline'
}
export interface TaskPin {
  x: number
  y: number
  label?: string
  /** sent: waiting for someone; accepted: someone is on it */
  state: 'sent' | 'accepted' | 'on_way'
}

export type DotColors = Record<DotKind, string>
export const dotColors = (p: Palette): DotColors => ({ shopper: p.shopper, passer: p.passer, staff: p.staff, group: p.group, waiting: p.amber })

export function viewFromFrame(f: Frame, heat = false): FloorView {
  const dots: Dot[] = f.people.map((p) => ({
    id: p.id,
    x: p.x,
    y: p.y,
    k: p.state === 'queuing' ? 'waiting' : p.kind,
    serving: p.state === 'serving',
  }))
  const lv = (l: Los): Level => (l === 'A' || l === 'B' ? 'clear' : l === 'C' ? 'busy' : l === 'D' ? 'crowded' : 'blocked')
  const openById: Record<string, boolean> = {}
  for (const l of f.lanes ?? []) if (l.id) openById[l.id] = l.open
  return { dots, lanesOpen: f.lanes_open, openById, walkway: lv(f.passage.los), entrance: lv(f.entrance.los), heat: heat ? f.heat : null, smooth: true }
}

type SpaceLane = Space['service_points'][number]['lanes'][number]

/** Is each checkout of the plan open (same order as the plan's lanes)? Self-checkouts are always
 *  open. Without per-id states (replays), the first `lanesOpen` staffed checkouts are. */
export function laneOpenFlags(space: Space, view: Pick<FloorView, 'lanesOpen' | 'openById'>): boolean[] {
  const lanes: SpaceLane[] = space.service_points.flatMap((sp) => sp.lanes)
  let staffed = 0
  return lanes.map((l) => {
    const known = view.openById?.[l.id]
    if (known !== undefined) return known
    if (isSelfService(l.kind)) return true
    return staffed++ < view.lanesOpen
  })
}

/** A counter shows as staffed when an open checkout stands at it (nearest checkout within 3 m). */
export function counterOpenFlags(space: Space, flags: boolean[]): (id: string) => boolean {
  const lanes = space.service_points.flatMap((sp) => sp.lanes)
  const counters = space.fixtures.filter((f) => f.kind === 'counter')
  const on = new Set<string>()
  lanes.forEach((l, i) => {
    if (!flags[i]) return
    let best: { id: string; d: number } | null = null
    for (const c of counters) {
      const b = bbox(c.poly)
      const dx = Math.max(b.x0 - l.pos[0], 0, l.pos[0] - b.x1)
      const dy = Math.max(b.y0 - l.pos[1], 0, l.pos[1] - b.y1)
      const d = Math.hypot(dx, dy)
      if (d <= 3 && (!best || d < best.d)) best = { id: c.id, d }
    }
    if (best) on.add(best.id)
  })
  return (id) => on.has(id)
}

const CODE: DotKind[] = ['shopper', 'passer', 'staff', 'group', 'waiting']
export function dotsFromSample(s: PlanSample): Dot[] {
  return s.people.map(([x, y, c]) => ({ x, y, k: CODE[c] ?? 'shopper' }))
}

const pts = (p: Pt[]) => p.map(([x, y]) => `${x},${y}`).join(' ')
const FILL: Record<Level, number> = { clear: 0.1, busy: 0.14, crowded: 0.22, blocked: 0.28 }

interface Box {
  x0: number
  y0: number
  x1: number
  y1: number
}
const hit = (a: Box, b: Box) => a.x0 < b.x1 && a.x1 > b.x0 && a.y0 < b.y1 && a.y1 > b.y0

interface Cand {
  x: number
  y: number
  anchor: 'start' | 'middle' | 'end'
}
interface Placed {
  text: string
  fs: number
  x: number
  y: number
  anchor: Cand['anchor']
  fill: string
  box: Box
}

function boxOf(text: string, fs: number, c: Cand): Box {
  const w = text.length * fs * 0.6 + 0.2
  const x0 = c.anchor === 'start' ? c.x : c.anchor === 'end' ? c.x - w : c.x - w / 2
  return { x0: x0 - 0.05, x1: x0 + w, y0: c.y - fs * 0.95, y1: c.y + fs * 0.3 }
}

/** Place a label at the first candidate that collides with nothing already placed and stays inside the plan. */
function place(text: string, fs: number, fill: string, cands: Cand[], taken: Box[], bounds: Box): Placed {
  let pick = cands[cands.length - 1]
  for (const c of cands) {
    const b = boxOf(text, fs, c)
    if (b.x0 < bounds.x0 || b.x1 > bounds.x1 || b.y0 < bounds.y0 || b.y1 > bounds.y1) continue
    if (taken.some((t) => hit(t, b))) continue
    pick = c
    break
  }
  const box = boxOf(text, fs, pick)
  taken.push(box)
  return { text, fs, x: pick.x, y: pick.y, anchor: pick.anchor, fill, box }
}

function zoneCands(b: Box, fs: number): Cand[] {
  const pad = 0.25
  return [
    { x: b.x0 + pad, y: b.y0 - 0.22, anchor: 'start' },
    { x: b.x0 + pad, y: b.y0 + fs + 0.15, anchor: 'start' },
    { x: b.x1 - pad, y: b.y0 + fs + 0.15, anchor: 'end' },
    { x: b.x0 + pad, y: b.y1 - 0.2, anchor: 'start' },
    { x: b.x1 - pad, y: b.y1 - 0.2, anchor: 'end' },
    { x: (b.x0 + b.x1) / 2, y: (b.y0 + b.y1) / 2 + fs * 0.35, anchor: 'middle' },
  ]
}

export function FloorPlan({ space, view, className, network, barrier }: { space: Space; view: FloorView; className?: string; network?: NetModel | null; barrier?: (BarrierStatus & { pos: [number, number] }) | null }) {
  const { palette: P } = useTheme()
  const labelsOn = useLabelsOn()
  const C = { wall: P.wall, ink: P.ink, sub: P.sub, dim: P.dim, fix: P.fix, fixL: P.fixL, link: P.link, blue: P.blue, red: P.red, amber: P.amber, green: P.green, bg: P.planBg }
  const DOT_COLOR = dotColors(P)
  const levelColor: Record<Level, string> = { clear: P.green, busy: P.amber, crowded: P.amber, blocked: P.red }
  const W = space.width_m
  const D = space.depth_m
  const m = 0.7
  const vb = `${-m} ${-m} ${W + 2 * m} ${D + 2 * m}`
  const bounds: Box = { x0: -m + 0.1, y0: -m + 0.1, x1: W + m - 0.1, y1: D + m - 0.1 }

  const passage = space.zones.find((z) => z.kind === 'passage')
  const entry = space.zones.find((z) => z.kind === 'entry')
  const queues = space.zones.filter((z) => z.kind === 'queue')
  const lanes = space.service_points.flatMap((sp) => sp.lanes)
  const counters = space.fixtures.filter((f) => f.kind === 'counter')
  const openKey = JSON.stringify(view.openById ?? {}) + view.lanesOpen
  // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed by the open states' content
  const laneOpen = useMemo(() => laneOpenFlags(space, view), [space, openKey])
  const counterOn = useMemo(() => counterOpenFlags(space, laneOpen), [space, laneOpen])

  const spill = useMemo(() => (passage ? view.dots.filter((d) => d.k === 'waiting' && pointInPoly([d.x, d.y], passage.poly)) : []), [view.dots, passage])
  const spillKey = spill.length === 0 ? '' : `${Math.round(Math.min(...spill.map((d) => d.x)))}-${Math.round(Math.max(...spill.map((d) => d.x)))}`

  // label layout: checkouts first, then areas, then the spill callout; each avoids what is already placed
  const layout = useMemo(() => {
    const taken: Box[] = []
    const vw = venueWords(space)
    for (const f of space.fixtures) if (f.kind !== 'barrier') taken.push(bbox(f.poly))
    const tillBadges = lanes.map((l, i) => {
      const open = laneOpen[i]
      const text = `${l.label ?? `${l.kind === 'self_checkout' ? 'Self-checkout' : l.kind === 'kiosk' ? 'Kiosk' : vw.Lane} ${i + 1}`} · ${open ? 'open' : 'closed'}`
      const near = counters
        .map((c) => ({ c, b: bbox(c.poly) }))
        .sort((a, b) => Math.hypot(l.pos[0] - (a.b.x0 + a.b.x1) / 2, l.pos[1] - (a.b.y0 + a.b.y1) / 2) - Math.hypot(l.pos[0] - (b.b.x0 + b.b.x1) / 2, l.pos[1] - (b.b.y0 + b.b.y1) / 2))[0]
      const cx = near ? (near.b.x0 + near.b.x1) / 2 : l.pos[0]
      const top = near ? near.b.y0 : l.pos[1]
      const fs = 0.42
      const p = place(text, fs, open ? C.ink : C.sub, [{ x: cx, y: top - 0.45, anchor: 'middle' }, { x: cx, y: (near ? near.b.y1 : l.pos[1]) + 0.9, anchor: 'middle' }], taken, bounds)
      return { ...p, open }
    })
    const areas: Placed[] = []
    const fs = 0.42
    if (passage) areas.push(place('Walkway', fs, C.ink, zoneCands(bbox(passage.poly), fs), taken, bounds))
    queues.forEach((q, i) => areas.push(place(`Line for ${vw.lane} ${i + 1}`, fs, C.ink, zoneCands(bbox(q.poly), fs), taken, bounds)))
    if (entry) areas.push(place('Entrance', fs, C.ink, zoneCands(bbox(entry.poly), fs), taken, bounds))
    let spillLbl: Placed | null = null
    let br: Box | null = null
    if (spill.length > 0 && passage) {
      const pb = bbox(passage.poly)
      const x0 = Math.max(pb.x0 + 0.2, Math.min(...spill.map((d) => d.x)) - 0.6)
      const x1 = Math.min(pb.x1 - 0.2, Math.max(...spill.map((d) => d.x)) + 0.6)
      br = { x0, x1, y0: pb.y1 + 0.12, y1: pb.y1 + 0.42 }
      const cx = (x0 + x1) / 2
      spillLbl = place('Line spills here', 0.46, C.red, [{ x: cx, y: pb.y1 + 1.05, anchor: 'middle' }, { x: x0, y: pb.y1 + 1.05, anchor: 'start' }, { x: x1, y: pb.y1 + 1.05, anchor: 'end' }, { x: cx, y: pb.y0 - 0.25, anchor: 'middle' }], taken, bounds)
    }
    return { tillBadges, areas, spillLbl, br }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [space, laneOpen, spillKey, P])

  // the one-word tag of the line barrier: below its gate, else above, right, left; clear of the other labels
  const barTag = useMemo(() => {
    if (!barrier || !labelsOn) return null
    const [x, y] = barrier.pos
    const taken: Box[] = [...layout.areas.map((a) => a.box), ...layout.tillBadges.map((t) => t.box)]
    if (layout.spillLbl) taken.push(layout.spillLbl.box)
    const fs = 0.42
    const p = place('Barrier', fs, C.ink, [{ x, y: y + 1.15, anchor: 'middle' }, { x, y: y - 1.25, anchor: 'middle' }, { x: x + 1.0, y: y + 0.15, anchor: 'start' }, { x: x - 1.0, y: y + 0.15, anchor: 'end' }], taken, bounds)
    return { x: p.x, y: p.y, anchor: p.anchor, fs }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [barrier?.pos[0], barrier?.pos[1], labelsOn, layout])

  const heat = view.heat
  const heatCells = useMemo(() => {
    if (!heat) return []
    const out: { x: number; y: number; los: Los }[] = []
    for (let r = 0; r < heat.rows; r++)
      for (let c = 0; c < heat.cols; c++) {
        const v = heat.values[r * heat.cols + c]
        if (v >= 0.15) out.push({ x: c * heat.cell_m, y: r * heat.cell_m, los: losOf(v) })
      }
    return out
  }, [heat])

  const wcol = levelColor[view.walkway]
  const ecol = levelColor[view.entrance]
  const halo = { stroke: P.halo, strokeWidth: 0.16, paintOrder: 'stroke' as const, strokeLinejoin: 'round' as const }

  return (
    <svg className={`plan ${className ?? ''}`} viewBox={vb} preserveAspectRatio="xMidYMid meet" role="img" aria-label={`Floor plan of ${space.name}`}>
      <rect x={-m} y={-m} width={W + 2 * m} height={D + 2 * m} fill={P.halo} />
      <rect x={0} y={0} width={W} height={D} fill={C.bg} />

      {/* areas: solid soft fills */}
      {passage && <polygon points={pts(passage.poly)} fill={wcol} fillOpacity={FILL[view.walkway]} stroke={wcol} strokeOpacity={0.5} strokeWidth={1.5} vectorEffect="non-scaling-stroke" />}
      {entry && <polygon points={pts(entry.poly)} fill={ecol} fillOpacity={FILL[view.entrance]} stroke={ecol} strokeOpacity={0.45} strokeWidth={1.5} vectorEffect="non-scaling-stroke" />}
      {queues.map((q, i) => (
        <polygon key={q.id} points={pts(q.poly)} fill={C.amber} fillOpacity={i < Math.max(1, view.lanesOpen) ? 0.1 : 0.04} stroke={C.amber} strokeOpacity={i < Math.max(1, view.lanesOpen) ? 0.4 : 0.18} strokeWidth={1.5} vectorEffect="non-scaling-stroke" />
      ))}

      {heat && (
        <g shapeRendering="crispEdges">
          {heatCells.map((c) => (
            <rect key={`${c.x}-${c.y}`} x={c.x} y={c.y} width={heat.cell_m} height={heat.cell_m} fill={c.los < 'C' ? C.link : c.los < 'E' ? C.amber : C.red} opacity={c.los < 'C' ? 0.25 : 0.55} />
          ))}
        </g>
      )}

      {/* fixtures: no names except one small "Shelves" */}
      {space.fixtures.map((f) => {
        if (f.kind === 'barrier') {
          return (
            <g key={f.id}>
              <polyline points={pts(f.poly)} fill="none" stroke={C.sub} strokeOpacity={0.7} strokeWidth={0.06} />
              {f.poly.map((p, i) => (
                <circle key={i} cx={p[0]} cy={p[1]} r={0.1} fill={C.sub} />
              ))}
            </g>
          )
        }
        const on = f.kind === 'counter' && counterOn(f.id)
        return (
          <polygon
            key={f.id}
            points={pts(f.poly)}
            rx={0.1}
            fill={f.kind === 'counter' ? (on ? P.counterOn : P.counterOff) : C.fix}
            stroke={f.kind === 'counter' ? (on ? C.link : C.dim) : C.fixL}
            strokeWidth={f.kind === 'counter' ? 0.09 : 0.05}
          />
        )
      })}
      {(() => {
        const sh = space.fixtures.filter((f) => f.kind === 'shelf')
        if (sh.length === 0) return null
        const b = bbox(sh[0].poly)
        return (
          <text x={(b.x0 + b.x1) / 2} y={(b.y0 + b.y1) / 2 + 0.14} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={0.36} fill={C.dim}>
            Shelves
          </text>
        )
      })()}

      {/* walls and openings */}
      <g strokeLinecap="square">
        {space.walls.map((w, i) => (
          <line key={i} x1={w.a[0]} y1={w.a[1]} x2={w.b[0]} y2={w.b[1]} stroke={C.wall} strokeWidth={Math.max(w.thickness_m, 0.15)} />
        ))}
        {space.openings.map((o, i) => (
          <line key={`o${i}`} x1={o.a[0]} y1={o.a[1]} x2={o.b[0]} y2={o.b[1]} stroke={P.halo} strokeWidth={0.34} strokeLinecap="butt" />
        ))}
      </g>

      {/* spill bracket */}
      {layout.br && (
        <g stroke={C.red} strokeWidth={0.1} fill="none" strokeLinecap="round" strokeLinejoin="round">
          <path d={`M${layout.br.x0},${layout.br.y0} L${layout.br.x0},${layout.br.y1} L${layout.br.x1},${layout.br.y1} L${layout.br.x1},${layout.br.y0}`} />
          {layout.spillLbl && <path d={`M${(layout.br.x0 + layout.br.x1) / 2},${layout.br.y1 + 0.05} L${(layout.br.x0 + layout.br.x1) / 2},${layout.br.y1 + 0.2}`} />}
        </g>
      )}

      {/* people */}
      <g>
        {view.dots.map((d, i) => {
          const ring = d.k === 'waiting' && passage && pointInPoly([d.x, d.y], passage.poly)
          return (
            <g key={d.id ?? `i${i}`} style={view.smooth ? { transform: `translate(${d.x}px, ${d.y}px)`, transition: 'transform 280ms linear' } : undefined} transform={view.smooth ? undefined : `translate(${d.x} ${d.y})`}>
              {d.k === 'staff' ? <rect x={-0.26} y={-0.26} width={0.52} height={0.52} rx={0.1} fill={DOT_COLOR.staff} stroke={C.bg} strokeWidth={0.05} /> : <circle r={0.3} fill={DOT_COLOR[d.k]} stroke={d.serving ? C.blue : C.bg} strokeWidth={d.serving ? 0.1 : 0.05} />}
              {ring && <circle r={0.46} fill="none" stroke={C.red} strokeWidth={0.1} />}
            </g>
          )
        })}
      </g>

      {/* task pins and team markers (W1 team) */}
      {(view.pins ?? []).map((p, i) => (
        <g key={`pin${i}`} transform={`translate(${p.x} ${p.y})`}>
          <circle r={0.95} fill={C.link} fillOpacity={0.18} stroke={C.link} strokeWidth={0.07} strokeDasharray={p.state === 'sent' ? '0.2 0.15' : undefined} />
          <circle r={0.28} fill={C.link} />
          {p.label && (
            <text y={-1.15} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={0.42} fontWeight={600} fill={C.ink} {...halo}>
              {p.state === 'sent' ? `${p.label} · waiting` : `${p.label} · on it`}
            </text>
          )}
        </g>
      ))}
      {(view.team ?? []).map((t) => {
        const col = t.status === 'free' ? C.green : t.status === 'on_task' ? C.link : C.sub
        return (
          <g key={`tm${t.id}`} transform={`translate(${t.x} ${t.y})`} opacity={t.status === 'offline' ? 0.55 : 1}>
            <circle r={0.62} fill={C.bg} stroke={col} strokeWidth={0.13} strokeDasharray={t.status === 'offline' ? '0.2 0.15' : undefined} />
            <text y={0.2} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={0.55} fontWeight={700} fill={C.ink}>
              {t.name.trim().charAt(0).toUpperCase()}
            </text>
          </g>
        )
      })}

      {barrier && <BarrierGate2D b={barrier} tag={barTag} />}
      {network && <NetworkLayer2D space={space} m={network} />}

      {/* labels, one each; the Labels switch under the floor hides them */}
      {labelsOn && layout.areas.map((a) => (
        <text key={a.text} x={a.x} y={a.y} textAnchor={a.anchor} fontFamily="Inter, sans-serif" fontSize={a.fs} fontWeight={500} fill={a.fill} {...halo}>
          {a.text}
        </text>
      ))}
      {labelsOn && layout.tillBadges.map((t) => {
        const w = t.box.x1 - t.box.x0 + 0.3
        return (
          <g key={t.text}>
            <rect x={(t.box.x0 + t.box.x1) / 2 - w / 2} y={t.box.y0 - 0.1} width={w} height={t.box.y1 - t.box.y0 + 0.2} rx={0.2} fill={t.open ? C.blue : P.counterOff} stroke={t.open ? C.link : C.dim} strokeWidth={0.05} />
            <text x={(t.box.x0 + t.box.x1) / 2} y={t.y} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={t.fs} fontWeight={600} fill={t.open ? '#ffffff' : t.fill}>
              {t.text}
            </text>
          </g>
        )
      })}
      {labelsOn && layout.spillLbl && (
        <text x={layout.spillLbl.x} y={layout.spillLbl.y} textAnchor={layout.spillLbl.anchor} fontFamily="Inter, sans-serif" fontSize={layout.spillLbl.fs} fontWeight={600} fill={C.red} {...halo}>
          {layout.spillLbl.text}
        </text>
      )}
      {view.preview && view.preview.length > 1 && (
        <g className="line-preview" pointerEvents="none">
          <polyline points={view.preview.map((q) => q.join(',')).join(' ')} fill="none" stroke="#7ED79B" strokeOpacity={0.3} strokeWidth={0.7} strokeLinecap="round" strokeLinejoin="round" />
          <polyline points={view.preview.map((q) => q.join(',')).join(' ')} fill="none" stroke="#7ED79B" strokeOpacity={0.9} strokeWidth={0.06} strokeDasharray="0.25 0.2" strokeLinecap="round" strokeLinejoin="round" />
          <text x={view.preview[view.preview.length - 1][0]} y={view.preview[view.preview.length - 1][1] - 0.55} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={0.42} fontWeight={600} fill="#7ED79B" {...halo}>
            line waits here
          </text>
        </g>
      )}
    </svg>
  )
}
