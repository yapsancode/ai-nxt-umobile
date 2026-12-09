import { useEffect, useState, useSyncExternalStore } from 'react'
import { api } from '../../api/client'
import type { Space, TeamMember, TeamSuggest } from '../../api/types'
import { bbox } from '../../util'

// One shared poll of GET /api/team for every component that wants the roster.
// null = this server has no roster (old build, solo, or the caller is not a manager): features hide themselves.
type State = { members: TeamMember[] | null; loaded: boolean }
let state: State = { members: null, loaded: false }
const subs = new Set<() => void>()
let timer: number | undefined

const emit = () => subs.forEach((f) => f())

function load() {
  api
    .team()
    .then((m) => {
      state = { members: m, loaded: true }
      emit()
    })
    .catch(() => {
      // a hiccup keeps what we had; the next poll tries again
      state = { members: state.members, loaded: true }
      emit()
    })
}

function subscribe(f: () => void) {
  subs.add(f)
  if (subs.size === 1) {
    load()
    timer = window.setInterval(load, 4000)
  }
  return () => {
    subs.delete(f)
    if (subs.size === 0) {
      window.clearInterval(timer)
      state = { members: null, loaded: false }
    }
  }
}

const get = () => state

/** The roster (null while unknown or unavailable) and a way to reload it now. */
export function useTeam(): { members: TeamMember[] | null; loaded: boolean; reload: () => void } {
  const s = useSyncExternalStore(subscribe, get, get)
  return { members: s.members, loaded: s.loaded, reload: load }
}

/** Where a new job would be needed: the centre of the first line area, else of the walkway. */
export function taskPoint(space: Space | null): { x: number; y: number } | null {
  if (!space) return null
  const z = space.zones.find((q) => q.kind === 'queue') ?? space.zones.find((q) => q.kind === 'passage')
  if (!z) return null
  const b = bbox(z.poly)
  return { x: (b.x0 + b.x1) / 2, y: (b.y0 + b.y1) / 2 }
}

/** The nearest free member for a point, refreshed with the roster. null = none or not available. */
export function useSuggest(point: { x: number; y: number } | null, members: TeamMember[] | null): TeamSuggest | null {
  const [sug, setSug] = useState<TeamSuggest | null>(null)
  const key = point ? `${point.x.toFixed(1)},${point.y.toFixed(1)}` : ''
  const sig = (members ?? []).map((m) => `${m.id}${m.status}${m.location?.label ?? ''}`).join('|')
  useEffect(() => {
    if (!point || members === null) {
      setSug(null)
      return
    }
    let dead = false
    api
      .teamSuggest(point.x, point.y)
      .then((s) => !dead && setSug(s && s.id !== undefined && s.id !== null ? s : null))
      .catch(() => !dead && setSug(null))
    return () => {
      dead = true
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed by the point and the roster's content
  }, [key, sig])
  return sug
}
