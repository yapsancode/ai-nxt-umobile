// Client-side pre-check of a floor plan: the obvious rules, so the checklist works before (or without) the server check.
import type { Space } from '../../api/types'
import { type Pt, pointInPoly, polyArea } from './geometry'
import { type Sel, allLanes, laneKind, laneLabel } from './model'

export interface CheckRow {
  id: string
  ok: boolean
  /** What the owner reads. */
  text: string
  /** Item to select when the row is clicked. */
  sel?: Sel | null
}

export interface Precheck {
  rows: CheckRow[]
  /** Blocking problems (rows that are not ok). */
  errors: CheckRow[]
  warnings: CheckRow[]
}

const EPS = 0.02

function outside(s: Space, p: Pt): boolean {
  return p[0] < -EPS || p[1] < -EPS || p[0] > s.width_m + EPS || p[1] > s.depth_m + EPS
}

export function precheck(s: Space): Precheck {
  const walk = s.zones.find((z) => z.kind === 'passage')
  const queue = s.zones.find((z) => z.kind === 'queue')
  const entry = s.zones.find((z) => z.kind === 'entry')
  const door = s.openings.findIndex((o) => o.kind === 'door')
  const lanes = allLanes(s)
  const staffed = lanes.filter((l) => laneKind(l) === 'staffed').length
  const selfC = lanes.length - staffed

  const rows: CheckRow[] = []
  rows.push({
    id: 'walkway',
    ok: !!walk,
    text: walk ? 'Walkway marked' : 'Add a walkway: mark where people walk past the checkouts.',
    sel: walk ? { kind: 'zone', key: walk.id } : null,
  })
  rows.push({
    id: 'queue',
    ok: !!queue,
    text: queue ? 'Queue area marked' : 'Add a queue area: mark where the line forms.',
    sel: queue ? { kind: 'zone', key: queue.id } : null,
  })
  rows.push({
    id: 'entrance',
    ok: !!entry || door >= 0,
    text: entry ? 'Entrance area marked' : door >= 0 ? 'Entrance: a door is placed' : 'Add an entrance: draw an entrance area or place a door.',
    sel: entry ? { kind: 'zone', key: entry.id } : door >= 0 ? { kind: 'opening', key: String(door) } : null,
  })
  rows.push({
    id: 'checkouts',
    ok: lanes.length >= 1,
    text:
      lanes.length >= 1
        ? `${staffed} checkout${staffed === 1 ? '' : 's'}${selfC ? ` + ${selfC} self-checkout${selfC === 1 ? '' : 's'}` : ''}`
        : 'Add at least one checkout: tap where the customer stands to pay.',
    sel: lanes.length ? { kind: 'lane', key: lanes[0].id } : null,
  })

  // size and everything inside the plan
  const sizeOk = s.width_m >= 4 && s.width_m <= 200 && s.depth_m >= 4 && s.depth_m <= 200
  rows.push({ id: 'size', ok: sizeOk, text: sizeOk ? `Plan size ${s.width_m} × ${s.depth_m} m` : 'The plan must be between 4 and 200 m on each side.' })

  let outSel: Sel | null = null
  const note = (sel: Sel) => {
    if (!outSel) outSel = sel
  }
  s.walls.forEach((w, i) => (outside(s, w.a) || outside(s, w.b) ? note({ kind: 'wall', key: String(i) }) : 0))
  s.openings.forEach((o, i) => (outside(s, o.a) || outside(s, o.b) ? note({ kind: 'opening', key: String(i) }) : 0))
  s.fixtures.forEach((f) => (f.poly.some((p) => outside(s, p)) ? note({ kind: 'fixture', key: f.id }) : 0))
  s.zones.forEach((z) => (z.poly.some((p) => outside(s, p)) ? note({ kind: 'zone', key: z.id }) : 0))
  lanes.forEach((l) => (outside(s, l.pos) ? note({ kind: 'lane', key: l.id }) : 0))
  rows.push({ id: 'inside', ok: !outSel, text: outSel ? 'Something sticks out of the plan: move it inside.' : 'Everything is inside the plan', sel: outSel })

  const tiny = s.zones.find((z) => z.poly.length < 3 || polyArea(z.poly) <= 0.5)
  if (tiny) rows.push({ id: 'tiny', ok: false, text: `${tiny.label} is too small (needs more than 0.5 m²).`, sel: { kind: 'zone', key: tiny.id } })

  const warnings: CheckRow[] = []
  for (const l of lanes) {
    const solid = s.fixtures.find((f) => f.kind !== 'barrier' && pointInPoly(l.pos, f.poly))
    if (solid) warnings.push({ id: `solid-${l.id}`, ok: true, text: `${laneLabel(l)} stands inside ${solid.label}.`, sel: { kind: 'lane', key: l.id } })
    else if (queue && !pointInPoly(l.pos, queue.poly) && lanes.length > 0) {
      // the line forms from the checkout toward the queue area: flag a checkout very far from it
      const cx = queue.poly.reduce((a, p) => a + p[0], 0) / queue.poly.length
      const cy = queue.poly.reduce((a, p) => a + p[1], 0) / queue.poly.length
      if (Math.hypot(l.pos[0] - cx, l.pos[1] - cy) > 15) warnings.push({ id: `far-${l.id}`, ok: true, text: `${laneLabel(l)} is far from the queue area.`, sel: { kind: 'lane', key: l.id } })
    }
  }
  if (walk && s.zones.length > 0 && !s.fixtures.some((f) => f.kind === 'counter') && lanes.length > 0)
    warnings.push({ id: 'no-counter', ok: true, text: 'No counter drawn: checkouts will show as bare points.', sel: null })

  return { rows, errors: rows.filter((r) => !r.ok), warnings }
}

/** Find the item a server message talks about by looking for an item's label in the text ("Checkout 3 is 0.2 m from a shelf"). */
export function selForMessage(s: Space, msg: string): Sel | null {
  const m = msg.toLowerCase()
  const cands: { sel: Sel; label: string }[] = []
  for (const l of allLanes(s)) cands.push({ sel: { kind: 'lane', key: l.id }, label: laneLabel(l).toLowerCase() })
  for (const f of s.fixtures) cands.push({ sel: { kind: 'fixture', key: f.id }, label: f.label.toLowerCase() })
  for (const z of s.zones) cands.push({ sel: { kind: 'zone', key: z.id }, label: z.label.toLowerCase() })
  s.openings.forEach((o, i) => o.label && cands.push({ sel: { kind: 'opening', key: String(i) }, label: o.label.toLowerCase() }))
  // longest label first so "Self-checkout 1" wins over "Checkout 1"
  cands.sort((a, b) => b.label.length - a.label.length)
  for (const c of cands) {
    if (c.label.length < 3) continue
    const at = m.indexOf(c.label)
    if (at < 0) continue
    const after = m[at + c.label.length]
    if (after && /[0-9]/.test(after)) continue // "Checkout 1" inside "Checkout 10"
    return c.sel
  }
  if (/walkway|passage/.test(m)) {
    const z = s.zones.find((q) => q.kind === 'passage')
    if (z) return { kind: 'zone', key: z.id }
  }
  if (/queue/.test(m)) {
    const z = s.zones.find((q) => q.kind === 'queue')
    if (z) return { kind: 'zone', key: z.id }
  }
  return null
}
