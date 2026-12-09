// The Network layer on the flat plan: an SVG group in plan metres, drawn inside FloorPlan's <svg>.
// Calm by default: small icons, a 2-5 character tag where it helps (router > edge > cameras; never two tags on top
// of each other), cables along the walls. The full name and status open on tap (NetworkOverlay).
import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { Pt, Space } from '../../api/types'
import { useTheme } from '../../theme'
import { along, pieces } from './netGeometry'
import { placeLabels, type Dot, type LabelReq, type Rect } from './netLabels'
import { toneColour, type NetDevice, type NetModel } from './netModel'
import { selectDevice, useSelected, usePulse } from './netStore'

const halo = (c: string) => ({ stroke: c, strokeWidth: 0.14, paintOrder: 'stroke' as const, strokeLinejoin: 'round' as const })
const OTHER_GLYPH: Record<string, string> = { switch_poe: 'PoE', ap_wifi: 'Wi', phone_dock: 'P' }
const phoneAt = (d: NetDevice): Pt => [d.pos[0] + 0.85, d.pos[1] - 0.85]

/** Screen pixels per plan metre of the SVG this group is drawn in (so text and icons stay readable on a phone), and
 * the plan-metre boxes of everything else that sits on the stage (the plan's own labels, view buttons, the badge)
 * which tags must keep clear of. Measured after every render of the layer and on resize. */
function useStage(ref: React.RefObject<SVGGElement | null>, redo: unknown): { ppm: number; blocks: Rect[] } {
  const [st, setSt] = useState<{ ppm: number; blocks: Rect[]; key: string }>({ ppm: 20, blocks: [], key: '' })
  useLayoutEffect(() => {
    const svg = ref.current?.ownerSVGElement
    if (!svg) return
    const read = () => {
      const ctm = svg.getScreenCTM()
      if (!ctm || ctm.a < 0.5) return
      const inv = ctm.inverse()
      const toM = (px: number, py: number) => {
        const p = svg.createSVGPoint()
        p.x = px
        p.y = py
        return p.matrixTransform(inv)
      }
      const blocks: Rect[] = []
      const add = (el: Element, pad: number) => {
        const r = el.getBoundingClientRect()
        if (r.width < 1 || r.height < 1) return
        const a = toM(r.left - pad, r.top - pad)
        const b = toM(r.right + pad, r.bottom + pad)
        blocks.push({ x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y })
      }
      svg.querySelectorAll('text').forEach((t) => {
        if (!t.closest('.net-layer')) add(t, 5)
      })
      const view = svg.closest('.stage-view') ?? svg.parentElement
      view?.querySelectorAll('.f3d-try, .f3d-ui, .net-badge, .net-card, .feedlabel, .assumed').forEach((e) => add(e, 3))
      const key = `${ctm.a.toFixed(1)}|${blocks.map((q) => `${q.x.toFixed(1)},${q.y.toFixed(1)},${q.w.toFixed(1)},${q.h.toFixed(1)}`).join(';')}`
      setSt((s) => (s.key === key ? s : { ppm: ctm.a, blocks, key }))
    }
    read()
    const ro = new ResizeObserver(read)
    ro.observe(svg)
    return () => ro.disconnect()
  }, [ref, redo])
  return st
}

