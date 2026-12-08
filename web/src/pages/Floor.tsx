import { useEffect, useRef, useState } from 'react'
import { api } from '../api/client'
import type { Task } from '../api/types'
import { levelOf, owner, taskLine, useApp } from '../util'
import { LevelChip } from '../components/Owner'

const STEPS: { key: 'sent' | 'acknowledged' | 'done'; t: string }[] = [
  { key: 'sent', t: 'Sent' },
  { key: 'acknowledged', t: 'Got it' },
  { key: 'done', t: 'Done' },
]

function Steps({ status }: { status: Task['status'] }) {
  const idx = status === 'declined' ? 0 : STEPS.findIndex((s) => s.key === status)
  return (
    <ol className="steps">
      {STEPS.map((s, i) => (
        <li key={s.key} className={i <= idx && status !== 'declined' ? 'on' : ''}>
          <span />
          {s.t}
        </li>
      ))}
    </ol>
  )
}

// Sound can only start after the user has touched the page once (browser rule), so remember that.
let interacted = false
let audio: AudioContext | null = null
if (typeof window !== 'undefined') {
  const unlock = () => {
    interacted = true
    try {
      audio ??= new AudioContext()
      void audio.resume()
    } catch {
      /* no WebAudio */
    }
  }
  window.addEventListener('pointerdown', unlock, { once: true })
  window.addEventListener('keydown', unlock, { once: true })
}

function beep() {
  if (!interacted || !audio) return
  try {
    const osc = audio.createOscillator()
    const gain = audio.createGain()
    osc.type = 'sine'
    osc.frequency.value = 880
    gain.gain.setValueAtTime(0.0001, audio.currentTime)
    gain.gain.exponentialRampToValueAtTime(0.25, audio.currentTime + 0.02)
    gain.gain.exponentialRampToValueAtTime(0.0001, audio.currentTime + 0.35)
    osc.connect(gain).connect(audio.destination)
    osc.start()
    osc.stop(audio.currentTime + 0.4)
  } catch {
    /* ignore */
  }
}

/** Vibrate, beep and flash when a task we have not seen before arrives (not for the ones already there on load). */
function useNewTaskAlert(tasks: Task[] | undefined): boolean {
  const seen = useRef<Set<number> | null>(null)
  const [flash, setFlash] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => {
    if (!tasks) return
    if (seen.current === null) {
      seen.current = new Set(tasks.map((t) => t.id))
      return
    }
    const fresh = tasks.filter((t) => !seen.current!.has(t.id))
    fresh.forEach((t) => seen.current!.add(t.id))
    if (fresh.some((t) => t.status === 'sent')) {
      navigator.vibrate?.(200)
      beep()
      setFlash(true)
      window.clearTimeout(timer.current)
      timer.current = window.setTimeout(() => setFlash(false), 1800)
    }
  }, [tasks])
  useEffect(() => () => window.clearTimeout(timer.current), [])
  return flash
}

export function Floor({ staff = false }: { staff?: boolean }) {
  const { frame, online } = useApp()
  const flash = useNewTaskAlert(frame?.tasks)
  const [err, setErr] = useState<string | null>(null)
  const [busy, setBusy] = useState<number | null>(null)

  const act = (id: number, a: 'ack' | 'done' | 'decline') => {
    setBusy(id)
    api
      .taskAct(id, a)
      .then(() => setErr(null))
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(null))
  }

  const tasks = [...(frame?.tasks ?? [])].sort((a, b) => b.id - a.id)

  return (
    <div className={`page floor ${flash ? 'flash' : ''}`}>
      <div className="page-head">
        <div>
          <h1>Your tasks</h1>
          {staff && !flash && <div className="hint">New jobs buzz your phone and show here.</div>}
        </div>
        {frame && <span className="mono muted">{frame.clock}</span>}
      </div>
      {err && <div className="err">{err}</div>}
      {tasks.length === 0 && <div className="card empty">{online ? 'Nothing to do right now. New jobs show up here.' : 'Server offline. Retrying'}</div>}
      {tasks.map((t) => (
        <div key={t.id} className={`card task ${t.status}`}>
          <div className="task-top">
            <span className="muted">Task {t.id}</span>
          </div>
          <h2>{owner(t.title)}</h2>
          <div className="mono muted small who">{taskLine(t)}</div>
          <Steps status={t.status} />
          {t.status === 'sent' && (
            <div className="task-actions">
              <button type="button" className="btn primary big" disabled={busy === t.id} onClick={() => act(t.id, 'ack')}>
                Got it
              </button>
              <button type="button" className="btn big" disabled={busy === t.id} onClick={() => act(t.id, 'decline')}>
                Can't
              </button>
            </div>
          )}
          {t.status === 'acknowledged' && (
            <div className="task-actions">
              <button type="button" className="btn primary big" disabled={busy === t.id} onClick={() => act(t.id, 'done')}>
                Done
              </button>
              <button type="button" className="btn big" disabled={busy === t.id} onClick={() => act(t.id, 'decline')}>
                Can't
              </button>
            </div>
          )}
          {t.status === 'done' && (
            <div className="check ok">
              Checked at {(t.done ?? '–').slice(0, 5)}:
              {frame && (
                <span className="check-levels">
                  walkway <LevelChip level={levelOf(frame.passage.los)} /> entrance <LevelChip level={levelOf(frame.entrance.los)} />
                </span>
              )}
            </div>
          )}
          {t.status === 'declined' && <div className="check amber">You said you can't. The supervisor has been told.</div>}
        </div>
      ))}
    </div>
  )
}
