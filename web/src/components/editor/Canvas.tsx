import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type { Space } from '../../api/types'
import { type Pt, type Rect, clamp, dist, normRect, nearestWall, openingBetween, openingOnWall, polyBBox, r3, rpt, snapPt, tickStep } from './geometry'
import { EIcon } from './icons'
import {
  DOOR_W,
  type Handle,
  RECT_TOOLS,
  type RectTool,
  type Sel,
  type Tool,
  addLane,
  addOpening,
  addRect,
  addWalls,
  allLanes,
  dragHandle,
  handlesFor,
  hitTest,
  isRectTool,
  laneKind,
  moveOpening,
  moveSel,
  selBBox,
  selPoly,
} from './model'

interface View {
  s: number // pixels per metre
  x: number // screen offset of world (0,0)
  y: number
}

type Drag =
  | { k: 'pan'; sx: number; sy: number; v: View }
  | { k: 'move'; orig: Space; sel: Sel; start: Pt; px: Pt; moved: boolean }
  | { k: 'handle'; orig: Space; sel: Sel; h: Handle; px: Pt; moved: boolean }
  | { k: 'rect'; tool: RectTool; start: Pt; cur: Pt }
  | { k: 'wall'; start: Pt; px: Pt; moved: boolean; cur: Pt }
  | { k: 'door'; wall: number; start: Pt; cur: Pt }

export interface CanvasProps {
  space: Space
  sel: Sel | null
  tool: Tool
  snapOn: boolean
  doorLabel: string
  fitKey: number
  onSel: (s: Sel | null) => void
  onChange: (next: Space, sel?: Sel | null) => void
  onTool: (t: Tool) => void
  onSnap: (on: boolean) => void
}

const MIN_S = 2
const MAX_S = 160
const MARGIN = 34

const HINTS: Record<string, string> = {
  select: 'Tap to select · drag to move · drag empty space to pan · pinch or scroll to zoom',
  door: 'Tap a wall to place a door · drag along the wall to set its width',
  checkout: 'Tap where the customer stands to pay',
  self_checkout: 'Tap where the customer stands at the self-checkout',
}

