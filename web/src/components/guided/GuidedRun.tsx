import { useCallback, useEffect, useRef } from 'react'
import { api } from '../../api/client'
import type { Frame } from '../../api/types'
import { useApp } from '../../util'
import { Icon } from '../Icon'
import { setNetOn } from '../network/netStore'
import { cancelAutoAsk, getAutoAsk, requestAutoAsk } from '../askAuto'
import { getGuided, setGuided, useGuided } from './guidedStore'

const go = (hash: string) => {
  if (window.location.hash !== hash) window.location.hash = hash
}

/** Fixed script. Same preset sequence, speeds and timings every time (about 90-100 s with the AI step). The floor is
 *  restarted from 12:00 with the same seed first, so the simulated customers are the same each run. */
const WATCH_S = 8
const SPOT_MIN_S = 10
const SPOT_MAX_S = 24
/** Test: the Ask box asks the question itself, shows the suggestion, presses "Yes, apply it" after ~2 s; then Before/After play. */
const TEST_QUESTION = 'How do we reduce the crowd?'
const TEST_ASK_MAX_S = 14
const TEST_PLAY_S = 18
const TEST_FALLBACK_S = 8
const SEND_ACK_S = 4
const SEND_DONE_S = 9
const SEND_END_S = 12
const VERIFY_S = 10
const CONNECT_5G_S = 3
const CONNECT_WIFI_S = 9
const CONNECT_END_S = 2

/** Top-bar button: Guided run / Stop. Runs the script against the live floor through the scenario API. */
export function GuidedRun() {
  const { frame } = useApp()
  const latest = useRef<Frame | null>(frame)
  const abort = useRef<{ stop: boolean; wake: (() => void) | null } | null>(null)
  latest.current = frame

  const stop = useCallback((finished = false) => {
    const a = abort.current
    if (a) {
      a.stop = true
      a.wake?.()
    }
    abort.current = null
    cancelAutoAsk()
    // never leave the floor frozen if we stopped during the paused Test step
    if (!finished) void api.setScenario({ paused: false, speed: 1, link: '5g' }).catch(() => undefined)
    setGuided({ running: false, finished })
  }, [])

  const start = useCallback(() => {
    if (getGuided().running) return
    const run = { stop: false, wake: null as (() => void) | null }
    abort.current = run
    const wait = (s: number, until?: () => boolean) =>
      new Promise<void>((res) => {
        const t0 = performance.now()
        const iv = window.setInterval(() => {
          if (run.stop || performance.now() - t0 >= s * 1000 || (until?.() ?? false)) {
            window.clearInterval(iv)
            res()
          }
        }, 250)
        run.wake = () => {
          window.clearInterval(iv)
          res()
        }
      })
    const step = (i: number) => setGuided({ step: i })
    void (async () => {
      setGuided({ running: true, finished: false, step: 0, error: null })
      try {
        // 1 Watch: normal day, line inside its zone
        go('#/')
        await api.setScenario({ reset: true })
        await api.setScenario({ preset: 'observe', link: '5g', paused: false, speed: 2 })
        await wait(WATCH_S)
        if (run.stop) return
        // 2 Spot: the line grows; wait (bounded) until the forecast/alert says it will reach the walkway
        step(1)
        await api.setScenario({ preset: 'spot', speed: 5, paused: false })
        const t0 = performance.now()
        await wait(SPOT_MAX_S, () => performance.now() - t0 > SPOT_MIN_S * 1000 && (latest.current?.alert.level ?? 'ok') !== 'ok')
        if (run.stop) return
        // 3 Test: freeze this moment and show Simulate (Before / After on the same customers)
        step(2)
        await api.setScenario({ paused: true })
        go('#/simulate')
        await wait(1)
        if (run.stop) return
        // the AI path, visibly: question typed into the Ask box -> suggestion -> "Yes, apply it" -> Before / After run.
        // The server answers within its own deadline (built-in sentence if the model is slow); if nothing comes
        // back in time the run carries on rather than waiting for the AI.
        requestAutoAsk(TEST_QUESTION)
        await wait(TEST_ASK_MAX_S, () => ['applied', 'nothing'].includes(getAutoAsk().status))
        if (run.stop) return
        const applied = getAutoAsk().status === 'applied'
        cancelAutoAsk()
        await wait(applied ? TEST_PLAY_S : TEST_FALLBACK_S)
        if (run.stop) return
        // 4 Send: back on Live, the supervisor sends Open Checkout 2; the team's replies are scripted
        step(3)
        go('#/')
        // show the Network layer so the task is seen reaching the phones over 5G
        setNetOn('live', true)
        await api.setScenario({ paused: false, speed: 2 })
        const task = await api.dispatch('open_lane_2')
        await wait(SEND_ACK_S)
        if (run.stop) return
        await api.taskAct(task.id, 'ack')
        await wait(SEND_DONE_S - SEND_ACK_S)
        if (run.stop) return
        await api.taskAct(task.id, 'done')
        await wait(SEND_END_S - SEND_DONE_S)
        if (run.stop) return
        // 5 Verify: speed up and watch walkway and entrance clear
        step(4)
        await api.setScenario({ speed: 5 })
        await wait(VERIFY_S)
        if (run.stop) return
        // 6 Connect: the uplink goes to crowded Wi-Fi for a few seconds, then back to 5G
        step(5)
        setNetOn('live', true)
        await api.setScenario({ speed: 2 })
        await wait(CONNECT_5G_S)
        if (run.stop) return
        await api.setScenario({ link: 'wifi' })
        await wait(CONNECT_WIFI_S)
        await api.setScenario({ link: '5g' })
        if (run.stop) return
        await wait(CONNECT_END_S)
        if (run.stop) return
        await api.setScenario({ speed: 1 })
        stop(true)
      } catch (e) {
        if (!run.stop) {
          setGuided({ error: `Guided run stopped: ${e instanceof Error ? e.message : String(e)}` })
          abort.current = null
          void api.setScenario({ paused: false, speed: 1 }).catch(() => undefined)
          setGuided({ running: false, finished: true })
        }
      }
    })()
  }, [stop])

  const running = useGuided().running
  useEffect(() => {
    if (!running) return
    const key = (e: KeyboardEvent) => e.key === 'Escape' && stop()
    document.addEventListener('keydown', key)
    return () => document.removeEventListener('keydown', key)
  }, [running, stop])
  useEffect(
    () => () => {
      if (abort.current) abort.current.stop = true
    },
    [],
  )

  return (
    <button
      type="button"
      className={`btn small guided-btn ${running ? 'on' : ''}`}
      onClick={() => (running ? stop() : start())}
      title={running ? 'Stop the guided run (Esc)' : 'Play a 95 s scripted demo: watch, spot, test, send, verify, connect'}
    >
      <Icon name={running ? 'close' : 'play'} size={14} />
      <span className="btn-txt">{running ? 'Stop' : 'Guided run'}</span>
    </button>
  )
}
