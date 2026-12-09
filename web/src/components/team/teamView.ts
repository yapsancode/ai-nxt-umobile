import type { Task, TeamMember } from '../../api/types'
import type { TaskPin, TeamMarker } from '../FloorPlan'
import { cardState, taskPin } from './places'

/** Floor-view extras: a marker for each person whose spot is known, a pin for each open task with one. */
export function teamView(members: TeamMember[] | null, tasks: Task[]): { team: TeamMarker[]; pins: TaskPin[] } {
  const team: TeamMarker[] = (members ?? [])
    .filter((m) => m.location && Number.isFinite(m.location.x) && Number.isFinite(m.location.y))
    .map((m) => ({ id: String(m.id), name: m.name, x: m.location!.x, y: m.location!.y, status: m.status }))
  const pins: TaskPin[] = []
  for (const t of tasks) {
    const st = cardState(t)
    const p = taskPin(t)
    if (!p || (st !== 'sent' && st !== 'accepted' && st !== 'on_way')) continue
    pins.push({ x: p.x, y: p.y, label: p.label, state: st })
  }
  return { team, pins }
}
