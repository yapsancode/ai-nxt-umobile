// Floor-plan editor model: pure functions over the API `Space` (immutable), selection, hit-testing, history.
import type { CheckoutKind, Space } from '../../api/types'
import {
  type Pt,
  type Rect,
  cutWall,
  dist,
  isRectPoly,
  mergeWalls,
  nearestOnSegment,
  nearestWall,
  nextId,
  openingOnWall,
  pointInPoly,
  polyArea,
  polyBBox,
  r3,
  rectToPoly,
  rpt,
  segmentOnWall,
  setBBox,
  translatePoly,
} from './geometry'

export type Wall = Space['walls'][number]
export type Opening = Space['openings'][number]
export type Fixture = Space['fixtures'][number]
export type Zone = Space['zones'][number]
export type Lane = Space['service_points'][number]['lanes'][number]

export type Tool =
  | 'select'
  | 'wall'
  | 'door'
  | 'shelf'
  | 'counter'
  | 'table'
  | 'barrier'
  | 'entry'
  | 'passage'
  | 'queue'
  | 'checkout'
  | 'self_checkout'

export type RectTool = 'shelf' | 'counter' | 'table' | 'barrier' | 'entry' | 'passage' | 'queue'

/** What each rectangle tool makes, and the size a plain tap gives (metres). */
export const RECT_TOOLS: Record<RectTool, { type: 'fixture' | 'zone'; kind: string; label: string; idPrefix: string; w: number; h: number }> = {
  shelf: { type: 'fixture', kind: 'shelf', label: 'Shelf', idPrefix: 'shelf', w: 2, h: 0.6 },
  counter: { type: 'fixture', kind: 'counter', label: 'Counter', idPrefix: 'counter', w: 1.6, h: 0.7 },
  table: { type: 'fixture', kind: 'table', label: 'Table', idPrefix: 'table', w: 1.2, h: 0.8 },
  barrier: { type: 'fixture', kind: 'barrier', label: 'Barrier', idPrefix: 'barrier', w: 2, h: 0.3 },
  entry: { type: 'zone', kind: 'entry', label: 'Entrance area', idPrefix: 'entry', w: 3, h: 1.5 },
  passage: { type: 'zone', kind: 'passage', label: 'Walkway', idPrefix: 'passage', w: 6, h: 2 },
  queue: { type: 'zone', kind: 'queue', label: 'Queue area', idPrefix: 'queue', w: 4, h: 2.5 },
}
export const isRectTool = (t: Tool): t is RectTool => t in RECT_TOOLS

export const FIXTURE_KINDS: Fixture['kind'][] = ['shelf', 'table', 'counter', 'store', 'barrier']
export const ZONE_KINDS: Zone['kind'][] = ['entry', 'passage', 'queue', 'service', 'open']
export const FIXTURE_WORDS: Record<Fixture['kind'], string> = { shelf: 'Shelf', table: 'Table', counter: 'Counter', store: 'Store room', barrier: 'Barrier' }
export const ZONE_WORDS: Record<Zone['kind'], string> = {
  entry: 'Entrance area',
  passage: 'Walkway',
  queue: 'Queue area',
  service: 'Service area',
  open: 'Shop floor',
}

export type SelKind = 'wall' | 'opening' | 'fixture' | 'zone' | 'lane'
/** wall / opening: key is the array index as text; fixture / zone / lane: the id. */
export interface Sel {
  kind: SelKind
  key: string
}
export const sameSel = (a: Sel | null, b: Sel | null): boolean => !!a && !!b && a.kind === b.kind && a.key === b.key

export const WALL_T = 0.25
export const DOOR_W = 1.2
export const CHECKOUTS_ID = 'checkouts'

// ---------------------------------------------------------------------------------------------
// Construction
// ---------------------------------------------------------------------------------------------

export function blankSpace(name: string, w: number, d: number): Space {
  const t = WALL_T
  return {
    id: '',
    name,
    width_m: w,
    depth_m: d,
    assumed_dimensions: false,
    walls: [
      { a: [0, 0], b: [w, 0], thickness_m: t },
      { a: [w, 0], b: [w, d], thickness_m: t },
      { a: [w, d], b: [0, d], thickness_m: t },
      { a: [0, d], b: [0, 0], thickness_m: t },
    ],
    openings: [],
    fixtures: [],
    zones: [],
    service_points: [],
    cameras: [],
  }
}

