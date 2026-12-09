// Small shared state for the Network layer: on/off per page, the open device card, and the batch pulse.
import { useSyncExternalStore } from 'react'

export type NetScope = 'live' | 'sim'

/** Live shows the layer by default, Simulate does not. */
const on: Record<NetScope, boolean> = { live: true, sim: false }
let selected: string | null = null
let pulse = 0
const subs = new Set<() => void>()
const emit = () => subs.forEach((f) => f())
const sub = (f: () => void) => {
  subs.add(f)
  return () => void subs.delete(f)
}

export const getNetOn = (s: NetScope) => on[s]
export function setNetOn(s: NetScope, v: boolean): void {
  if (on[s] === v) return
  on[s] = v
  if (!v) selected = null
  emit()
}
export const useNetOn = (s: NetScope) => useSyncExternalStore(sub, () => on[s], () => on[s])

export function selectDevice(id: string | null): void {
  if (selected === id) return
  selected = id
  emit()
}
export const useSelected = () => useSyncExternalStore(sub, () => selected, () => selected)

// One pulse per record batch: the edge box sends a batch about every 2.4 s. Timer-driven (no rAF),
// 8 steps a second, only while something is watching.
const BATCH_MS = 2400
let timer: number | undefined
let watchers = 0
const pulseSub = (f: () => void) => {
  const unsub = sub(f)
  if (++watchers === 1) {
    timer = window.setInterval(() => {
      pulse = (Date.now() % BATCH_MS) / BATCH_MS
      emit()
    }, 125)
  }
  return () => {
    unsub()
    if (--watchers === 0) window.clearInterval(timer)
  }
}
/** 0..1 position of the travelling pulse. */
export const usePulse = () => useSyncExternalStore(pulseSub, () => pulse, () => 0)
