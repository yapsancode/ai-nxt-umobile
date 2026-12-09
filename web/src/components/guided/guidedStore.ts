// Tiny shared state for the guided run: the top-bar button and the step strip both read it.
import { useSyncExternalStore } from 'react'

export interface GuidedState {
  running: boolean
  /** 0-based index into STEPS; -1 before the run starts. */
  step: number
  /** The run reached the end by itself (strip shows a closing line until dismissed). */
  finished: boolean
  /** Shown if a call to the server failed during the run. */
  error: string | null
}

export const STEPS: { name: string; line: string }[] = [
  { name: 'Watch', line: 'The line is inside its zone' },
  { name: 'Spot', line: 'The line is about to cross the walkway' },
  { name: 'Test', line: 'Ask the AI what to do: it suggests a plan, and both sides run on the same customers' },
  { name: 'Send', line: 'The supervisor sends Open Checkout 2 to the team' },
  { name: 'Verify', line: 'Walkway and entrance are clear again' },
  { name: 'Connect', line: 'The team gets tasks over 5G; on crowded Wi-Fi the data arrives late and shows its age' },
]

let state: GuidedState = { running: false, step: -1, finished: false, error: null }
const subs = new Set<() => void>()

export function setGuided(p: Partial<GuidedState>): void {
  state = { ...state, ...p }
  subs.forEach((f) => f())
}
export const getGuided = (): GuidedState => state
export function useGuided(): GuidedState {
  return useSyncExternalStore(
    (f) => {
      subs.add(f)
      return () => subs.delete(f)
    },
    () => state,
  )
}
