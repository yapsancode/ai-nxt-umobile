import { isSelfService, type Place, type Space, type Task } from '../../api/types'
import { bbox } from '../../util'
import { venueWords } from '../../venueWords'

const centre = (poly: [number, number][]): { x: number; y: number } => {
  const b = bbox(poly)
  return { x: (b.x0 + b.x1) / 2, y: (b.y0 + b.y1) / 2 }
}

/** The floor's named places for the "I'm at ..." picker: checkouts, entrance, walkway (metres). */
export function namedPlaces(space: Space | null): Place[] {
  if (!space) return []
  const out: Place[] = []
  const w = venueWords(space)
  let n = 0
  let self = 0
  for (const sp of space.service_points) {
    for (const l of sp.lanes) {
      if (isSelfService(l.kind)) self++
      else n++
      const label = l.label ?? (l.kind === 'self_checkout' ? `Self-checkout ${self}` : l.kind === 'kiosk' ? `Kiosk ${self}` : `${w.Lane} ${n}`)
      out.push({ label, x: l.pos[0], y: l.pos[1] })
    }
  }
  const entry = space.zones.find((z) => z.kind === 'entry')
  if (entry) out.push({ label: 'Entrance', ...centre(entry.poly) })
  else {
    const door = space.openings.find((o) => o.kind === 'door')
    if (door) out.push({ label: door.label ?? 'Entrance', x: (door.a[0] + door.b[0]) / 2, y: (door.a[1] + door.b[1]) / 2 })
  }
  const pass = space.zones.find((z) => z.kind === 'passage')
  if (pass) out.push({ label: 'Walkway', ...centre(pass.poly) })
  return out
}

/** Where a task wants the person to go (nested or flat fields), or null. */
export function taskPin(t: Task): { x: number; y: number; label?: string } | null {
  if (t.pin && Number.isFinite(t.pin.x) && Number.isFinite(t.pin.y)) return t.pin
  if (typeof t.x === 'number' && typeof t.y === 'number') return { x: t.x, y: t.y, label: t.label }
  return null
}

/** The card state, from the new `state` field or the older `status`. */
export type CardState = 'sent' | 'accepted' | 'on_way' | 'done' | 'cant'
export function cardState(t: Task): CardState {
  if (t.state) return t.state
  return t.status === 'acknowledged' ? 'accepted' : t.status === 'declined' ? 'cant' : t.status
}

export const initials = (name: string) =>
  name
    .trim()
    .split(/\s+/)
    .slice(0, 2)
    .map((w) => w.charAt(0).toUpperCase())
    .join('') || '?'