export const allLanes = (s: Space): Lane[] => s.service_points.flatMap((p) => p.lanes)
export const laneKind = (l: Lane): CheckoutKind => l.kind ?? 'staffed'
const LANE_KINDS: string[] = ['staffed', 'self_checkout', 'kiosk', 'registration', 'ticket_check', 'clinic_desk', 'food_stall']
const DEFAULT_LABEL = /^(Checkout|Self-checkout) \d+$/

export const defaultLaneLabel = (kind: CheckoutKind, n: number): string => `${kind === 'self_checkout' ? 'Self-checkout' : 'Checkout'} ${n}`

/** Number default-named checkouts in order (Checkout 1.., Self-checkout 1..); custom names stay. */
export function relabelLanes(s: Space): Space {
  const count: Partial<Record<CheckoutKind, number>> = {}
  return {
    ...s,
    service_points: s.service_points.map((p) => ({
      ...p,
      lanes: p.lanes.map((l) => {
        const k = laneKind(l)
        const n = (count[k] = (count[k] ?? 0) + 1)
        return !l.label || DEFAULT_LABEL.test(l.label) ? { ...l, label: defaultLaneLabel(k, n) } : l
      }),
    })),
  }
}

export function laneLabel(l: Lane): string {
  return l.label || l.id
}

export function addLane(s: Space, pos: Pt, kind: CheckoutKind): { space: Space; sel: Sel } {
  const ids = allLanes(s).map((l) => l.id)
  let n = 1
  while (ids.includes(`c${n}`)) n++
  const lane: Lane = { id: `c${n}`, pos: rpt(pos), kind }
  const has = s.service_points.some((p) => p.id === CHECKOUTS_ID)
  const sps = has
    ? s.service_points.map((p) => (p.id === CHECKOUTS_ID ? { ...p, lanes: [...p.lanes, lane] } : p))
    : [...s.service_points, { id: CHECKOUTS_ID, label: 'Checkouts', lanes: [lane] }]
  return { space: relabelLanes({ ...s, service_points: sps }), sel: { kind: 'lane', key: lane.id } }
}

export function addRect(s: Space, tool: RectTool, r: Rect): { space: Space; sel: Sel } {
  const def = RECT_TOOLS[tool]
  const poly = rectToPoly(r)
  if (def.type === 'fixture') {
    const id = nextId(def.idPrefix, s.fixtures.map((f) => f.id))
    const n = id.split('-').pop()
    const f: Fixture = { id, kind: def.kind as Fixture['kind'], label: `${def.label} ${n}`, poly }
    return { space: { ...s, fixtures: [...s.fixtures, f] }, sel: { kind: 'fixture', key: id } }
  }
  const first = !s.zones.some((z) => z.kind === def.kind)
  const id = first && !s.zones.some((z) => z.id === def.idPrefix) ? def.idPrefix : nextId(def.idPrefix, s.zones.map((z) => z.id))
  const same = s.zones.filter((z) => z.kind === def.kind).length
  const z: Zone = { id, kind: def.kind as Zone['kind'], label: same === 0 ? def.label : `${def.label} ${same + 1}`, poly }
  return { space: { ...s, zones: [...s.zones, z] }, sel: { kind: 'zone', key: id } }
}

/** Add a chain of wall segments through pts. */
export function addWalls(s: Space, pts: Pt[]): Space {
  const out: Wall[] = []
  for (let i = 1; i < pts.length; i++) if (dist(pts[i - 1], pts[i]) > 0.05) out.push({ a: rpt(pts[i - 1]), b: rpt(pts[i]), thickness_m: WALL_T })
  return out.length ? { ...s, walls: [...s.walls, ...out] } : s
}

