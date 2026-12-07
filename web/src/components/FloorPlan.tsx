import { useMemo } from 'react'
import type { Frame, Los, Pt, Space } from '../api/types'
import { TONE_COLOR, bbox, f2, losOf, losTone, pointInPoly } from '../util'

export interface Layers {
  zones: boolean
  people: boolean
  heat: boolean
  cameras: boolean
}

const C = {
  wall: '#C9C9C2',
  ink: '#F3F3EE',
  sub: '#A6A69E',
  dim: '#6E6E67',
  fix: '#2A2A27',
  fixL: '#8E8E87',
  link: '#7FA2FF',
  blue: '#0000F2',
  red: '#FF6B5E',
  amber: '#EDB045',
  green: '#7ED79B',
  bg: '#171715',
}

const PERSON_COLOR = { shopper: C.ink, passer: C.link, staff: C.green, group: C.amber } as const

const HEAT: Record<Los, { c: string; o: number }> = {
  A: { c: '#7FA2FF', o: 0.1 },
  B: { c: '#7FA2FF', o: 0.3 },
  C: { c: '#EDB045', o: 0.3 },
  D: { c: '#EDB045', o: 0.6 },
  E: { c: '#FF6B5E', o: 0.6 },
  F: { c: '#FF6B5E', o: 0.85 },
}

const pts = (p: Pt[]) => p.map(([x, y]) => `${x},${y}`).join(' ')

function zoneStyle(kind: string) {
  if (kind === 'queue') return { stroke: C.amber, fill: 'rgba(237,176,69,.10)' }
  if (kind === 'service') return { stroke: C.link, fill: 'rgba(0,0,242,.12)' }
  return { stroke: C.link, fill: 'rgba(127,162,255,.08)' }
}

function Badge({ x, y, text, tone }: { x: number; y: number; text: string; tone: 'neutral' | 'amber' | 'red' | 'green' }) {
  const w = text.length * 0.27 + 0.9
  const col = TONE_COLOR[tone]
  return (
    <g>
      <rect x={x - w / 2} y={y - 0.36} width={w} height={0.72} rx={0.16} fill="#0B0B3A" stroke={col} strokeWidth={0.05} />
      <text x={x} y={y + 0.14} textAnchor="middle" fontFamily="IBM Plex Mono" fontSize={0.4} fontWeight={500} fill={C.ink}>
        {text}
      </text>
    </g>
  )
}

