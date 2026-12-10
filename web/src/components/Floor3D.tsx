import { Component, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
// fiber 10 beta's main entry is WebGPU-only (async renderer.init() that hangs in embedded/headless
// panes). The /legacy entry provides a synchronous classic WebGLRenderer, which is what this scene
// (plain three materials) needs. Both builds share the same store/context module.
import { Canvas } from '@react-three/fiber/legacy'
import type { BarrierStatus, Level, Space } from '../api/types'
import { pointInPoly, zoneCentreXY } from '../geometry'
import { venueWords } from '../venueWords'
import { FloorPlan, type Dot, type FloorView } from './FloorPlan'
import { Scene } from './floor3d/Scene'
import { NetworkHits3D } from './network/NetworkLayer3D'
import { NetworkOverlay } from './network/NetworkOverlay'
import { useNetModel, type NetModel } from './network/netModel'
import { useLabelsOn } from './labelStore'
import { BarrierHits3D, BarrierTapCard } from './BarrierGate'
import { barrierOnFloor, useBarrier } from './barrierStore'
import { useNetOn, type NetScope } from './network/netStore'
import { ISO_AZ, ISO_EL, bboxOf, newCtl, type Ctl, type LabelDef, type Rect } from './floor3d/shared'

// ---------------------------------------------------------------- 3D / Plan choice, remembered and shared between views

const KEY = 'flowline.floor.view'
const OPT3D = 'flowline.floor.3d'
type Mode = '3d' | 'plan'
const subs = new Set<() => void>()
const optSubs = new Set<() => void>()

/** On a public link we cannot trust WebGPU: it can report a working adapter and still draw nothing.
 * Start with the flat SVG plan (always renders) and let the visitor opt into 3D. On localhost,
 * where the demo laptop has a real GPU, 3D stays the default. A phone-sized screen always starts on
 * the flat plan: it is lighter and its labels stay readable in a small stage. `?2d` / `?3d` and the
 * person's own choice (the 3D / 2D plan buttons) override. */
function preferFlat(): boolean {
  try {
    const q = new URLSearchParams(window.location.search)
    if (q.has('2d')) return true
    if (q.has('3d')) return false
    const saved = localStorage.getItem(OPT3D)
    if (saved === '1') return false
    if (saved === '0') return true
    if (window.matchMedia('(max-width: 760px)').matches) return true
    return !/^(localhost|127\.0\.0\.1|\[::1\])$/.test(window.location.hostname)
  } catch {
    return false
  }
}
const setOpt3d = (on: boolean) => {
  try {
    localStorage.setItem(OPT3D, on ? '1' : '0')
  } catch {
    /* private mode */
  }
}

const readMode = (): Mode => {
  try {
    return localStorage.getItem(KEY) === 'plan' ? 'plan' : '3d'
  } catch {
    return '3d'
  }
}
function useViewMode(): [Mode, (m: Mode) => void] {
  const [m, setM] = useState<Mode>(readMode)
  useEffect(() => {
    const f = () => setM(readMode())
    subs.add(f)
    return () => void subs.delete(f)
  }, [])
  const set = useCallback((v: Mode) => {
    try {
      localStorage.setItem(KEY, v)
    } catch {
      /* private mode */
    }
    subs.forEach((f) => f())
  }, [])
  return [m, set]
}

/** Every Floor3D on the page shares the 3D/flat choice (there can be two panes side by side). */
function choose3d(on: boolean): void {
  setOpt3d(on)
  if (on) drop2d()
  optSubs.forEach((f) => f())
}
function useFlatPreference(): [boolean, (flat: boolean) => void] {
  const [flat, setFlat] = useState(preferFlat)
  useEffect(() => {
    const f = () => setFlat(preferFlat())
    optSubs.add(f)
    return () => void optSubs.delete(f)
  }, [])
  const set = useCallback((v: boolean) => choose3d(!v), [])
  return [flat, set]
}

// ---------------------------------------------------------------- capability + failure fallback to the SVG plan

let gpuOk: boolean | null = null
function canRender3D(): boolean {
  // `?2d` only sets the INITIAL view (see preferFlat); it must not block the "View in 3D" button,
  // otherwise clicking the button on a ?2d link silently does nothing.
  if (gpuOk !== null) return gpuOk
  try {
    const c = document.createElement('canvas')
    gpuOk = !!(c.getContext('webgl2') || (navigator as Navigator & { gpu?: unknown }).gpu)
  } catch {
    gpuOk = false
  }
  return gpuOk
}

/** Drop a `?2d` override once the visitor explicitly chooses 3D, so a reload keeps their choice. */
function drop2d(): void {
  try {
    const u = new URL(window.location.href)
    if (!u.searchParams.has('2d')) return
    u.searchParams.delete('2d')
    window.history.replaceState(null, '', `${u.pathname}${u.search}${u.hash}`)
  } catch {
    /* some embedded browsers disallow replaceState: localStorage still remembers the choice */
  }
}

class Boundary extends Component<{ fallback: ReactNode; children: ReactNode }, { failed: boolean }> {
  state = { failed: false }
  static getDerivedStateFromError() {
    return { failed: true }
  }
  componentDidCatch(err: unknown) {
    console.warn('3D view failed, showing the flat plan instead', err)
  }
  render() {
    return this.state.failed ? this.props.fallback : this.props.children
  }
}

// ---------------------------------------------------------------- labels

const LEVEL_WORD: Record<Level, string> = { clear: 'clear', busy: 'busy', crowded: 'crowded', blocked: 'blocked' }

export interface Floor3DProps {
  space: Space
  view: FloorView
  /** people per m² on the walkway, for the live badge */
  density?: number
  /** override view.dots (e.g. Compare's replay dots, which have no ids) */
  dots?: Dot[]
  /** override view.smooth: tween between frames by id (live stream) instead of placing directly (replay) */
  smooth?: boolean
  className?: string
  /** Escape hatch when the WebGPU canvas draws nothing on this device. */
  onFlat?: () => void
  /** Show the Network layer (devices and links) when its toggle is on: 'live' starts on, 'sim' starts off. */
  netScope?: NetScope
}

export function Floor3D(props: Floor3DProps) {
  const { space, view } = props
  const [flatFirst, setFlat] = useFlatPreference()
  const netOn = useNetOn(props.netScope ?? 'live')
  const network = useNetModel(space, !!props.netScope && netOn)
  // the line barrier shows on the live floor only (not on the what-if copy)
  const bs = useBarrier(props.netScope === 'live')
  const barrier = barrierOnFloor(bs) ? bs : null
  const flat = <FloorPlan space={space} view={{ ...view, dots: props.dots ?? view.dots, smooth: props.smooth ?? view.smooth }} className={props.className} network={network} barrier={barrier} />
  if (flatFirst || !canRender3D()) {
    return (
      <div className={`f3d-flat ${props.className ?? ''}`}>
        {flat}
        {network && <NetworkOverlay m={network} />}
        {barrier && <BarrierTapCard b={barrier} />}
        <button
          type="button"
          className="f3d-try"
          title="Needs WebGL2 or WebGPU. If the 3D floor stays blank, use the flat plan."
          onClick={() => setFlat(false)}
        >
          View in 3D
        </button>
      </div>
    )
  }
  return (
    <Boundary fallback={flat}>
      <Floor3DInner {...props} network={network} barrier={barrier} onFlat={() => setFlat(true)} />
    </Boundary>
  )
}

function Floor3DInner({ space, view, density, dots: dotsProp, smooth: smoothProp, className, onFlat, network, barrier }: Floor3DProps & { network: NetModel | null; barrier: (BarrierStatus & { pos: [number, number] }) | null }) {
  const dots = dotsProp ?? view.dots
  const smooth = smoothProp ?? view.smooth ?? false
  const [mode, setMode] = useViewMode()
  const ctl = useRef<Ctl>(null as unknown as Ctl)
  if (!ctl.current) ctl.current = newCtl(mode)
  ctl.current.mode = mode

  const rootRef = useRef<HTMLDivElement | null>(null)
  const labelsOn = useLabelsOn()
  const defsRef = useRef<LabelDef[]>([])
  const [renderer, setRenderer] = useState('')

  // NOTE: no visibility/frameloop gating here. `document.hidden` is permanently true in some
  // embedded and headless browsers, and IntersectionObserver can also report the pane as
  // off-screen there. Either one used to set frameloop="never", so the 3D floor never drew a
  // single frame (blank black canvas). The scene is cheap; always render it.

  // pointer input: drag to move the floor (3D and Plan), wheel zoom
  useEffect(() => {
    const el = rootRef.current
    if (!el) return
    const c = ctl.current
    let drag: { x: number; y: number } | null = null
    const down = (e: PointerEvent) => {
      if ((e.target as HTMLElement).closest('.f3d-ui, .net-pin-pos, .net-card, .bar-pin-pos, .bar-card-float')) return
      drag = { x: e.clientX, y: e.clientY }
      el.setPointerCapture(e.pointerId)
      el.classList.add('drag')
    }
    const move = (e: PointerEvent) => {
      if (!drag) return
      const dx = e.clientX - drag.x
      const dy = e.clientY - drag.y
      drag = { x: e.clientX, y: e.clientY }
      if (c.mode === '3d') {
        // fixed isometric angle: a drag slides the floor, it never turns it
        const lim = Math.max(space.width_m, space.depth_m) * 0.75
        const z = Math.max(1, c.zoom)
        c.sx = Math.min(lim, Math.max(-lim, c.sx - dx / z))
        c.sy = Math.min(lim, Math.max(-lim, c.sy + dy / z))
      } else {
        const zoom = Math.max(1, (el.clientWidth * 0.9) / (space.width_m * 1.15)) * c.cuzp
        c.panx = Math.min(space.width_m / 2, Math.max(-space.width_m / 2, c.panx - dx / zoom))
        c.panz = Math.min(space.depth_m / 2, Math.max(-space.depth_m / 2, c.panz - dy / zoom))
      }
    }
    const up = (e: PointerEvent) => {
      drag = null
      el.classList.remove('drag')
      if (el.hasPointerCapture(e.pointerId)) el.releasePointerCapture(e.pointerId)
    }
    const wheel = (e: WheelEvent) => {
      e.preventDefault()
      const f = Math.exp(-e.deltaY * 0.0012)
      if (c.mode === '3d') c.uz = Math.min(3, Math.max(0.6, c.uz * f))
      else c.uzp = Math.min(4, Math.max(0.8, c.uzp * f))
    }
    el.addEventListener('pointerdown', down)
    el.addEventListener('pointermove', move)
    el.addEventListener('pointerup', up)
    el.addEventListener('pointercancel', up)
    el.addEventListener('wheel', wheel, { passive: false })
    return () => {
      el.removeEventListener('pointerdown', down)
      el.removeEventListener('pointermove', move)
      el.removeEventListener('pointerup', up)
      el.removeEventListener('pointercancel', up)
      el.removeEventListener('wheel', wheel)
    }
  }, [space])

  const reset = () => {
    const c = ctl.current
    c.az = ISO_AZ
    c.el = ISO_EL
    c.uz = 1
    c.sx = c.sy = 0
  }
  const resetPlan = () => {
    const c = ctl.current
    c.uzp = 1
    c.panx = c.panz = 0
  }

  // where people in the line stand inside the passage (red hatching)
  const passage = useMemo(() => space.zones.find((z) => z.kind === 'passage'), [space])
  const spill = useMemo(() => (passage ? dots.filter((d) => d.k === 'waiting' && pointInPoly([d.x, d.y], passage.poly)) : []), [dots, passage])
  const hatch: Rect | null = useMemo(() => {
    if (!passage || spill.length === 0) return null
    const pb = bboxOf(passage.poly)
    const xs = spill.map((d) => d.x)
    const ys = spill.map((d) => d.y)
    return {
      x0: Math.max(pb.x0, Math.min(...xs) - 0.7),
      x1: Math.min(pb.x1, Math.max(...xs) + 0.7),
      y0: Math.max(pb.y0, Math.min(...ys) - 0.7),
      y1: Math.min(pb.y1, Math.max(...ys) + 0.7),
    }
  }, [passage, spill])

  // label anchors (plan metres)
  const defs = useMemo(() => {
    const out: LabelDef[] = []
    const entry = space.zones.find((z) => z.kind === 'entry')
    const queues = space.zones.filter((z) => z.kind === 'queue')
    const vw = venueWords(space)
    const lw = LEVEL_WORD[view.walkway]
    const worst = view.walkway === 'crowded' || view.walkway === 'blocked'
    if (passage) {
      const pb = bboxOf(passage.poly)
      const sx = hatch ? (hatch.x0 + hatch.x1) / 2 : (pb.x0 + pb.x1) / 2
      out.push({
        id: 'walkway-live',
        text: `Walkway ${lw}${density !== undefined ? ` · ${density.toFixed(2)} p/m²` : ''}`,
        x: sx,
        y: pb.y1 - 0.4,
        tone: worst ? 'red' : view.walkway === 'busy' ? 'amber' : 'blue',
        pref: [1, 1],
        prio: 0,
        visible: true,
      })
      out.push({ id: 'walkway', text: '03 Walkway', x: pb.x0 + 3, y: (pb.y0 + pb.y1) / 2, tone: 'blue', pref: [-1, 1], prio: 3, visible: true })
    }
    if (entry) {
      const eb = bboxOf(entry.poly)
      out.push({ id: 'entry', text: view.entrance === 'clear' ? '01 Entry' : `01 Entry · ${LEVEL_WORD[view.entrance]}`, x: (eb.x0 + eb.x1) / 2, y: eb.y1 - 0.3, tone: view.entrance === 'clear' ? 'blue' : view.entrance === 'blocked' ? 'red' : 'amber', pref: [-1, -1], prio: 1, visible: true })
    }
    queues.forEach((q, i) => {
      const c = zoneCentreXY(q.poly)
      const waiting = dots.filter((d) => d.k === 'waiting' && pointInPoly([d.x, d.y], q.poly)).length
      out.push({
        id: `line${i}`,
        text: `0${i === 0 ? 2 : 4} Line · ${vw.Lane} ${i + 1}`,
        x: c.x,
        y: c.y,
        tone: 'blue',
        pref: i === 0 ? [1, -1] : [-1, -1],
        prio: 2 + i * 2,
        visible: i === 0 || view.lanesOpen > 1 || waiting > 0,
      })
    })
    return out
  }, [space, passage, hatch, view.walkway, view.entrance, view.lanesOpen, density, dots])
  defsRef.current = defs

  const setM = (m: Mode) => {
    if (m === mode) return
    setMode(m)
  }

  return (
    // Uses fiber's /legacy (classic WebGLRenderer) entry — see the import at the top. The main
    // entry is WebGPU-only with an async init() that never resolves in embedded panes. The 3D floor
    // therefore paints everywhere, without waiting on a GPU adapter that may never appear.
    <div ref={rootRef} className={`f3d ${labelsOn ? '' : 'no-labels'} ${className ?? ''}`} data-renderer={renderer} data-mode={mode} role="img" aria-label={`3D floor view of ${space.name}`}>
      <Canvas
        orthographic
        frameloop="always"
        dpr={[1, 2]}
        // Classic WebGLRenderer: no async WebGPU init() to hang in embedded/headless panes.
        // The scene only uses standard three materials, so nothing is lost.
        gl={{ antialias: true, alpha: false, preserveDrawingBuffer: true, powerPreference: 'high-performance' }}
        camera={{ position: [-30, 40, 40], zoom: 20, near: 1, far: 300 }}
        onCreated={() => setRenderer('webgl2')}
      >
        <Scene space={space} ctl={ctl.current} dots={dots} smooth={smooth} walkway={view.walkway} entrance={view.entrance} lanesOpen={view.lanesOpen} openById={view.openById} hatch={hatch} defsRef={defsRef} rootRef={rootRef} preview={view.preview} network={network} barrier={barrier} />
      </Canvas>

      <div className="f3d-labels" aria-hidden="true">
        {defs.map((d) => (
          <div key={d.id} className={`lbl ${d.tone}`} data-lbl={d.id} style={{ opacity: 0 }}>
            <i className="lbl-dot" />
            <i className="lbl-line" />
            <span className="lbl-tag">{d.text}</span>
          </div>
        ))}
      </div>

      {network && <NetworkHits3D m={network} />}
      {network && <NetworkOverlay m={network} />}
      {barrier && <BarrierHits3D b={barrier} labels={labelsOn} />}
      {barrier && <BarrierTapCard b={barrier} />}

      <div className="f3d-ui" data-block>
        <div className="f3d-seg" role="group" aria-label="View">
          <button type="button" className={mode === '3d' ? 'on' : ''} onClick={() => setM('3d')}>3D</button>
          <button type="button" className={mode === 'plan' ? 'on' : ''} onClick={() => setM('plan')}>Plan</button>
        </div>
        <button type="button" className="f3d-reset" onClick={mode === '3d' ? reset : resetPlan} title="Reset view">Reset view</button>
        {onFlat && <button type="button" className="f3d-reset" onClick={onFlat} title="Flat plan works on every device">2D plan</button>}
      </div>
    </div>
  )
}