export function Canvas(props: CanvasProps) {
  const { space, sel, tool, snapOn, doorLabel, fitKey, onSel, onChange, onTool, onSnap } = props
  const step = snapOn ? 0.5 : 0
  const wrap = useRef<HTMLDivElement>(null)
  const svgRef = useRef<SVGSVGElement>(null)
  const [size, setSize] = useState({ w: 0, h: 0 })
  const [view, setView] = useState<View>({ s: 20, x: 0, y: 0 })
  const viewRef = useRef(view)
  viewRef.current = view
  const [draft, setDraftState] = useState<Space | null>(null)
  const draftRef = useRef<Space | null>(null)
  const setDraft = (d: Space | null) => {
    draftRef.current = d
    setDraftState(d)
  }
  const [ghostRect, setGhostRect] = useState<{ r: Rect; tool: RectTool } | null>(null)
  const [chain, setChainState] = useState<Pt[]>([])
  const chainRef = useRef<Pt[]>([])
  const [cursor, setCursor] = useState<Pt | null>(null)
  const [doorGhost, setDoorGhost] = useState<{ a: Pt; b: Pt } | null>(null)
  const [panning, setPanning] = useState(false)
  const drag = useRef<Drag | null>(null)
  const pointers = useRef(new Map<number, { x: number; y: number }>())
  const pinch = useRef<{ d0: number; s0: number; w0: Pt } | null>(null)
  const spaceDown = useRef(false)
  const lastTap = useRef<{ t: number; p: Pt } | null>(null)

  const setChain = (c: Pt[]) => {
    chainRef.current = c
    setChainState(c)
  }
  const shown = draft ?? space
  const P = useRef(props)
  P.current = props

  // ---- size + fit
  useEffect(() => {
    const el = wrap.current
    if (!el) return
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }))
    ro.observe(el)
    setSize({ w: el.clientWidth, h: el.clientHeight })
    return () => ro.disconnect()
  }, [])

  const fit = useCallback(() => {
    if (size.w < 50 || size.h < 50) return
    const sp = P.current.space
    const s = clamp(Math.min((size.w - MARGIN * 2) / sp.width_m, (size.h - MARGIN * 2) / sp.depth_m), MIN_S, MAX_S)
    setView({ s, x: (size.w - sp.width_m * s) / 2, y: (size.h - sp.depth_m * s) / 2 })
  }, [size.w, size.h])
  const fittedFor = useRef(-1)
  useEffect(() => {
    if (size.w > 50 && fittedFor.current !== fitKey) {
      fittedFor.current = fitKey
      fit()
    }
  }, [fitKey, size.w, size.h, fit])

  const zoomAt = useCallback((factor: number, cx: number, cy: number) => {
    setView((v) => {
      const s = clamp(v.s * factor, MIN_S, MAX_S)
      const wx = (cx - v.x) / v.s
      const wy = (cy - v.y) / v.s
      return { s, x: cx - wx * s, y: cy - wy * s }
    })
  }, [])

  // wheel zoom needs a non-passive listener to stop the page from scrolling
  useEffect(() => {
    const el = svgRef.current
    if (!el) return
    const f = (e: WheelEvent) => {
      e.preventDefault()
      const r = el.getBoundingClientRect()
      zoomAt(Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0016)), e.clientX - r.left, e.clientY - r.top)
    }
    el.addEventListener('wheel', f, { passive: false })
    return () => el.removeEventListener('wheel', f)
  }, [zoomAt])

  // ---- helpers
  const toWorld = (e: { clientX: number; clientY: number }): Pt => {
    const r = svgRef.current!.getBoundingClientRect()
    const v = viewRef.current
    return [(e.clientX - r.left - v.x) / v.s, (e.clientY - r.top - v.y) / v.s]
  }
  const toPx = (e: { clientX: number; clientY: number }): Pt => {
    const r = svgRef.current!.getBoundingClientRect()
    return [e.clientX - r.left, e.clientY - r.top]
  }
  const clampPlan = (p: Pt): Pt => [clamp(p[0], 0, space.width_m), clamp(p[1], 0, space.depth_m)]
  const snapped = (p: Pt): Pt => rpt(step ? snapPt(p, step) : p)
  const drawPt = (p: Pt): Pt => snapped(clampPlan(p))

  const finishChain = useCallback(() => {
    const pts = chainRef.current
    if (pts.length >= 2) P.current.onChange(addWalls(P.current.space, pts))
    chainRef.current = []
    setChainState([])
  }, [])

  // leaving the wall tool ends the chain
  useEffect(() => {
    if (tool !== 'wall' && chainRef.current.length) finishChain()
    setDoorGhost(null)
    setGhostRect(null)
  }, [tool, finishChain])

  // keys: Enter ends a wall; Space = hold to pan
  useEffect(() => {
    const typing = (t: EventTarget | null) => t instanceof HTMLElement && /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName)
    const kd = (e: KeyboardEvent) => {
      if (typing(e.target)) return
      if (e.key === 'Enter' || e.key === 'Escape') finishChain()
      if (e.key === ' ') {
        spaceDown.current = true
        e.preventDefault()
      }
    }
    const ku = (e: KeyboardEvent) => {
      if (e.key === ' ') spaceDown.current = false
    }
    window.addEventListener('keydown', kd)
    window.addEventListener('keyup', ku)
    return () => {
      window.removeEventListener('keydown', kd)
      window.removeEventListener('keyup', ku)
    }
  }, [finishChain])

  const handleRadiusPx = (e: React.PointerEvent) => (e.pointerType === 'touch' || e.pointerType === 'pen' ? 22 : 12)

  // ---- pointer handling
  const onPointerDown = (e: React.PointerEvent<SVGSVGElement>) => {
    try {
      svgRef.current?.setPointerCapture(e.pointerId)
    } catch {
      /* pointer already gone */
    }
    const px = toPx(e)
    pointers.current.set(e.pointerId, { x: px[0], y: px[1] })
    if (pointers.current.size >= 2) {
      // two fingers: pan + pinch, abandon anything in progress
      drag.current = null
      setDraft(null)
      setGhostRect(null)
      setPanning(true)
      const [a, b] = [...pointers.current.values()]
      const mid: Pt = [(a.x + b.x) / 2, (a.y + b.y) / 2]
      const v = viewRef.current
      pinch.current = { d0: Math.max(1, Math.hypot(a.x - b.x, a.y - b.y)), s0: v.s, w0: [(mid[0] - v.x) / v.s, (mid[1] - v.y) / v.s] }
      return
    }
    const raw = toWorld(e)
    if (e.button === 1 || e.button === 2 || spaceDown.current) {
      drag.current = { k: 'pan', sx: px[0], sy: px[1], v: viewRef.current }
      setPanning(true)
      return
    }
    const v = viewRef.current
    const tol = 11 / v.s
    if (tool === 'select') {
      if (sel) {
        // small items: shrink the handle reach so grabbing the body still moves it
        const bb = selBBox(shown, sel)
        const r = bb && sel.kind !== 'wall' ? clamp(0.4 * Math.min(bb.w, bb.h) * v.s, 8, handleRadiusPx(e)) : handleRadiusPx(e)
        const h = handlesFor(shown, sel).find((hd) => Math.hypot((hd.p[0] - raw[0]) * v.s, (hd.p[1] - raw[1]) * v.s) <= r)
        if (h) {
          drag.current = { k: 'handle', orig: space, sel, h, px, moved: false }
          return
        }
      }
      const hit = hitTest(space, raw, tol * (e.pointerType === 'touch' ? 1.6 : 1))
      if (hit) {
        onSel(hit)
        drag.current = { k: 'move', orig: space, sel: hit, start: raw, px, moved: false }
      } else {
        onSel(null)
        drag.current = { k: 'pan', sx: px[0], sy: px[1], v }
        setPanning(true)
      }
      return
    }
    if (isRectTool(tool)) {
      const p = drawPt(raw)
      drag.current = { k: 'rect', tool, start: p, cur: p }
      setGhostRect({ r: { x: p[0], y: p[1], w: 0, h: 0 }, tool })
      return
    }
    if (tool === 'wall') {
      const p = drawPt(raw)
      drag.current = { k: 'wall', start: p, px, moved: false, cur: p }
      setCursor(p)
      return
    }
    if (tool === 'door') {
      const hit = nearestWall(space.walls, raw, Math.max(0.8, 18 / v.s))
      if (hit) {
        drag.current = { k: 'door', wall: hit.index, start: hit.q, cur: hit.q }
        const span = openingOnWall(space.walls[hit.index], hit.q, DOOR_W, step)
        setDoorGhost(span)
      } else onSel(null)
      return
    }
    if (tool === 'checkout' || tool === 'self_checkout') {
      const p = drawPt(raw)
      const r = addLane(space, p, tool === 'checkout' ? 'staffed' : 'self_checkout')
      onChange(r.space, r.sel)
    }
  }

  const onPointerMove = (e: React.PointerEvent<SVGSVGElement>) => {
    const px = toPx(e)
    if (pointers.current.has(e.pointerId)) pointers.current.set(e.pointerId, { x: px[0], y: px[1] })
    if (pinch.current && pointers.current.size >= 2) {
      const [a, b] = [...pointers.current.values()]
      const mid: Pt = [(a.x + b.x) / 2, (a.y + b.y) / 2]
      const d = Math.max(1, Math.hypot(a.x - b.x, a.y - b.y))
      const s = clamp(pinch.current.s0 * (d / pinch.current.d0), MIN_S, MAX_S)
      setView({ s, x: mid[0] - pinch.current.w0[0] * s, y: mid[1] - pinch.current.w0[1] * s })
      return
    }
    const raw = toWorld(e)
    const dr = drag.current
    if (e.pointerType === 'mouse') setCursor(drawPt(raw))
    if (!dr) {
      if (tool === 'door' && e.pointerType === 'mouse') {
        const hit = nearestWall(space.walls, raw, 0.9)
        setDoorGhost(hit ? openingOnWall(space.walls[hit.index], hit.q, DOOR_W, step) : null)
      }
      return
    }
    const v = viewRef.current
    switch (dr.k) {
      case 'pan':
        setView({ ...dr.v, x: dr.v.x + px[0] - dr.sx, y: dr.v.y + px[1] - dr.sy })
        break
      case 'move': {
        if (!dr.moved && Math.hypot(px[0] - dr.px[0], px[1] - dr.px[1]) < 4) return
        dr.moved = true
        let next: Space
        if (dr.sel.kind === 'opening') next = moveOpening(dr.orig, Number(dr.sel.key), raw, step)
        else {
          const b = selBBox(dr.orig, dr.sel)
          if (!b) return
          let tx = b.x + raw[0] - dr.start[0]
          let ty = b.y + raw[1] - dr.start[1]
          if (step) [tx, ty] = snapPt([tx, ty], step)
          if (dr.sel.kind !== 'wall') {
            tx = clamp(tx, 0, Math.max(0, dr.orig.width_m - b.w))
            ty = clamp(ty, 0, Math.max(0, dr.orig.depth_m - b.h))
          }
          next = moveSel(dr.orig, dr.sel, tx - b.x, ty - b.y)
        }
        setDraft(next)
        break
      }
      case 'handle': {
        if (!dr.moved && Math.hypot(px[0] - dr.px[0], px[1] - dr.px[1]) < 3) return
        dr.moved = true
        setDraft(dragHandle(dr.orig, dr.sel, dr.h, drawPt(raw)))
        break
      }
      case 'rect': {
        dr.cur = drawPt(raw)
        setGhostRect({ r: normRect(dr.start, dr.cur), tool: dr.tool })
        break
      }
      case 'wall': {
        dr.cur = drawPt(raw)
        if (Math.hypot(px[0] - dr.px[0], px[1] - dr.px[1]) > 6) dr.moved = true
        setCursor(dr.cur)
        break
      }
      case 'door': {
        const w = space.walls[dr.wall]
        if (!w) return
        const hit = nearestOnWallPoint(w, raw)
        dr.cur = hit
        const far = dist(dr.start, hit) * v.s > 8
        setDoorGhost(far ? openingBetween(w, dr.start, hit, step) : openingOnWall(w, dr.start, DOOR_W, step))
        break
      }
    }
  }

  const onPointerUp = (e: React.PointerEvent<SVGSVGElement>) => {
    pointers.current.delete(e.pointerId)
    if (pinch.current) {
      if (pointers.current.size < 2) pinch.current = null
      if (pointers.current.size === 0) setPanning(false)
      return
    }
    const dr = drag.current
    drag.current = null
    setPanning(false)
    if (e.pointerType !== 'mouse') setCursor(null)
    if (!dr) return
    const raw = toWorld(e)
    switch (dr.k) {
      case 'move':
      case 'handle':
        if (dr.moved && draftRef.current) onChange(draftRef.current, dr.sel)
        setDraft(null)
        break
      case 'rect': {
        const def = RECT_TOOLS[dr.tool]
        let r = normRect(dr.start, drawPt(raw))
        if (r.w < 0.3 && r.h < 0.3) {
          // a tap: drop a default-sized item centred on the tap
          const x = clamp(dr.start[0] - def.w / 2, 0, Math.max(0, space.width_m - def.w))
          const y = clamp(dr.start[1] - def.h / 2, 0, Math.max(0, space.depth_m - def.h))
          const sp = snapped([x, y])
          r = { x: sp[0], y: sp[1], w: Math.min(def.w, space.width_m), h: Math.min(def.h, space.depth_m) }
        } else {
          r = { x: r.x, y: r.y, w: Math.max(r.w, 0.2), h: Math.max(r.h, 0.2) }
        }
        const res = addRect(space, dr.tool, r)
        setGhostRect(null)
        onChange(res.space, res.sel)
        break
      }
      case 'wall': {
        const p = drawPt(raw)
        const c = chainRef.current
        if (c.length === 0) {
          setChain(dr.moved && dist(dr.start, p) > 0.2 ? [dr.start, p] : [dr.start])
        } else {
          const last = c[c.length - 1]
          const now = Date.now()
          const dbl = lastTap.current && now - lastTap.current.t < 450 && dist(lastTap.current.p, p) < 0.6
          lastTap.current = { t: now, p }
          if (dist(last, p) < 0.25 || dbl) {
            finishChain()
          } else if (c.length >= 3 && dist(c[0], p) < 0.25) {
            chainRef.current = [...c, c[0]]
            finishChain()
          } else setChain([...c, p])
        }
        break
      }
      case 'door': {
        const w = space.walls[dr.wall]
        if (w) {
          const hit = nearestOnWallPoint(w, raw)
          const far = dist(dr.start, hit) * viewRef.current.s > 8
          const span = far ? openingBetween(w, dr.start, hit, step) : openingOnWall(w, dr.start, DOOR_W, step)
          if (span) {
            const res = addOpening(space, { kind: 'door', a: span.a, b: span.b, label: doorLabel })
            onChange(res.space, res.sel)
          }
        }
        setDoorGhost(null)
        break
      }
      default:
        break
    }
  }

  const onPointerCancel = (e: React.PointerEvent<SVGSVGElement>) => {
    pointers.current.delete(e.pointerId)
    pinch.current = null
    drag.current = null
    setDraft(null)
    setGhostRect(null)
    setDoorGhost(null)
    setPanning(false)
  }

  // ---- drawing
  const s = view.s
  const ft = 11 / s // font size in metres for 11 px text
  const grid = useMemo(() => {
    let g = 0.5
    for (const c of [0.5, 1, 2, 5, 10, 20]) {
      g = c
      if (c * s >= 9) break
    }
    let minor = ''
    let major = ''
    for (let v = 0; v <= shown.width_m + 1e-9; v += g) (Math.abs(v / 5 - Math.round(v / 5)) < 1e-6 ? (major += `M${v} 0V${shown.depth_m}`) : (minor += `M${v} 0V${shown.depth_m}`))
    for (let v = 0; v <= shown.depth_m + 1e-9; v += g) (Math.abs(v / 5 - Math.round(v / 5)) < 1e-6 ? (major += `M0 ${v}H${shown.width_m}`) : (minor += `M0 ${v}H${shown.width_m}`))
    return { minor, major }
  }, [s, shown.width_m, shown.depth_m])

  const ticks = tickStep(s)
  const tickVals = (len: number) => {
    const out: number[] = []
    for (let v = 0; v <= len + 1e-9; v += ticks) out.push(r3(v))
    return out
  }

  const handles = tool === 'select' ? handlesFor(shown, sel) : []
  const selB = sel ? selBBox(shown, sel) : null
  const lanes = allLanes(shown)
  const laneNum = (label: string | undefined, i: number) => /(\d+)$/.exec(label ?? '')?.[1] ?? String(i + 1)

  const ghostLen = chain.length && cursor ? dist(chain[chain.length - 1], cursor) : 0
  const rectDef = ghostRect ? RECT_TOOLS[ghostRect.tool] : null
  const hint = tool === 'wall' ? (chain.length ? 'Tap the next point · Enter, double-tap or Finish to end' : 'Tap points (or drag) to draw walls') : isRectTool(tool) ? `Drag to draw ${RECT_TOOLS[tool].label.toLowerCase()} · tap for a standard size` : HINTS[tool]
  const cursorClass = panning ? 'grabbing' : tool === 'select' ? '' : 'draw'

  return (
    <div className="fe-canvas" ref={wrap}>
      <svg
        ref={svgRef}
        className={`fe-svg ${cursorClass}`}
        width={size.w}
        height={size.h}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerCancel}
        onPointerLeave={() => {
          if (!drag.current) {
            setCursor(null)
            setDoorGhost(null)
          }
        }}
        onContextMenu={(e) => e.preventDefault()}
        onDoubleClick={(e) => e.preventDefault()}
        role="application"
        aria-label="Floor plan canvas"
      >
        <defs>
          <pattern id="fe-hatch" width={8 / s} height={8 / s} patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
            <line x1="0" y1="0" x2="0" y2={8 / s} strokeWidth={1 / s} className="fe-hatch-line" />
          </pattern>
        </defs>
        <g transform={`translate(${view.x} ${view.y}) scale(${s})`}>
          <rect x={0} y={0} width={shown.width_m} height={shown.depth_m} className="fe-plan" />
          <path d={grid.minor} className="fe-grid" vectorEffect="non-scaling-stroke" />
          <path d={grid.major} className="fe-grid major" vectorEffect="non-scaling-stroke" />

          {shown.zones.map((z) => {
            const b = polyBBox(z.poly)
            return (
              <g key={z.id} className={`fe-zone z-${z.kind}`}>
                <polygon points={z.poly.map((p) => p.join(',')).join(' ')} className="fill" vectorEffect="non-scaling-stroke" />
                {z.kind === 'queue' && <polygon points={z.poly.map((p) => p.join(',')).join(' ')} fill="url(#fe-hatch)" stroke="none" />}
                <text x={b.x + 4 / s} y={b.y + 12 / s} fontSize={10 / s} className="fe-ztext">
                  {z.label}
                </text>
              </g>
            )
          })}

          {shown.fixtures.map((f) => {
            const b = polyBBox(f.poly)
            return (
              <g key={f.id} className={`fe-fx fx-${f.kind}`}>
                <polygon points={f.poly.map((p) => p.join(',')).join(' ')} vectorEffect="non-scaling-stroke" />
                {b.w * s > 40 && b.h * s > 12 && (
                  <text x={b.x + b.w / 2} y={b.y + b.h / 2} fontSize={10 / s} textAnchor="middle" dominantBaseline="central" className="fe-ftext">
                    {f.label}
                  </text>
                )}
              </g>
            )
          })}

          {shown.walls.map((w, i) => (
            <line key={i} x1={w.a[0]} y1={w.a[1]} x2={w.b[0]} y2={w.b[1]} className="fe-wall" strokeWidth={Math.max(w.thickness_m, 3 / s)} />
          ))}

          {shown.openings.map((o, i) => {
            const c: Pt = [(o.a[0] + o.b[0]) / 2, (o.a[1] + o.b[1]) / 2]
            return (
              <g key={i} className={`fe-op ${o.kind}`}>
                <line x1={o.a[0]} y1={o.a[1]} x2={o.b[0]} y2={o.b[1]} vectorEffect="non-scaling-stroke" />
                {o.label && o.kind === 'door' && (
                  <text x={c[0]} y={c[1]} dy={-9 / s} fontSize={10 / s} textAnchor="middle" className="fe-optext">
                    {o.label}
                  </text>
                )}
              </g>
            )
          })}

          {lanes.map((l, i) => {
            const self = laneKind(l) === 'self_checkout'
            const r = Math.max(0.32, 9 / s)
            return (
              <g key={l.id} className={`fe-lane ${self ? 'self' : ''}`}>
                {self ? <rect x={l.pos[0] - r} y={l.pos[1] - r} width={r * 2} height={r * 2} rx={r * 0.3} vectorEffect="non-scaling-stroke" /> : <circle cx={l.pos[0]} cy={l.pos[1]} r={r} vectorEffect="non-scaling-stroke" />}
                <text x={l.pos[0]} y={l.pos[1]} fontSize={Math.max(0.36, 10 / s)} textAnchor="middle" dominantBaseline="central">
                  {laneNum(l.label, i)}
                </text>
              </g>
            )
          })}

          {shown.cameras.map((c) => (
            <circle key={c.id} cx={c.pos[0]} cy={c.pos[1]} r={4 / s} className="fe-cam" vectorEffect="non-scaling-stroke" />
          ))}

          {/* selection */}
          {sel && selB && (
            <g className="fe-sel" pointerEvents="none">
              {sel.kind === 'wall' && (
                <line x1={shown.walls[Number(sel.key)]?.a[0]} y1={shown.walls[Number(sel.key)]?.a[1]} x2={shown.walls[Number(sel.key)]?.b[0]} y2={shown.walls[Number(sel.key)]?.b[1]} strokeWidth={Math.max(shown.walls[Number(sel.key)]?.thickness_m ?? 0.25, 3 / s) + 5 / s} className="halo" />
              )}
              {sel.kind === 'opening' && <line x1={shown.openings[Number(sel.key)]?.a[0]} y1={shown.openings[Number(sel.key)]?.a[1]} x2={shown.openings[Number(sel.key)]?.b[0]} y2={shown.openings[Number(sel.key)]?.b[1]} strokeWidth={8 / s} className="halo" />}
              {sel.kind === 'lane' && <circle cx={selB.x} cy={selB.y} r={Math.max(0.32, 9 / s) + 5 / s} className="ring" vectorEffect="non-scaling-stroke" />}
              {(sel.kind === 'fixture' || sel.kind === 'zone') && selPoly(shown, sel) && <polygon points={selPoly(shown, sel)!.map((p) => p.join(',')).join(' ')} className="ring" vectorEffect="non-scaling-stroke" />}
              {(sel.kind === 'fixture' || sel.kind === 'zone') && (
                <text x={selB.x + selB.w / 2} y={selB.y + selB.h + 15 / s} fontSize={ft} textAnchor="middle" className="fe-dim" strokeWidth={3 / s}>
                  {r3(selB.w)} × {r3(selB.h)} m
                </text>
              )}
            </g>
          )}

          {/* ghosts */}
          {ghostRect && rectDef && (
            <g pointerEvents="none">
              <rect x={ghostRect.r.x} y={ghostRect.r.y} width={ghostRect.r.w} height={ghostRect.r.h} className="fe-ghost" vectorEffect="non-scaling-stroke" />
              <text x={ghostRect.r.x + ghostRect.r.w / 2} y={ghostRect.r.y + ghostRect.r.h + 15 / s} fontSize={ft} textAnchor="middle" className="fe-dim" strokeWidth={3 / s}>
                {r3(ghostRect.r.w)} × {r3(ghostRect.r.h)} m
              </text>
            </g>
          )}
          {chain.length > 0 && (
            <g pointerEvents="none">
              <polyline points={[...chain, ...(cursor ? [cursor] : [])].map((p) => p.join(',')).join(' ')} className="fe-chain" vectorEffect="non-scaling-stroke" />
              {chain.map((p, i) => (
                <circle key={i} cx={p[0]} cy={p[1]} r={4 / s} className="fe-chain-dot" />
              ))}
              {cursor && ghostLen > 0.05 && (
                <text x={cursor[0]} y={cursor[1] - 12 / s} fontSize={ft} textAnchor="middle" className="fe-dim" strokeWidth={3 / s}>
                  {r3(ghostLen)} m
                </text>
              )}
            </g>
          )}
          {tool === 'wall' && chain.length === 0 && cursor && <circle cx={cursor[0]} cy={cursor[1]} r={4 / s} className="fe-chain-dot" pointerEvents="none" />}
          {tool === 'wall' && drag.current?.k === 'wall' && drag.current.moved && chain.length === 0 && (
            <line x1={drag.current.start[0]} y1={drag.current.start[1]} x2={drag.current.cur[0]} y2={drag.current.cur[1]} className="fe-chain" vectorEffect="non-scaling-stroke" pointerEvents="none" />
          )}
          {doorGhost && (
            <g pointerEvents="none" className="fe-op door ghost">
              <line x1={doorGhost.a[0]} y1={doorGhost.a[1]} x2={doorGhost.b[0]} y2={doorGhost.b[1]} vectorEffect="non-scaling-stroke" />
              <text x={(doorGhost.a[0] + doorGhost.b[0]) / 2} y={(doorGhost.a[1] + doorGhost.b[1]) / 2} dy={-9 / s} fontSize={ft} textAnchor="middle" className="fe-dim" strokeWidth={3 / s}>
                {r3(dist(doorGhost.a, doorGhost.b))} m · {doorLabel}
              </text>
            </g>
          )}
          {(tool === 'checkout' || tool === 'self_checkout') && cursor && <circle cx={cursor[0]} cy={cursor[1]} r={Math.max(0.32, 9 / s)} className="fe-ghost" vectorEffect="non-scaling-stroke" pointerEvents="none" />}
          {isRectTool(tool) && cursor && !ghostRect && <circle cx={cursor[0]} cy={cursor[1]} r={3 / s} className="fe-chain-dot" pointerEvents="none" />}

          {/* handles */}
          {handles.map((h) => (
            <rect key={h.id} x={h.p[0] - 5 / s} y={h.p[1] - 5 / s} width={10 / s} height={10 / s} rx={2 / s} className="fe-handle" vectorEffect="non-scaling-stroke" pointerEvents="none" />
          ))}

          {/* ruler */}
          <g className="fe-ruler" pointerEvents="none">
            {tickVals(shown.width_m).map((v) => (
              <g key={`x${v}`}>
                <line x1={v} y1={-5 / s} x2={v} y2={0} vectorEffect="non-scaling-stroke" />
                <text x={v} y={-9 / s} fontSize={10 / s} textAnchor="middle">
                  {v}
                </text>
              </g>
            ))}
            {tickVals(shown.depth_m).map((v) => (
              <g key={`y${v}`}>
                <line x1={-5 / s} y1={v} x2={0} y2={v} vectorEffect="non-scaling-stroke" />
                <text x={-9 / s} y={v} fontSize={10 / s} textAnchor="end" dominantBaseline="central">
                  {v}
                </text>
              </g>
            ))}
            <text x={shown.width_m + 8 / s} y={-9 / s} fontSize={10 / s}>
              m
            </text>
          </g>
        </g>
      </svg>

      <div className="fe-hint mono">{hint}</div>
      {tool === 'wall' && chain.length > 0 && (
        <button type="button" className="btn small primary fe-finish" onClick={finishChain}>
          Finish wall
        </button>
      )}
      <div className="fe-zoom">
        <label className="fe-snap" title="Snap to the 0.5 m grid">
          <input type="checkbox" checked={snapOn} onChange={(e) => onSnap(e.target.checked)} /> Snap 0.5 m
        </label>
        <button type="button" className="fe-ib" aria-label="Zoom out" onClick={() => zoomAt(1 / 1.3, size.w / 2, size.h / 2)}>
          <EIcon name="minus" size={18} />
        </button>
        <button type="button" className="fe-ib" aria-label="Zoom in" onClick={() => zoomAt(1.3, size.w / 2, size.h / 2)}>
          <EIcon name="plus" size={18} />
        </button>
        <button type="button" className="fe-ib" aria-label="Fit plan to screen" title="Fit plan" onClick={fit}>
          <EIcon name="fit" size={18} />
        </button>
      </div>
      <div className="fe-scale mono">
        <i style={{ width: ticks * s }} />
        {ticks} m
      </div>
      <button type="button" className="fe-tool-reset btn small" style={{ display: tool === 'select' ? 'none' : undefined }} onClick={() => onTool('select')}>
        Done drawing
      </button>
    </div>
  )
}

function nearestOnWallPoint(w: { a: Pt; b: Pt }, p: Pt): Pt {
  const dx = w.b[0] - w.a[0]
  const dy = w.b[1] - w.a[1]
  const len2 = dx * dx + dy * dy
  const t = len2 < 1e-12 ? 0 : clamp(((p[0] - w.a[0]) * dx + (p[1] - w.a[1]) * dy) / len2, 0, 1)
  return [w.a[0] + dx * t, w.a[1] + dy * t]
}