/** Remove the wall parts under a door so people can walk through. Windows leave the wall. */
function cutForOpening(walls: Wall[], o: Opening): Wall[] {
  if (o.kind !== 'door') return walls
  return walls.flatMap((w) => (segmentOnWall(w, o.a, o.b) ? cutWall(w, o.a, o.b).map((p) => ({ ...w, ...p })) : [w]))
}

/** Put the wall back where a door was (when no wall covers that span any more). */
function fillForOpening(walls: Wall[], o: Opening): Wall[] {
  if (o.kind !== 'door') return walls
  if (walls.some((w) => segmentOnWall(w, o.a, o.b))) return walls
  return mergeWalls([...walls, { a: o.a, b: o.b, thickness_m: WALL_T }])
}

export function addOpening(s: Space, o: Opening): { space: Space; sel: Sel } {
  const walls = cutForOpening(s.walls, o)
  const openings = [...s.openings, o]
  return { space: { ...s, walls, openings }, sel: { kind: 'opening', key: String(openings.length - 1) } }
}

export function removeOpening(s: Space, i: number): Space {
  const o = s.openings[i]
  if (!o) return s
  return { ...s, walls: fillForOpening(s.walls, o), openings: s.openings.filter((_, k) => k !== i) }
}

/** Move opening i so its centre lands near p on the closest wall (width kept). */
export function moveOpening(s: Space, i: number, p: Pt, step = 0, width?: number): Space {
  const o = s.openings[i]
  if (!o) return s
  const walls = fillForOpening(s.walls, o)
  const hit = nearestWall(walls, p, 1.6)
  if (!hit) return s
  const span = openingOnWall(walls[hit.index], hit.q, width ?? dist(o.a, o.b), step)
  if (!span) return s
  const moved: Opening = { ...o, a: span.a, b: span.b }
  const cut = cutForOpening(walls, moved)
  const openings = s.openings.map((x, k) => (k === i ? moved : x))
  return { ...s, walls: cut, openings }
}

export const openingCentre = (o: Opening): Pt => [(o.a[0] + o.b[0]) / 2, (o.a[1] + o.b[1]) / 2]

// ---------------------------------------------------------------------------------------------
// Selection helpers
// ---------------------------------------------------------------------------------------------

export function selExists(s: Space, sel: Sel | null): boolean {
  if (!sel) return false
  switch (sel.kind) {
    case 'wall':
      return !!s.walls[Number(sel.key)]
    case 'opening':
      return !!s.openings[Number(sel.key)]
    case 'fixture':
      return s.fixtures.some((f) => f.id === sel.key)
    case 'zone':
      return s.zones.some((z) => z.id === sel.key)
    case 'lane':
      return allLanes(s).some((l) => l.id === sel.key)
  }
}

export function selPoly(s: Space, sel: Sel): Pt[] | null {
  if (sel.kind === 'fixture') return s.fixtures.find((f) => f.id === sel.key)?.poly ?? null
  if (sel.kind === 'zone') return s.zones.find((z) => z.id === sel.key)?.poly ?? null
  return null
}

export function setSelPoly(s: Space, sel: Sel, poly: Pt[]): Space {
  if (sel.kind === 'fixture') return { ...s, fixtures: s.fixtures.map((f) => (f.id === sel.key ? { ...f, poly } : f)) }
  if (sel.kind === 'zone') return { ...s, zones: s.zones.map((z) => (z.id === sel.key ? { ...z, poly } : z)) }
  return s
}

/** Bounding box of the selected item. */
export function selBBox(s: Space, sel: Sel): Rect | null {
  switch (sel.kind) {
    case 'wall': {
      const w = s.walls[Number(sel.key)]
      return w ? polyBBox([w.a, w.b]) : null
    }
    case 'opening': {
      const o = s.openings[Number(sel.key)]
      return o ? polyBBox([o.a, o.b]) : null
    }
    case 'lane': {
      const l = allLanes(s).find((x) => x.id === sel.key)
      return l ? { x: l.pos[0], y: l.pos[1], w: 0, h: 0 } : null
    }
    default: {
      const p = selPoly(s, sel)
      return p ? polyBBox(p) : null
    }
  }
}

