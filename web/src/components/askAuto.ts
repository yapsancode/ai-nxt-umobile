// The guided run asks its question through the real Ask box: this is the small channel between them.
// GuidedRun requests a question; AskBox (on Simulate) types it in, asks, shows the suggestion, and after
// ~2 s presses "Yes, apply it" itself. Stop / Esc cancels at every point.
import { useSyncExternalStore } from 'react'

export type AutoAskStatus = 'idle' | 'typing' | 'asking' | 'suggested' | 'applied' | 'nothing'

interface AutoState {
  question: string | null
  status: AutoAskStatus
  /** bumped on every request or cancel; a running AskBox flow stops when it no longer matches */
  run: number
}

let state: AutoState = { question: null, status: 'idle', run: 0 }
const subs = new Set<() => void>()
const set = (p: Partial<AutoState>) => {
  state = { ...state, ...p }
  subs.forEach((f) => f())
}

export const requestAutoAsk = (question: string) => set({ question, status: 'typing', run: state.run + 1 })
export const cancelAutoAsk = () => set({ question: null, status: 'idle', run: state.run + 1 })
export const setAutoStatus = (status: AutoAskStatus) => set({ status })
export const getAutoAsk = (): AutoState => state
export const useAutoAsk = (): AutoState =>
  useSyncExternalStore(
    (f) => {
      subs.add(f)
      return () => subs.delete(f)
    },
    () => state,
  )
