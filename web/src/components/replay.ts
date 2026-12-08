import { useCallback, useMemo } from 'react'
import type { PlanRun, PlanSample } from '../api/types'
import { dotsFromSample, type Dot } from './FloorPlan'

interface Match {
  map: Int32Array // index in B for each person in A, or -1
  newB: number[] // people in B with no partner in A
}

/** Plan samples carry no ids: pair people in two neighbouring samples by distance (and kind) so they glide instead of jumping. */
function buildMatch(a: PlanSample, b: PlanSample): Match {
  const A = a.people
  const B = b.people
  const map = new Int32Array(A.length).fill(-1)
  const used = new Uint8Array(B.length)
  // same count and nobody jumps: the server kept its order
  if (A.length === B.length && A.every((p, i) => Math.hypot(p[0] - B[i][0], p[1] - B[i][1]) < 3.2)) {
    for (let i = 0; i < A.length; i++) map[i] = i
    return { map, newB: [] }
  }
  for (let i = 0; i < A.length; i++) {
    let best = -1
    let bd = 3.6
    for (let j = 0; j < B.length; j++) {
      if (used[j]) continue
      const d = Math.hypot(A[i][0] - B[j][0], A[i][1] - B[j][1]) + (A[i][2] === B[j][2] ? 0 : 1.2)
      if (d < bd) {
        bd = d
        best = j
      }
    }
    if (best >= 0) {
      map[i] = best
      used[best] = 1
    }
  }
  const newB: number[] = []
  for (let j = 0; j < B.length; j++) if (!used[j]) newB.push(j)
  return { map, newB }
}

/** Returns a function giving the dots at a fractional sample position (2 s per sample). */
export function useInterp(run: PlanRun): (pos: number) => Dot[] {
  const cache = useMemo(() => new Map<number, Match>(), [run])
  return useCallback(
    (pos: number): Dot[] => {
      const s = run.samples
      const i = Math.max(0, Math.min(s.length - 1, Math.floor(pos)))
      const f = Math.max(0, Math.min(1, pos - i))
      if (i >= s.length - 1 || f === 0) return dotsFromSample(s[i])
      let m = cache.get(i)
      if (!m) {
        m = buildMatch(s[i], s[i + 1])
        cache.set(i, m)
      }
      const da = dotsFromSample(s[i])
      const db = dotsFromSample(s[i + 1])
      const out: Dot[] = []
      da.forEach((d, k) => {
        const j = m.map[k]
        if (j >= 0) out.push({ x: d.x + (db[j].x - d.x) * f, y: d.y + (db[j].y - d.y) * f, k: f < 0.5 ? d.k : db[j].k })
        else if (f < 0.5) out.push(d)
      })
      if (f >= 0.5) for (const j of m.newB) out.push(db[j])
      return out
    },
    [run, cache],
  )
}