/** Move the selected item by (dx, dy) metres. Openings slide along walls via moveOpening instead. */
export function moveSel(s: Space, sel: Sel, dx: number, dy: number, step = 0): Space {
  switch (sel.kind) {
    case 'wall':
      return { ...s, walls: s.walls.map((w, i) => (i === Number(sel.key) ? { ...w, a: rpt([w.a[0] + dx, w.a[1] + dy]), b: rpt([w.b[0] + dx, w.b[1] + dy]) } : w)) }
    case 'opening': {
      const o = s.openings[Number(sel.key)]
      if (!o) return s
      const c = openingCentre(o)
      return moveOpening(s, Number(sel.key), [c[0] + dx, c[1] + dy], step)
    }
    case 'lane':
      return {
        ...s,
        service_points: s.service_points.map((p) => ({ ...p, lanes: p.lanes.map((l) => (l.id === sel.key ? { ...l, pos: rpt([l.pos[0] + dx, l.pos[1] + dy]) } : l)) })),
      }
    default: {
      const p = selPoly(s, sel)
      return p ? setSelPoly(s, sel, translatePoly(p, dx, dy)) : s
    }
  }
}

export function deleteSel(s: Space, sel: Sel): Space {
  switch (sel.kind) {
    case 'wall':
      return { ...s, walls: s.walls.filter((_, i) => i !== Number(sel.key)) }
    case 'opening':
      return removeOpening(s, Number(sel.key))
    case 'fixture':
      return { ...s, fixtures: s.fixtures.filter((f) => f.id !== sel.key) }
    case 'zone':
      return { ...s, zones: s.zones.filter((z) => z.id !== sel.key) }
    case 'lane': {
      const sps = s.service_points.map((p) => ({ ...p, lanes: p.lanes.filter((l) => l.id !== sel.key) })).filter((p) => p.lanes.length > 0)
      return relabelLanes({ ...s, service_points: sps })
    }
  }
}

export function duplicateSel(s: Space, sel: Sel): { space: Space; sel: Sel } | null {
  const off = 0.5
  switch (sel.kind) {
    case 'wall': {
      const w = s.walls[Number(sel.key)]
      if (!w) return null
      const walls = [...s.walls, { ...w, a: rpt([w.a[0] + off, w.a[1] + off]), b: rpt([w.b[0] + off, w.b[1] + off]) }]
      return { space: { ...s, walls }, sel: { kind: 'wall', key: String(walls.length - 1) } }
    }
    case 'fixture': {
      const f = s.fixtures.find((x) => x.id === sel.key)
      if (!f) return null
      const prefix = f.id.replace(/-\d+$/, '') || f.kind
      const id = nextId(prefix, s.fixtures.map((x) => x.id))
      const n = id.split('-').pop()
      const label = /\d+$/.test(f.label) ? f.label.replace(/\d+$/, n ?? '') : `${f.label} ${n}`
      return { space: { ...s, fixtures: [...s.fixtures, { ...f, id, label, poly: translatePoly(f.poly, off, off) }] }, sel: { kind: 'fixture', key: id } }
    }
    case 'zone': {
      const z = s.zones.find((x) => x.id === sel.key)
      if (!z) return null
      const id = nextId(z.id.replace(/-\d+$/, '') || z.kind, s.zones.map((x) => x.id))
      return { space: { ...s, zones: [...s.zones, { ...z, id, label: `${z.label} copy`, poly: translatePoly(z.poly, off, off) }] }, sel: { kind: 'zone', key: id } }
    }
    case 'lane': {
      const l = allLanes(s).find((x) => x.id === sel.key)
      return l ? addLane(s, [l.pos[0] + off, l.pos[1] + off], laneKind(l)) : null
    }
    default:
      return null
  }
}

/** Change the plan size: points sitting on the old right / bottom edge follow it (the outer walls stay on the boundary). */
export function resizePlan(s: Space, w: number, d: number): Space {
  const mp = (p: Pt): Pt => [p[0] === s.width_m ? w : p[0], p[1] === s.depth_m ? d : p[1]]
  return {
    ...s,
    width_m: w,
    depth_m: d,
    walls: s.walls.map((x) => ({ ...x, a: mp(x.a), b: mp(x.b) })),
    openings: s.openings.map((x) => ({ ...x, a: mp(x.a), b: mp(x.b) })),
    zones: s.zones.map((x) => ({ ...x, poly: x.poly.map(mp) })),
    fixtures: s.fixtures.map((x) => ({ ...x, poly: x.poly.map(mp) })),
  }
}