export function FloorPlan({ space, frame, layers }: { space: Space; frame: Frame | null; layers: Layers }) {
  const W = space.width_m
  const D = space.depth_m
  const mx = 5.2
  const vb = `${-mx} -1.8 ${W + 2 * mx} ${D + 5.8}`

  const passage = space.zones.find((z) => z.kind === 'passage')
  const entry = space.zones.find((z) => z.kind === 'entry')

  // zone labels outside the plan with leader lines, nudged apart per side
  const labels = useMemo(() => {
    const items = space.zones.map((z) => {
      const b = bbox(z.poly)
      const cx = (b.x0 + b.x1) / 2
      const cy = (b.y0 + b.y1) / 2
      return { z, b, cx, cy, left: cx < W / 2, ly: cy }
    })
    for (const side of [true, false]) {
      const g = items.filter((i) => i.left === side).sort((a, b) => a.cy - b.cy)
      for (let i = 1; i < g.length; i++) if (g[i].ly - g[i - 1].ly < 1) g[i].ly = g[i - 1].ly + 1
    }
    return items
  }, [space, W])

  const lanes = space.service_points.flatMap((sp) => sp.lanes.map((l) => ({ ...l, sp: sp.label })))
  const open = frame?.lanes_open ?? 0

  const spill = useMemo(() => {
    if (!frame || !passage) return []
    return frame.people.filter((p) => p.state === 'queuing' && pointInPoly([p.x, p.y], passage.poly))
  }, [frame, passage])

  const heat = frame?.heat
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

  const pb = passage ? bbox(passage.poly) : null
  const eb = entry ? bbox(entry.poly) : null
  const passX = frame && pb ? Math.min(Math.max(frame.passage.worst_x ?? (pb.x0 + pb.x1) / 2, pb.x0 + 2.4), pb.x1 - 2.4) : 0
  const entX = eb ? (eb.x0 + eb.x1) / 2 + 1.6 : 0

  return (
    <svg className="plan" viewBox={vb} preserveAspectRatio="xMidYMid meet" role="img" aria-label={`Floor plan of ${space.name}`}>
      <defs>
        <pattern id="hatch" width={0.22} height={0.22} patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
          <line x1="0" y1="0" x2="0" y2="0.22" stroke={C.red} strokeWidth={0.05} />
        </pattern>
        <pattern id="dots" width={1} height={1} patternUnits="userSpaceOnUse">
          <circle cx={0.5} cy={0.5} r={0.025} fill="rgba(127,162,255,.18)" />
        </pattern>
        {passage && (
          <clipPath id="passClip">
            <polygon points={pts(passage.poly)} />
          </clipPath>
        )}
      </defs>
      <rect x={-mx} y={-1.8} width={W + 2 * mx} height={D + 5.8} fill="url(#dots)" />
      <rect x={0} y={0} width={W} height={D} fill={C.bg} />

      {/* heat layer */}
      {layers.heat && (
        <g shapeRendering="crispEdges">
          {heatCells.map((c) => (
            <rect key={`${c.x}-${c.y}`} x={c.x} y={c.y} width={heat!.cell_m} height={heat!.cell_m} fill={HEAT[c.los].c} opacity={HEAT[c.los].o} />
          ))}
        </g>
      )}

      {/* zones */}
      {layers.zones &&
        space.zones.map((z) => {
          const s = zoneStyle(z.kind)
          return <polygon key={z.id} points={pts(z.poly)} fill={s.fill} stroke={s.stroke} strokeWidth={1.4} strokeDasharray="6 4" vectorEffect="non-scaling-stroke" />
        })}

      {/* fixtures */}
      {space.fixtures.map((f) => {
        if (f.kind === 'barrier') {
          return (
            <g key={f.id}>
              <polyline points={pts(f.poly)} fill="none" stroke={C.sub} strokeWidth={0.06} />
              {f.poly.map((p, i) => (
                <circle key={i} cx={p[0]} cy={p[1]} r={0.1} fill={C.sub} />
              ))}
            </g>
          )
        }
        const b = bbox(f.poly)
        return (
          <g key={f.id}>
            <polygon points={pts(f.poly)} fill={C.fix} stroke={C.fixL} strokeWidth={0.05} />
            <text x={(b.x0 + b.x1) / 2} y={(b.y0 + b.y1) / 2 + 0.13} textAnchor="middle" fontFamily="IBM Plex Mono" fontSize={0.34} fill={C.sub}>
              {f.label}
            </text>
          </g>
        )
      })}

      {/* service lanes */}
      {lanes.map((l, i) => {
        const on = i < open
        return (
          <g key={l.id}>
            <rect x={l.pos[0] - 0.5} y={l.pos[1] - 0.35} width={1} height={0.7} rx={0.12} fill={on ? C.blue : '#2A2A27'} stroke={on ? C.link : C.dim} strokeWidth={0.05} />
            <text x={l.pos[0]} y={l.pos[1] + 0.12} textAnchor="middle" fontFamily="IBM Plex Mono" fontSize={0.32} fill={on ? C.ink : C.dim}>
              {on ? 'OPEN' : 'CLOSED'}
            </text>
            <text x={l.pos[0]} y={l.pos[1] - 0.55} textAnchor="middle" fontFamily="IBM Plex Mono" fontSize={0.32} fill={C.sub}>
              {l.sp} · {l.id}
            </text>
          </g>
        )
      })}

      {/* walls and openings */}
      <g strokeLinecap="square">
        {space.walls.map((w, i) => (
          <line key={i} x1={w.a[0]} y1={w.a[1]} x2={w.b[0]} y2={w.b[1]} stroke={C.wall} strokeWidth={Math.max(w.thickness_m, 0.15)} />
        ))}
        {space.openings.map((o, i) => {
          const dx = o.b[0] - o.a[0]
          const dy = o.b[1] - o.a[1]
          const len = Math.hypot(dx, dy) || 1
          const nx = -dy / len
          const ny = dx / len
          if (o.kind === 'door') {
            return (
              <g key={i}>
                <line x1={o.a[0]} y1={o.a[1]} x2={o.b[0]} y2={o.b[1]} stroke="#141412" strokeWidth={0.34} strokeLinecap="butt" />
                <line x1={o.a[0]} y1={o.a[1]} x2={o.a[0] + nx * len} y2={o.a[1] + ny * len} stroke={C.link} strokeWidth={0.04} strokeLinecap="butt" />
              </g>
            )
          }
          return (
            <g key={i} strokeLinecap="butt">
              <line x1={o.a[0]} y1={o.a[1]} x2={o.b[0]} y2={o.b[1]} stroke="#141412" strokeWidth={0.3} />
              {[-0.1, 0, 0.1].map((k) => (
                <line key={k} x1={o.a[0] + nx * k} y1={o.a[1] + ny * k} x2={o.b[0] + nx * k} y2={o.b[1] + ny * k} stroke={C.link} strokeWidth={0.035} />
              ))}
            </g>
          )
        })}
      </g>

      {/* cameras */}
      {layers.cameras &&
        space.cameras.map((c) => {
          const a0 = ((c.dir_deg - c.fov_deg / 2) * Math.PI) / 180
          const a1 = ((c.dir_deg + c.fov_deg / 2) * Math.PI) / 180
          const [x, y] = c.pos
          const p0: Pt = [x + Math.cos(a0) * c.range_m, y + Math.sin(a0) * c.range_m]
          const p1: Pt = [x + Math.cos(a1) * c.range_m, y + Math.sin(a1) * c.range_m]
          return (
            <g key={c.id}>
              <path d={`M${x},${y} L${p0[0]},${p0[1]} A${c.range_m},${c.range_m} 0 0 1 ${p1[0]},${p1[1]} Z`} fill="rgba(127,162,255,.08)" stroke={C.link} strokeWidth={0.04} strokeDasharray="0.2 0.15" />
              <circle cx={x} cy={y} r={0.2} fill={C.link} />
              <text x={x + 0.3} y={y - 0.25} fontFamily="IBM Plex Mono" fontSize={0.32} fill={C.link}>
                {c.id}
              </text>
            </g>
          )
        })}

      {/* queue overlap inside the passage */}
      {layers.people && spill.length > 0 && passage && (
        <g clipPath="url(#passClip)">
          {spill.map((p) => (
            <circle key={p.id} cx={p.x} cy={p.y} r={0.85} fill="url(#hatch)" stroke={C.red} strokeWidth={0.04} strokeDasharray="0.15 0.1" />
          ))}
        </g>
      )}

      {/* people */}
      {layers.people && frame && (
        <g>
          {frame.people.map((p) => (
            <g key={p.id} style={{ transform: `translate(${p.x}px, ${p.y}px)`, transition: 'transform 280ms linear' }}>
              <circle r={0.24} fill={PERSON_COLOR[p.kind]} stroke={p.state === 'serving' ? C.blue : '#141412'} strokeWidth={p.state === 'serving' ? 0.09 : 0.04} />
              {p.state === 'queuing' && <circle r={0.34} fill="none" stroke={PERSON_COLOR[p.kind]} strokeWidth={0.03} opacity={0.4} />}
            </g>
          ))}
        </g>
      )}

      {/* zone labels outside with leaders */}
      {layers.zones &&
        labels.map(({ z, b, cx, cy, left, ly }) => {
          const lx = left ? -0.7 : W + 0.7
          const tx = Math.min(Math.max(lx, b.x0), b.x1)
          const ty = Math.min(Math.max(ly, b.y0), b.y1)
          const col = z.kind === 'queue' ? C.amber : C.link
          void cx
          void cy
          return (
            <g key={z.id}>
              <polyline points={`${left ? -0.55 : W + 0.55},${ly} ${tx},${ty}`} fill="none" stroke={col} strokeWidth={1} vectorEffect="non-scaling-stroke" opacity={0.8} />
              <circle cx={tx} cy={ty} r={0.08} fill={col} />
              <text x={lx} y={ly + 0.14} textAnchor={left ? 'end' : 'start'} fontFamily="IBM Plex Mono" fontSize={0.4} fontWeight={500} fill={col}>
                {z.label}
              </text>
            </g>
          )
        })}

      {/* LOS badges */}
      {frame && pb && (
        <g>
          <polyline points={`${passX},${(pb.y0 + pb.y1) / 2} ${passX},${D + 1.1}`} fill="none" stroke={TONE_COLOR[losTone(frame.passage.los)]} strokeWidth={1} vectorEffect="non-scaling-stroke" />
          <Badge x={passX} y={D + 1.1} text={`LOS ${frame.passage.los} · ${f2(frame.passage.density)} p/m²`} tone={losTone(frame.passage.los)} />
          {spill.length > 0 && (
            <text x={passX} y={D + 2.0} textAnchor="middle" fontFamily="IBM Plex Mono" fontSize={0.34} fill={C.red}>
              {spill.length} queuing in passage
            </text>
          )}
        </g>
      )}
      {frame && eb && (
        <g>
          <polyline points={`${(eb.x0 + eb.x1) / 2},${eb.y1} ${entX},${D + 2.7}`} fill="none" stroke={C.dim} strokeWidth={1} vectorEffect="non-scaling-stroke" />
          <Badge x={entX} y={D + 2.7} text={`Entrance LOS ${frame.entrance.los} · ${f2(frame.entrance.density)} p/m²`} tone={losTone(frame.entrance.los)} />
        </g>
      )}

      {/* scale bar */}
      <g>
        <line x1={W - 5} y1={D + 2.7} x2={W} y2={D + 2.7} stroke={C.sub} strokeWidth={0.06} />
        {[0, 1, 2, 3, 4, 5].map((i) => (
          <line key={i} x1={W - 5 + i} y1={D + 2.55} x2={W - 5 + i} y2={D + 2.85} stroke={C.sub} strokeWidth={0.04} />
        ))}
        <text x={W - 2.5} y={D + 3.3} textAnchor="middle" fontFamily="IBM Plex Mono" fontSize={0.34} fill={C.sub}>
          5 m
        </text>
      </g>
    </svg>
  )
}

export function Legend() {
  return (
    <div className="legend">
      <span><i style={{ background: C.ink }} />Shopper</span>
      <span><i style={{ background: C.link }} />Passer</span>
      <span><i style={{ background: C.green }} />Staff</span>
      <span><i style={{ background: C.amber }} />Group</span>
      <span className="sep" />
      <span className="heat">
        Heat p/m²
        {(['A', 'B', 'C', 'D', 'E', 'F'] as Los[]).map((l) => (
          <b key={l} style={{ background: HEAT[l].c, opacity: Math.max(HEAT[l].o, 0.35) }}>{l}</b>
        ))}
      </span>
    </div>
  )
}
