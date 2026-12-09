import type { Place, Space } from '../../api/types'
import { useTheme } from '../../theme'

const pts = (p: [number, number][]) => p.map(([x, y]) => `${x},${y}`).join(' ')

/** A small top-down drawing of the floor with a pin (where to go) and the person's own spot. Metres. */
export function MiniMap({ space, pin, me, label }: { space: Space; pin?: { x: number; y: number; label?: string } | null; me?: Place | null; label?: string }) {
  const { palette: P } = useTheme()
  const W = space.width_m
  const D = space.depth_m
  const m = 0.8
  const r = Math.max(W, D) / 28 // marker size scales with the floor
  const passage = space.zones.find((z) => z.kind === 'passage')
  const entry = space.zones.find((z) => z.kind === 'entry')
  const text = pin?.label ?? label
  return (
    <svg className="minimap" viewBox={`${-m} ${-m} ${W + 2 * m} ${D + 2 * m}`} preserveAspectRatio="xMidYMid meet" role="img" aria-label={text ? `Map: go to ${text}` : 'Map of the floor'}>
      <rect x={0} y={0} width={W} height={D} fill={P.planBg} />
      {passage && <polygon points={pts(passage.poly)} fill={P.link} fillOpacity={0.1} stroke={P.link} strokeOpacity={0.35} strokeWidth={r * 0.12} strokeDasharray={`${r * 0.5} ${r * 0.3}`} />}
      {entry && <polygon points={pts(entry.poly)} fill={P.link} fillOpacity={0.06} stroke={P.link} strokeOpacity={0.25} strokeWidth={r * 0.1} />}
      {space.fixtures.map((f) => (
        <polygon key={f.id} points={pts(f.poly)} fill={f.kind === 'counter' ? P.counterOn : P.fix} stroke={f.kind === 'counter' ? P.link : P.fixL} strokeWidth={r * 0.08} />
      ))}
      {space.walls.map((w, i) => (
        <line key={i} x1={w.a[0]} y1={w.a[1]} x2={w.b[0]} y2={w.b[1]} stroke={P.wall} strokeWidth={Math.max(w.thickness_m, r * 0.3)} strokeLinecap="square" />
      ))}
      {space.openings.map((o, i) => (
        <line key={`o${i}`} x1={o.a[0]} y1={o.a[1]} x2={o.b[0]} y2={o.b[1]} stroke={P.halo} strokeWidth={r * 0.7} />
      ))}
      {me && (
        <g transform={`translate(${me.x} ${me.y})`}>
          <circle r={r * 0.9} fill={P.ink} stroke={P.halo} strokeWidth={r * 0.2} />
          <text y={r * 2.4} textAnchor="middle" fontSize={r * 1.25} fontFamily="Inter, sans-serif" fontWeight={600} fill={P.ink} stroke={P.halo} strokeWidth={r * 0.3} paintOrder="stroke">
            You
          </text>
        </g>
      )}
      {pin && (
        <g transform={`translate(${pin.x} ${pin.y})`}>
          <circle r={r * 2.1} fill={P.link} fillOpacity={0.2}>
            <animate attributeName="r" values={`${r * 1.4};${r * 2.6};${r * 1.4}`} dur="2s" repeatCount="indefinite" />
          </circle>
          <path d={`M0 ${r * 0.4} C ${-r * 1.6} ${-r * 1.4} ${-r * 1.1} ${-r * 3.3} 0 ${-r * 3.3} C ${r * 1.1} ${-r * 3.3} ${r * 1.6} ${-r * 1.4} 0 ${r * 0.4} Z`} fill={P.link} stroke={P.halo} strokeWidth={r * 0.2} />
          <circle cy={-r * 1.9} r={r * 0.55} fill={P.halo} />
        </g>
      )}
    </svg>
  )
}