// ---------------------------------------------------------------------------------------------
// Hit testing
// ---------------------------------------------------------------------------------------------

function edgeDist(p: Pt, poly: Pt[]): number {
  let m = Infinity
  for (let i = 0; i < poly.length; i++) m = Math.min(m, nearestOnSegment(p, poly[i], poly[(i + 1) % poly.length]).d)
  return m
}

/** Which item is at p? `tol` is the touch tolerance in metres (about 10 px). Small things win over big ones. */
export function hitTest(s: Space, p: Pt, tol: number): Sel | null {
  let best: { sel: Sel; d: number } | null = null
  for (const l of allLanes(s)) {
    const d = dist(p, l.pos)
    if (d <= Math.max(0.35, tol * 1.2)) return { kind: 'lane', key: l.id }
  }
  for (let i = s.openings.length - 1; i >= 0; i--) {
    const o = s.openings[i]
    const h = nearestOnSegment(p, o.a, o.b)
    if (h.d <= Math.max(0.2, tol * 0.9) && (!best || h.d < best.d)) best = { sel: { kind: 'opening', key: String(i) }, d: h.d }
  }
  if (best) return best.sel
  for (let i = s.walls.length - 1; i >= 0; i--) {
    const w = s.walls[i]
    const h = nearestOnSegment(p, w.a, w.b)
    const reach = Math.max(w.thickness_m / 2, tol * 0.8)
    if (h.d <= reach && (!best || h.d < best.d)) best = { sel: { kind: 'wall', key: String(i) }, d: h.d }
  }
  if (best) return best.sel
  for (let i = s.fixtures.length - 1; i >= 0; i--) {
    const f = s.fixtures[i]
    if (pointInPoly(p, f.poly) || edgeDist(p, f.poly) <= tol * 0.6) return { kind: 'fixture', key: f.id }
  }
  let zone: { id: string; area: number } | null = null
  for (const z of s.zones) {
    if (!pointInPoly(p, z.poly)) continue
    const area = polyArea(z.poly)
    if (!zone || area < zone.area) zone = { id: z.id, area }
  }
  return zone ? { kind: 'zone', key: zone.id } : null
}

// ---------------------------------------------------------------------------------------------
// Handles (resize / vertex) for the selected item
// ---------------------------------------------------------------------------------------------

export interface Handle {
  id: string
  p: Pt
  /** rect handles: which edges move */
  hx?: -1 | 0 | 1
  hy?: -1 | 0 | 1
  /** vertex / wall-end handles: index of the point */
  vi?: number
}

export function handlesFor(s: Space, sel: Sel | null): Handle[] {
  if (!sel) return []
  if (sel.kind === 'wall') {
    const w = s.walls[Number(sel.key)]
    return w
      ? [
          { id: 'a', p: w.a, vi: 0 },
          { id: 'b', p: w.b, vi: 1 },
        ]
      : []
  }
  const poly = selPoly(s, sel)
  if (!poly) return []
  if (isRectPoly(poly)) {
    const b = polyBBox(poly)
    const xs = [b.x, b.x + b.w / 2, b.x + b.w]
    const ys = [b.y, b.y + b.h / 2, b.y + b.h]
    const out: Handle[] = []
    for (let iy = 0; iy < 3; iy++)
      for (let ix = 0; ix < 3; ix++) {
        if (ix === 1 && iy === 1) continue
        out.push({ id: `r${ix}${iy}`, p: [xs[ix], ys[iy]], hx: (ix - 1) as -1 | 0 | 1, hy: (iy - 1) as -1 | 0 | 1 })
      }
    return out
  }
  return poly.map((p, vi) => ({ id: `v${vi}`, p, vi }))
}

