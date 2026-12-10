// The line barrier on the floor: two short posts and an arm (down and red when closed, up and green when open),
// a brief pulse when it just moved. 2D: an SVG group in plan metres. 3D: small meshes plus a DOM tap target that
// follows the gate on screen (same approach as the Network layer, but independent of the Network switch).
import { useEffect, useMemo, type MutableRefObject } from 'react'
import { useFrame } from '@react-three/fiber/legacy'
import * as THREE from 'three'
import type { BarrierStatus } from '../api/types'
import { useTheme } from '../theme'
import { DataTag } from './DataTag'
import { barrierLine, pulsing, setBarrierCard, useBarrierCard } from './barrierStore'
import { placeLabels, type Dot, type LabelReq, type Rect } from './network/netLabels'

type Gate = BarrierStatus & { pos: [number, number] }
const HALF = 0.55 // half the gate's width, metres

/** 2D: the gate at its spot on the plan. `tag` is where the word "Barrier" goes (null: no tag). */
export function BarrierGate2D({ b, tag }: { b: Gate; tag: { x: number; y: number; anchor: 'start' | 'middle' | 'end'; fs: number } | null }) {
  const { palette: P } = useTheme()
  const open = b.state === 'open'
  const c = open ? P.green : P.red
  const [x, y] = b.pos
  const halo = { stroke: P.halo, strokeWidth: 0.16, paintOrder: 'stroke' as const, strokeLinejoin: 'round' as const }
  return (
    <g className="barrier-gate" aria-label="Barrier">
      {pulsing(b) && <circle className="bar-pulse" cx={x} cy={y} r={0.9} fill="none" stroke={c} strokeWidth={0.08} />}
      <circle cx={x - HALF} cy={y} r={0.14} fill={P.ink} stroke={P.halo} strokeWidth={0.05} />
      <circle cx={x + HALF} cy={y} r={0.14} fill={P.ink} stroke={P.halo} strokeWidth={0.05} />
      {open ? <line x1={x - HALF} y1={y} x2={x - HALF} y2={y - 1.0} stroke={c} strokeWidth={0.16} strokeLinecap="round" /> : <line x1={x - HALF} y1={y} x2={x + HALF} y2={y} stroke={c} strokeWidth={0.16} strokeLinecap="round" />}
      <circle data-bar-hit cx={x} cy={y} r={1.1} fill="transparent" style={{ cursor: 'pointer' }} role="button" aria-label={barrierLine(b)} onClick={() => setBarrierCard(true)} onPointerEnter={(e) => e.pointerType === 'mouse' && setBarrierCard(true)} />
      {tag && (
        <text x={tag.x} y={tag.y} textAnchor={tag.anchor} fontFamily="Inter, sans-serif" fontSize={tag.fs} fontWeight={600} fill={P.ink} {...halo} pointerEvents="none">
          Barrier
        </text>
      )}
    </g>
  )
}

/** 3D: the posts and the arm. */
export function BarrierGate3D({ b, rootRef }: { b: Gate; rootRef: MutableRefObject<HTMLElement | null> }) {
  const { palette: P } = useTheme()
  const open = b.state === 'open'
  const c = open ? P.green : P.red
  const [x, z] = b.pos
  const v = useMemo(() => new THREE.Vector3(), [])
  return (
    <group name="barrier-gate">
      {[-HALF, HALF].map((dx) => (
        <mesh key={dx} position={[x + dx, 0.5, z]}>
          <boxGeometry args={[0.14, 1.0, 0.14]} />
          <meshStandardMaterial color="#2A2A28" roughness={0.6} />
        </mesh>
      ))}
      {open ? (
        <mesh position={[x - HALF, 1.0, z]}>
          <boxGeometry args={[0.09, 1.0, 0.09]} />
          <meshBasicMaterial color={c} />
        </mesh>
      ) : (
        <mesh position={[x, 0.85, z]}>
          <boxGeometry args={[HALF * 2, 0.09, 0.09]} />
          <meshBasicMaterial color={c} />
        </mesh>
      )}
      <Projector rootRef={rootRef} v={v} at={[x, 1.1, z]} />
    </group>
  )
}