export function NetworkLayer2D({ space, m }: { space: Space; m: NetModel | null }) {
  const { palette: P } = useTheme()
  const sel = useSelected()
  const pulse = usePulse()
  const ref = useRef<SVGGElement>(null)
  const { ppm, blocks } = useStage(ref, m)
  const W = space.width_m
  const D = space.depth_m
  const fs = Math.max(0.3, 10.5 / ppm) // tag text: about 10 px on screen
  const k = Math.max(1, 18 / (ppm * 0.9)) // icons: about 18 px at least

  const tags = useMemo(() => {
    if (!m) return { tag: new Map<string, Rect | null>(), up: null as Rect | null }
    const wOf = (s: string) => s.length * fs * 0.62 + fs * 0.9
    const h = fs * 1.5
    const dots: Dot[] = [
      ...m.cams.map((c) => ({ id: c.dev.id, x: c.dev.pos[0], y: c.dev.pos[1], r: 0.5 * k })),
      { id: m.hub.id, x: m.hub.pos[0], y: m.hub.pos[1], r: 0.5 * k },
      ...(m.router ? [{ id: m.router.id, x: m.router.pos[0], y: m.router.pos[1], r: 0.45 * k }] : []),
      ...m.others.map((o) => ({ id: o.id, x: o.pos[0], y: o.pos[1], r: 0.38 * k })),
      ...m.phones.map((p) => ({ id: p.dev.id, x: phoneAt(p.dev)[0], y: phoneAt(p.dev)[1], r: 0.34 * k })),
      ...(m.counter ? [{ id: m.counter.id, x: m.counter.pos[0], y: m.counter.pos[1], r: 0.4 * k }] : []),
    ]
    const reqs: LabelReq[] = m.devices
      .filter((d) => d.tag)
      .map((d) => {
        const at = dots.find((x) => x.id === d.id) ?? { x: d.pos[0], y: d.pos[1], r: 0.4 * k }
        return { id: d.id, prio: d.prio, w: wOf(d.tag ?? ''), h, cx: at.x, cy: at.y, r: at.r }
      })
    // the uplink label: two lines at the back wall beside the arrow, highest priority, always inside the plan
    const l2 = 'to Flowline (simulated)'
    const upW = Math.max(m.uplinkShort.length, l2.length) * fs * 0.6 + fs
    const upH = fs * 2.5
    const cx = Math.min(W - 0.3, Math.max(0.3, m.serverAt[0]))
    reqs.push({ id: '__uplink', prio: -1, w: upW, h: upH, cx, cy: 0.35, r: 0.1, scan: true })
    const bounds: Rect = { x: -0.6, y: -0.6, w: W + 1.2, h: D + 1.2 }
    const placed = placeLabels(reqs, dots, blocks, bounds, fs * 0.25)
    const up = placed.get('__uplink') ?? null // no free spot: the label is left out (the top bar and the badge card carry the same words)
    placed.delete('__uplink')
    return { tag: placed, up }
  }, [m, fs, k, W, D, blocks])

  if (!m) return null
  const col = (t: Parameters<typeof toneColour>[0]) => toneColour(t, P)
  const { hub, router } = m
  const pp = along(m.pulsePath, pulse)
  const upCol = col(m.uplinkTone)
  const kk = Math.min(k, 1.6)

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
  const ring = (d: NetDevice) => sel === d.id && <circle r={0.72} fill="none" stroke={P.ink} strokeWidth={0.06} strokeDasharray="0.14 0.1" />
  const tagText = (d: NetDevice, fill: string) => {
    const r = tags.tag.get(d.id)
    if (!d.tag || !r) return null
    return (
      <text key={`t${d.id}`} x={r.x + r.w / 2} y={r.y + r.h * 0.74} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={fs} fontWeight={600} fill={fill} {...halo(P.halo)} pointerEvents="none">
        {d.tag}
      </text>
    )
  }
  const quiet = (d: NetDevice) => (d.tone === 'ok' || d.tone === 'idle' ? P.sub : col(d.tone))
  const up = tags.up

  return (
    <g ref={ref} className="net-layer" aria-label="Network layer">
      {/* camera fields of view */}
      {m.cams.map((c) => (
        <polygon key={`w${c.dev.id}`} points={c.wedge.map((q) => q.join(',')).join(' ')} fill={col(c.dev.tone)} fillOpacity={0.05} stroke={col(c.dev.tone)} strokeOpacity={0.3} strokeWidth={1} strokeDasharray="4 4" vectorEffect="non-scaling-stroke" pointerEvents="none" />
      ))}

      {/* links: Ethernet = thin faint orthogonal runs along the walls; 5G / Wi-Fi = dotted */}
      <g pointerEvents="none" strokeLinecap="round" strokeLinejoin="round" fill="none">
        {m.links.map((l, i) =>
          l.kind === 'eth' ? (
            <polyline key={`k${i}`} points={(l.path ?? [l.a, l.b]).map((q) => q.join(',')).join(' ')} stroke={l.tone === 'ok' ? P.sub : col(l.tone)} strokeWidth={1} vectorEffect="non-scaling-stroke" opacity={l.tone === 'ok' ? 0.4 : 0.8} />
          ) : (
            pieces(l.a, l.b, 0.02, 0.2).map((s, j) => <line key={`k${i}-${j}`} x1={s[0][0]} y1={s[0][1]} x2={s[1][0] + 0.01} y2={s[1][1]} strokeWidth={0.07} stroke={l.kind === 'wifi' ? col(l.tone === 'ok' ? 'idle' : l.tone) : P.link} opacity={0.5} />)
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
                <line key={j} x1={r.path[j][0]} y1={r.path[j][1]} x2={q[0]} y2={q[1]} strokeWidth={0.06} strokeDasharray={r.style === 'dashed' ? '0.3 0.2' : undefined} opacity={r.backup ? 0.7 : 0.9} />
              ))}
              <path transform={`translate(${end[0]} ${end[1]}) rotate(${ang}) scale(${kk})`} d="M0.28,0 L-0.12,-0.22 L-0.12,0.22 Z" fill={c} stroke="none" />
            </g>
          )
        })}
        <circle cx={pp[0]} cy={pp[1]} r={0.15 * kk} fill={upCol} stroke="none" />
      </g>

      {/* cameras: head points along its direction */}
      {m.cams.map((c) => {
        const c1 = col(c.dev.tone)
        return (
          <g key={c.dev.id} transform={`translate(${c.dev.pos[0]} ${c.dev.pos[1]}) scale(${k})`}>
            {ring(c.dev)}
            <circle r={0.2} fill={P.halo} stroke={c1} strokeWidth={0.07} />
            <g transform={`rotate(${c.dir_deg})`}>
              <rect x={0.05} y={-0.17} width={0.5} height={0.34} rx={0.07} fill={P.halo} stroke={c1} strokeWidth={0.07} />
              <path d="M0.55,-0.1 L0.8,-0.2 L0.8,0.2 L0.55,0.1 Z" fill={c1} opacity={0.85} />
            </g>
            {hit(c.dev, 0.9, [0, 0])}
          </g>
        )
      })}

      {/* edge box */}
      <g transform={`translate(${hub.pos[0]} ${hub.pos[1]}) scale(${k})`}>
        {ring(hub)}
        <rect x={-0.42} y={-0.26} width={0.84} height={0.52} rx={0.08} fill={P.halo} stroke={P.link} strokeWidth={0.07} />
        <line x1={-0.25} y1={0} x2={0.25} y2={0} stroke={P.link} strokeWidth={0.05} strokeDasharray="0.08 0.08" />
        {hit(hub, 0.8, [0, 0])}
      </g>

      {/* 5G router (only when there is one) */}
      {router && (
        <g transform={`translate(${router.pos[0]} ${router.pos[1]}) scale(${k})`}>
          {ring(router)}
          <rect x={-0.32} y={-0.16} width={0.64} height={0.32} rx={0.07} fill={P.halo} stroke={col(router.tone)} strokeWidth={0.07} />
          <path d="M-0.18,-0.16 L-0.18,-0.42 M0.18,-0.16 L0.18,-0.42" stroke={col(router.tone)} strokeWidth={0.06} strokeLinecap="round" />
          {hit(router, 0.8, [0, 0])}
        </g>
      )}

      {/* other devices from the floor's network data: a kiosk is a small modem dot, no text */}
      {m.others.map((o) =>
        o.sub === 'kiosk' ? (
          <g key={o.id} transform={`translate(${o.pos[0]} ${o.pos[1]}) scale(${k})`}>
            {ring(o)}
            <circle r={0.2} fill={P.halo} stroke={col(o.tone)} strokeWidth={0.07} />
            <circle r={0.07} fill={col(o.tone)} />
            {hit(o, 0.6, [0, 0])}
          </g>
        ) : (
          <g key={o.id} transform={`translate(${o.pos[0]} ${o.pos[1]}) scale(${k})`}>
            {ring(o)}
            <rect x={-0.3} y={-0.24} width={0.6} height={0.48} rx={0.08} fill={P.halo} stroke={col(o.tone)} strokeWidth={0.07} />
            <text y={0.1} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={0.26} fontWeight={700} fill={col(o.tone)}>
              {OTHER_GLYPH[o.sub ?? ''] ?? '•'}
            </text>
            {hit(o, 0.7, [0, 0])}
          </g>
        ),
      )}

      {/* staff phones (on 5G): an icon, no text */}
      {m.phones.map((p) => {
        const [x, y] = phoneAt(p.dev)
        const c1 = col(p.dev.tone)
        return (
          <g key={p.dev.id} transform={`translate(${x} ${y}) scale(${k})`}>
            {sel === p.dev.id && <circle r={0.6} fill="none" stroke={P.ink} strokeWidth={0.06} strokeDasharray="0.14 0.1" />}
            <rect x={-0.17} y={-0.28} width={0.34} height={0.56} rx={0.07} fill={P.halo} stroke={c1} strokeWidth={0.07} />
            <line x1={-0.07} y1={0.18} x2={0.07} y2={0.18} stroke={c1} strokeWidth={0.05} strokeLinecap="round" />
            <circle data-net-hit r={0.7} fill="transparent" style={{ cursor: 'pointer' }} role="button" aria-label={`Phone: ${p.dev.label}`} onClick={() => selectDevice(p.dev.id)} onPointerEnter={(e) => e.pointerType === 'mouse' && selectDevice(p.dev.id)} />
          </g>
        )
      })}
      {m.counter && (
        <g transform={`translate(${m.counter.pos[0]} ${m.counter.pos[1]}) scale(${k})`}>
          {ring(m.counter)}
          <circle r={0.3} fill={P.halo} stroke={col(m.counter.tone)} strokeWidth={0.07} />
          <text y={0.1} textAnchor="middle" fontFamily="Inter, sans-serif" fontSize={0.3} fontWeight={700} fill={col(m.counter.tone)}>
            5G
          </text>
          {hit(m.counter, 0.8, [0, 0])}
        </g>
      )}

      {/* tags: router, then edge, then the rest; a tag that does not fit is left out */}
      {router && tagText(router, P.ink)}
      {tagText(hub, P.ink)}
      {m.others.map((o) => tagText(o, quiet(o)))}
      {m.cams.map((c) => tagText(c.dev, quiet(c.dev)))}
      {m.counter && tagText(m.counter, P.link)}

      {/* the uplink label, inside the plan */}
      {up && (
        <g pointerEvents="none">
          <text x={up.x + 0.1} y={up.y + fs * 0.95} fontFamily="Inter, sans-serif" fontSize={fs} fontWeight={600} fill={upCol} {...halo(P.halo)}>
            {m.uplinkShort}
          </text>
          <text x={up.x + 0.1} y={up.y + fs * 2.1} fontFamily="Inter, sans-serif" fontSize={fs} fontWeight={500} fill={P.sub} {...halo(P.halo)}>
            to Flowline (simulated)
          </text>
        </g>
      )}
    </g>
  )
}