/** Drag a handle to p (already snapped). */
export function dragHandle(s: Space, sel: Sel, h: Handle, p: Pt, minSize = 0.1): Space {
  if (sel.kind === 'wall') {
    return { ...s, walls: s.walls.map((w, i) => (i === Number(sel.key) ? (h.vi === 0 ? { ...w, a: rpt(p) } : { ...w, b: rpt(p) }) : w)) }
  }
  const poly = selPoly(s, sel)
  if (!poly) return s
  if (h.hx !== undefined && h.hy !== undefined) {
    const b = polyBBox(poly)
    let x0 = b.x
    let x1 = b.x + b.w
    let y0 = b.y
    let y1 = b.y + b.h
    if (h.hx < 0) x0 = Math.min(p[0], x1 - minSize)
    if (h.hx > 0) x1 = Math.max(p[0], x0 + minSize)
    if (h.hy < 0) y0 = Math.min(p[1], y1 - minSize)
    if (h.hy > 0) y1 = Math.max(p[1], y0 + minSize)
    return setSelPoly(s, sel, setBBox(poly, { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }))
  }
  return setSelPoly(s, sel, poly.map((q, i) => (i === h.vi ? rpt(p) : q)))
}

// ---------------------------------------------------------------------------------------------
// Import / validation
// ---------------------------------------------------------------------------------------------

const isNum = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v)
const isPt = (v: unknown): v is Pt => Array.isArray(v) && v.length === 2 && isNum(v[0]) && isNum(v[1])
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : [])