/** Moves the DOM tap target to where the gate is on screen and places its tag clear of the floor labels and controls. */
function Projector({ rootRef, v, at }: { rootRef: MutableRefObject<HTMLElement | null>; v: THREE.Vector3; at: [number, number, number] }) {
  useFrame((s) => {
    const root = rootRef.current
    const el = root?.querySelector<HTMLElement>('.bar-pin-pos')
    if (!root || !el) return
    v.set(at[0], at[1], at[2]).project(s.camera)
    const w = s.size.width
    const h = s.size.height
    const x = (v.x * 0.5 + 0.5) * w
    const y = (-v.y * 0.5 + 0.5) * h
    const on = v.z > -1 && v.z < 1 && x > -40 && x < w + 40 && y > -40 && y < h + 40
    el.style.transform = `translate(${x.toFixed(1)}px, ${y.toFixed(1)}px)`
    el.style.opacity = on ? '1' : '0'
    el.style.pointerEvents = on ? 'auto' : 'none'
    const tag = el.querySelector<HTMLElement>('.bt')
    if (!on || !tag) return
    const base = root.getBoundingClientRect()
    const blocks: Rect[] = []
    const take = (e: Element | null, pad = 0) => {
      if (!e) return
      const r = e.getBoundingClientRect()
      if (r.width > 0) blocks.push({ x: r.left - base.left - pad, y: r.top - base.top - pad, w: r.width + pad * 2, h: r.height + pad * 2 })
    }
    take(root.querySelector('.f3d-ui'))
    take(root.querySelector('.net-badge'))
    root.closest('.stage-view')?.querySelectorAll('.feedlabel, .assumed').forEach((e) => take(e))
    root.querySelectorAll('.f3d-labels .lbl .lbl-tag').forEach((e) => take(e, 6))
    root.querySelectorAll('.net-pin-pos').forEach((e) => take(e.querySelector('.net-pin i'), 6))
    const dots: Dot[] = [{ id: 'bar', x, y, r: 14 }]
    const req: LabelReq = { id: 'bar', prio: 0, w: tag.offsetWidth, h: tag.offsetHeight, cx: x, cy: y, r: 14 }
    const r = placeLabels([req], dots, blocks, { x: 4, y: 4, w: w - 8, h: h - 8 }, 3).get('bar')
    tag.style.visibility = r ? 'visible' : 'hidden'
    if (r) tag.style.transform = `translate(${(r.x - x).toFixed(1)}px, ${(r.y - y).toFixed(1)}px)`
  })
  return null
}

/** The DOM part over the 3D canvas: a tap target at the gate and its tag. */
export function BarrierHits3D({ b, labels }: { b: Gate; labels: boolean }) {
  const { palette: P } = useTheme()
  const c = b.state === 'open' ? P.green : P.red
  return (
    <div className="bar-pin-pos" style={{ opacity: 0 }}>
      <button type="button" className="bar-pin" aria-label={barrierLine(b)} onClick={() => setBarrierCard(true)} onPointerEnter={(e) => e.pointerType === 'mouse' && setBarrierCard(true)}>
        {pulsing(b) && (
          <svg viewBox="-20 -20 40 40" aria-hidden="true">
            <circle className="bar-pulse" r={9} fill="none" stroke={c} strokeWidth={2} />
          </svg>
        )}
        {labels && <span className="bt">Barrier</span>}
      </button>
    </div>
  )
}

/** The tap card, shared by both views. Closes on a tap elsewhere or Esc (wired by the caller's stage via data-bar-hit). */
export function BarrierTapCard({ b }: { b: Gate }) {
  const open = useBarrierCard()
  useEffect(() => {
    if (!open) return
    const down = (e: PointerEvent) => {
      if (!(e.target as Element | null)?.closest('.bar-card-float, .bar-pin, [data-bar-hit]')) setBarrierCard(false)
    }
    const key = (e: KeyboardEvent) => e.key === 'Escape' && setBarrierCard(false)
    document.addEventListener('pointerdown', down)
    document.addEventListener('keydown', key)
    return () => {
      document.removeEventListener('pointerdown', down)
      document.removeEventListener('keydown', key)
    }
  }, [open])
  if (!open) return null
  return (
    <div className="bar-card-float net-card-like" role="dialog" aria-label="Barrier">
      <div className="nc-head">
        <b>{barrierLine(b)}</b>
        <button type="button" className="nc-x" onClick={() => setBarrierCard(false)} aria-label="Close">
          ×
        </button>
      </div>
      <div className="muted">
        The customers held here are simulated. <DataTag kind="simulated" />
      </div>
      <a href="#/team" onClick={() => setBarrierCard(false)}>
        Change the mode on the Team page
      </a>
    </div>
  )
}
