// The Network layer on the flat plan: an SVG group in plan metres, drawn inside FloorPlan's <svg>.
import type { Pt, Space } from '../../api/types'
import { useTheme } from '../../theme'
import { along, pieces } from './netGeometry'
import { toneColour, type NetDevice, type NetModel } from './netModel'
import { selectDevice, useSelected, usePulse } from './netStore'

const halo = (c: string) => ({ stroke: c, strokeWidth: 0.14, paintOrder: 'stroke' as const, strokeLinejoin: 'round' as const })
const OTHER_GLYPH: Record<string, string> = { switch_poe: 'PoE', ap_wifi: 'Wi', kiosk: 'K', phone_dock: 'P' }

export function NetworkLayer2D({ space, m }: { space: Space; m: NetModel | null }) {
  const { palette: P } = useTheme()
  const sel = useSelected()
  const pulse = usePulse()
  if (!m) return null
  const col = (t: Parameters<typeof toneColour>[0]) => toneColour(t, P)
  const W = space.width_m
  const { hub, router } = m
  const pp = along(m.pulsePath, pulse)
  const upCol = col(m.uplinkTone)
  const sv = m.serverAt
  // which way the uplink label runs from the arrow
  const vertical = sv[1] < 0 || sv[1] > space.depth_m
  const toRight = sv[0] + 7.5 < W
  const labelAt: Pt = vertical ? [sv[0] + (toRight ? 0.45 : -0.45), sv[1] < 0 ? 0.42 : sv[1] - 0.9] : [sv[0] < 0 ? 0.3 : sv[0] - 0.3, sv[1]]
  const anchor = vertical ? (toRight ? 'start' : 'end') : sv[0] < 0 ? 'start' : 'end'

  const hit = (d: NetDevice, r = 0.8, at: Pt = d.pos) => (
    <circle
      data-net-hit
      cx={at[0]}
      cy={at[1]}
      r={r}
      fill="transparent"
      style={{ cursor: 'pointer' }}
      role="button"
      aria-label={d.label}
      onClick={() => selectDevice(d.id)}
      onPointerEnter={(e) => e.pointerType === 'mouse' && selectDevice(d.id)}
    />
  )
  const ring = (d: NetDevice, at: Pt = d.pos) => sel === d.id && <circle cx={at[0]} cy={at[1]} r={0.72} fill="none" stroke={P.ink} strokeWidth={0.06} strokeDasharray="0.14 0.1" />
  const text = (x: number, y: number, s: string, a: 'start' | 'middle' | 'end', fill: string) => (
    <text x={x} y={y} textAnchor={a} fontFamily="Inter, sans-serif" fontSize={0.34} fontWeight={600} fill={fill} {...halo(P.halo)}>
      {s}
    </text>
  )
  const phoneAt = (d: NetDevice): Pt => [d.pos[0] + 0.85, d.pos[1] - 0.85]
  const nearBack = hub.pos[1] < space.depth_m / 2
  const below = nearBack ? 0.98 : -0.55
  const sug = m.suggested ? ' · suggested position' : ''

  return (
    <g className="net-layer" aria-label="Network layer">
      {/* camera fields of view */}
      {m.cams.map((c) => (
        <polygon key={`w${c.dev.id}`} points={c.wedge.map((q) => q.join(',')).join(' ')} fill={col(c.dev.tone)} fillOpacity={0.06} stroke={col(c.dev.tone)} strokeOpacity={0.35} strokeWidth={1} strokeDasharray="4 4" vectorEffect="non-scaling-stroke" pointerEvents="none" />
      ))}

      {/* links: Ethernet solid grey, 5G / Wi-Fi dotted */}
      <g pointerEvents="none" strokeLinecap="round">
        {m.links.map((l, i) =>
          l.kind === 'eth' ? (
            <line key={`k${i}`} x1={l.a[0]} y1={l.a[1]} x2={l.b[0]} y2={l.b[1]} stroke={l.tone === 'ok' ? P.sub : col(l.tone)} strokeWidth={0.07} opacity={0.9} />
          ) : (
            pieces(l.a, l.b, 0.02, 0.2).map((s, j) => <line key={`k${i}-${j}`} x1={s[0][0]} y1={s[0][1]} x2={s[1][0] + 0.01} y2={s[1][1]} strokeWidth={0.1} stroke={l.kind === 'wifi' ? col(l.tone === 'ok' ? 'idle' : l.tone) : P.link} opacity={0.85} />)
          ),
        )}
      </g>

      {/* uplinks: active (solid for wired, dashed for 5G) and the idle 5G backup in grey */}
      <g pointerEvents="none" fill="none" strokeLinecap="round">
        {m.routes.map((r, i) => {
          const c = col(r.tone)
          const end = r.path[r.path.length - 1]
          const prev = r.path[r.path.length - 2]
          const ang = (Math.atan2(end[1] - prev[1], end[0] - prev[0]) * 180) / Math.PI
          return (
            <g key={`r${i}`} stroke={c}>
              {r.path.slice(1).map((q, j) => (
                <line key={j} x1={r.path[j][0]} y1={r.path[j][1]} x2={q[0]} y2={q[1]} strokeWidth={0.07} strokeDasharray={r.style === 'dashed' ? '0.3 0.2' : undefined} opacity={r.backup ? 0.8 : 1} />
              ))}
              <path transform={`translate(${end[0]} ${end[1]}) rotate(${ang})`} d="M0.28,0 L-0.12,-0.22 L-0.12,0.22 Z" fill={c} stroke="none" />
            </g>
          )
        })}
        <circle cx={pp[0]} cy={pp[1]} r={0.16} fill={upCol} stroke="none" />
      </g>

      {/* cameras: ceiling / wall mounted, head points along its direction */}
      {m.cams.map((c) => {
        const k = col(c.dev.tone)
        return (
          <g key={c.dev.id} transform={`translate(${c.dev.pos[0]} ${c.dev.pos[1]})`}>
            {ring(c.dev, [0, 0])}
            <circle r={0.2} fill={P.halo} stroke={k} strokeWidth={0.07} />
            <g transform={`rotate(${c.dir_deg})`}>
              <rect x={0.05} y={-0.17} width={0.5} height={0.34} rx={0.07} fill={P.halo} stroke={k} strokeWidth={0.07} />
              <path d="M0.55,-0.1 L0.8,-0.2 L0.8,0.2 L0.55,0.1 Z" fill={k} opacity={0.85} />
            </g>
            {hit(c.dev, 0.9, [0, 0])}
          </g>
        )
      })}
      {m.cams.map((c) => {
        const left = c.dev.pos[0] > W / 2
        const dn = c.dev.pos[1] < space.depth_m / 2
        return <g key={`l${c.dev.id}`}>{text(c.dev.pos[0] + (left ? -0.5 : 0.5), c.dev.pos[1] + (dn ? 0.95 : -0.65), c.dev.label, left ? 'end' : 'start', col(c.dev.tone))}</g>
      })}

      {/* edge box */}
      <g transform={`translate(${hub.pos[0]} ${hub.pos[1]})`}>
        {ring(hub, [0, 0])}
        <rect x={-0.42} y={-0.26} width={0.84} height={0.52} rx={0.08} fill={P.halo} stroke={P.link} strokeWidth={0.07} />
        <line x1={-0.25} y1={0} x2={0.25} y2={0} stroke={P.link} strokeWidth={0.05} strokeDasharray="0.08 0.08" />
        {hit(hub, 0.8, [0, 0])}
      </g>
      {text(hub.pos[0] + 0.45, hub.pos[1] + below, hub.label + sug, 'end', P.ink)}

      {/* 5G router (only when there is one) */}
      {router && (
        <>
          <g transform={`translate(${router.pos[0]} ${router.pos[1]})`}>
            {ring(router, [0, 0])}
            <rect x={-0.32} y={-0.16} width={0.64} height={0.32} rx={0.07} fill={P.halo} stroke={col(router.tone)} strokeWidth={0.07} />
            <path d="M-0.18,-0.16 L-0.18,-0.42 M0.18,-0.16 L0.18,-0.42" stroke={col(router.tone)} strokeWidth={0.06} strokeLinecap="round" />
            {hit(router, 0.8, [0, 0])}
          </g>
          {text(router.pos[0] - 0.45, router.pos[1] + below, router.label + sug, 'start', P.ink)}
        </>
      )}
      {text(labelAt[0], labelAt[1], m.uplinkLabel, anchor, upCol)}
      {text(labelAt[0], labelAt[1] + 0.4, m.uplink === 'wired+5g_backup' ? 'to Flowline server · 5G backup (grey)' : 'to Flowline server', anchor, P.sub)}

      {/* other devices from the floor's network data */}
      {m.others.map((o) => (
        <g key={o.id} transform={`translate(${o.pos[0]} ${o.pos[1]})`}>
          {ring(o, [0, 0])}
          <rect x={-0.3} y={-0.24} width={0.6} height={0.48} rx={0.08} fill={P.halo} stroke={col(o.tone)} strokeWidth={0.07} />
          <text y={0.1} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={0.26} fontWeight={700} fill={col(o.tone)}>
            {OTHER_GLYPH[o.sub ?? ''] ?? '•'}
          </text>
          {hit(o, 0.7, [0, 0])}
        </g>
      ))}
      {m.others.map((o) => (
        <g key={`ol${o.id}`}>{text(o.pos[0], o.pos[1] + 0.85, o.label, 'middle', P.sub)}</g>
      ))}

      {/* staff phones (on 5G) */}
      {m.phones.map((p) => {
        const [x, y] = phoneAt(p.dev)
        const k = col(p.dev.tone)
        return (
          <g key={p.dev.id} transform={`translate(${x} ${y})`}>
            {sel === p.dev.id && <circle r={0.6} fill="none" stroke={P.ink} strokeWidth={0.06} strokeDasharray="0.14 0.1" />}
            <rect x={-0.17} y={-0.28} width={0.34} height={0.56} rx={0.07} fill={P.halo} stroke={k} strokeWidth={0.07} />
            <line x1={-0.07} y1={0.18} x2={0.07} y2={0.18} stroke={k} strokeWidth={0.05} strokeLinecap="round" />
            <circle data-net-hit r={0.7} fill="transparent" style={{ cursor: 'pointer' }} role="button" aria-label={`Phone: ${p.dev.label}`} onClick={() => selectDevice(p.dev.id)} onPointerEnter={(e) => e.pointerType === 'mouse' && selectDevice(p.dev.id)} />
          </g>
        )
      })}
      {m.counter && (
        <g transform={`translate(${m.counter.pos[0]} ${m.counter.pos[1]})`}>
          {ring(m.counter, [0, 0])}
          <circle r={0.3} fill={P.halo} stroke={col(m.counter.tone)} strokeWidth={0.07} />
          <text y={0.1} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={0.3} fontWeight={700} fill={col(m.counter.tone)}>
            5G
          </text>
          {hit(m.counter, 0.8, [0, 0])}
        </g>
      )}
      {m.counter && text(m.counter.pos[0], m.counter.pos[1] + 1.55, 'on 5G (no wired network)', 'middle', P.link)}
    </g>
  )
}