/** Check an imported / fetched plan has the shape of a Space and tidy it. Returns a plain-words problem when it cannot be used. */
export function normaliseSpace(raw: unknown): { space: Space } | { error: string } {
  if (!raw || typeof raw !== 'object') return { error: 'That file is not a floor plan (expected a JSON object).' }
  const o = raw as Record<string, unknown>
  const bad = (what: string) => ({ error: `That file is not a valid floor plan: ${what}.` })
  const walls: Wall[] = []
  for (const w of arr(o.walls)) {
    const q = w as Record<string, unknown>
    if (!q || !isPt(q.a) || !isPt(q.b)) return bad('a wall has no start and end point')
    walls.push({ a: rpt(q.a), b: rpt(q.b), thickness_m: isNum(q.thickness_m) && q.thickness_m > 0 ? q.thickness_m : WALL_T })
  }
  const openings: Opening[] = []
  for (const w of arr(o.openings)) {
    const q = w as Record<string, unknown>
    if (!q || !isPt(q.a) || !isPt(q.b)) return bad('a door or window has no start and end point')
    openings.push({ kind: q.kind === 'window' ? 'window' : 'door', a: rpt(q.a), b: rpt(q.b), ...(typeof q.label === 'string' ? { label: q.label } : {}) })
  }
  const usedF = new Set<string>()
  const fixtures: Fixture[] = []
  for (const w of arr(o.fixtures)) {
    const q = w as Record<string, unknown>
    if (!q || !Array.isArray(q.poly) || q.poly.length < 3 || !q.poly.every(isPt)) return bad('a shelf, table or counter has fewer than 3 points')
    const kind = FIXTURE_KINDS.includes(q.kind as Fixture['kind']) ? (q.kind as Fixture['kind']) : 'shelf'
    let id = typeof q.id === 'string' && q.id && !usedF.has(q.id) ? q.id : nextId(kind, usedF)
    if (usedF.has(id)) id = nextId(kind, usedF)
    usedF.add(id)
    fixtures.push({ id, kind, label: typeof q.label === 'string' && q.label ? q.label : id, poly: (q.poly as Pt[]).map(rpt) })
  }
  const usedZ = new Set<string>()
  const zones: Zone[] = []
  for (const w of arr(o.zones)) {
    const q = w as Record<string, unknown>
    if (!q || !Array.isArray(q.poly) || q.poly.length < 3 || !q.poly.every(isPt)) return bad('an area has fewer than 3 points')
    const kind = ZONE_KINDS.includes(q.kind as Zone['kind']) ? (q.kind as Zone['kind']) : 'open'
    let id = typeof q.id === 'string' && q.id && !usedZ.has(q.id) ? q.id : nextId(kind, usedZ)
    if (usedZ.has(id)) id = nextId(kind, usedZ)
    usedZ.add(id)
    zones.push({ id, kind, label: typeof q.label === 'string' && q.label ? q.label : ZONE_WORDS[kind], poly: (q.poly as Pt[]).map(rpt) })
  }
  const usedL = new Set<string>()
  const sps: Space['service_points'] = []
  for (const w of arr(o.service_points)) {
    const q = w as Record<string, unknown>
    if (!q || typeof q !== 'object') return bad('a checkout group is malformed')
    const lanes: Lane[] = []
    for (const lw of arr(q.lanes)) {
      const l = lw as Record<string, unknown>
      if (!l || !isPt(l.pos)) return bad('a checkout has no position')
      let id = typeof l.id === 'string' && l.id && !usedL.has(l.id) ? l.id : ''
      if (!id) {
        let n = 1
        while (usedL.has(`c${n}`)) n++
        id = `c${n}`
      }
      usedL.add(id)
      lanes.push({ id, pos: rpt(l.pos), ...(typeof l.kind === 'string' && LANE_KINDS.includes(l.kind) ? { kind: l.kind as CheckoutKind } : {}), ...(typeof l.label === 'string' && l.label ? { label: l.label } : {}) })
    }
    const id = typeof q.id === 'string' && q.id ? q.id : CHECKOUTS_ID
    sps.push({ id, label: typeof q.label === 'string' && q.label ? q.label : id, lanes })
  }
  const cameras: Space['cameras'] = []
  for (const w of arr(o.cameras)) {
    const c = w as Record<string, unknown>
    if (c && isPt(c.pos) && typeof c.id === 'string') cameras.push({ id: c.id, pos: c.pos, dir_deg: isNum(c.dir_deg) ? c.dir_deg : 0, fov_deg: isNum(c.fov_deg) ? c.fov_deg : 80, range_m: isNum(c.range_m) ? c.range_m : 12 })
  }
  const all: Pt[] = [...walls.flatMap((w) => [w.a, w.b]), ...fixtures.flatMap((f) => f.poly), ...zones.flatMap((z) => z.poly)]
  const bb = polyBBox(all.length ? all : [[0, 0]])
  const width = isNum(o.width_m) && o.width_m > 0 ? o.width_m : r3(Math.ceil(bb.x + bb.w))
  const depth = isNum(o.depth_m) && o.depth_m > 0 ? o.depth_m : r3(Math.ceil(bb.y + bb.h))
  if (!isNum(width) || width < 1 || width > 1000 || depth < 1 || depth > 1000) return bad('the plan size is missing or out of range')
  const space: Space = {
    id: typeof o.id === 'string' ? o.id : '',
    name: typeof o.name === 'string' && o.name.trim() ? o.name : 'Imported floor plan',
    width_m: width,
    depth_m: depth,
    assumed_dimensions: o.assumed_dimensions === true,
    walls,
    openings,
    fixtures,
    zones,
    service_points: sps.filter((p) => p.lanes.length > 0),
    cameras,
  }
  return { space: relabelLanes(space) }
}

// ---------------------------------------------------------------------------------------------
// History (undo / redo)
// ---------------------------------------------------------------------------------------------

export const HISTORY_LIMIT = 200

export interface History {
  past: Space[]
  present: Space
  future: Space[]
}

export type HistAction = { t: 'commit'; s: Space } | { t: 'undo' } | { t: 'redo' } | { t: 'reset'; s: Space }

export function historyReduce(h: History, a: HistAction): History {
  switch (a.t) {
    case 'commit':
      if (a.s === h.present) return h
      return { past: [...h.past, h.present].slice(-HISTORY_LIMIT), present: a.s, future: [] }
    case 'undo':
      if (h.past.length === 0) return h
      return { past: h.past.slice(0, -1), present: h.past[h.past.length - 1], future: [h.present, ...h.future] }
    case 'redo':
      if (h.future.length === 0) return h
      return { past: [...h.past, h.present], present: h.future[0], future: h.future.slice(1) }
    case 'reset':
      return { past: [], present: a.s, future: [] }
  }
}
