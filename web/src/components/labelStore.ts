// The floor's text labels ("Walkway clear", "Checkout 1 · open"...) can be switched off from the bar
// under the floor. One choice for every floor view, remembered on this device.
import { useSyncExternalStore } from 'react'

const KEY = 'flowline.labels'
let on = true
try {
  on = localStorage.getItem(KEY) !== '0'
} catch {
  /* private mode */
}
const subs = new Set<() => void>()
const sub = (f: () => void) => {
  subs.add(f)
  return () => void subs.delete(f)
}

export function setLabelsOn(v: boolean): void {
  if (on === v) return
  on = v
  try {
    localStorage.setItem(KEY, v ? '1' : '0')
  } catch {
    /* private mode */
  }
  subs.forEach((f) => f())
}
export const useLabelsOn = () => useSyncExternalStore(sub, () => on, () => on)
