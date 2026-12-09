import { useEffect, useRef, useState, type ReactNode } from 'react'
import { api, isSolo } from '../api/client'
import type { Space, Task } from '../api/types'
import { levelOf, taskLine, taskTitle, useApp, zoneName } from '../util'
import { Icon } from '../components/Icon'
import { LevelChip } from '../components/Owner'

const STEPS: { key: 'sent' | 'acknowledged' | 'done'; t: string }[] = [
  { key: 'sent', t: 'Sent' },
  { key: 'acknowledged', t: 'Acknowledged' },
  { key: 'done', t: 'Completed' },
]

const STATUS: Record<Task['status'], string> = { sent: 'Awaiting acknowledgement', acknowledged: 'Acknowledged', done: 'Completed', declined: 'Declined' }
const GUIDANCE: Record<Task['action'], string> = {
  open_lane_2: 'Confirm a cashier is available and keep the entrance clear as people move to the new till.',
  fold_line: 'Guide the queue back and forth inside the barriers. Leave the shared walkway clear.',
  reroute: 'Guide the tail of the queue into the store aisle. Keep the entrance and shared walkway clear.',
  single_line: 'Form one waiting line for the open tills and direct the next customer to a free cashier.',
  do_nothing: 'Monitor the queue, shared walkway and entrance.',
}

function Steps({ task }: { task: Task }) {
  const reached = { sent: true, acknowledged: !!task.ack || task.status === 'acknowledged', done: task.status === 'done' }
  return (
    <ol className="steps">
      {STEPS.map((s) => (
        <li key={s.key} className={reached[s.key] ? 'on' : ''} aria-current={task.status === s.key ? 'step' : undefined}>
          <span />
          {s.t}
        </li>
      ))}
    </ol>
  )
}

function TaskCard({ status, label, title, children }: { status: Task['status']; label: string; title: string; children: ReactNode }) {
  const tone = status === 'done' ? 'green' : status === 'acknowledged' ? 'neutral' : 'amber'
  return (
    <article className={`card task ${status}`} aria-label={label}>
      <div className="task-top">
        <span className={`zchip ${tone}`} role="status"><i />{STATUS[status]}</span>
        <span className="section-label">{label}</span>
      </div>
      <h2>{title}</h2>
      {children}
    </article>
  )
}

function TaskControls({ status, action, onAdvance, onDecline, busy = false }: {
  status: Task['status']; action: Task['action']; onAdvance: () => void; onDecline?: () => void; busy?: boolean
}) {
  if (status !== 'sent' && status !== 'acknowledged') return null
  return (
    <>
      <div className="task-guidance">
        <h3>Before you act</h3>
        <p>{GUIDANCE[action]}</p>
      </div>
      <div className="task-actions">
        <button type="button" className="btn primary big" disabled={busy} onClick={onAdvance}>
          <Icon name="check" size={16} />{status === 'sent' ? 'Acknowledge task' : 'Mark complete'}
        </button>
        {onDecline && <button type="button" className="btn big" disabled={busy} onClick={onDecline}>Decline</button>}
      </div>
    </>
  )
}

function ExampleTask({ counter }: { counter?: Space['service_points'][number] }) {
  const [status, setStatus] = useState<'sent' | 'acknowledged' | 'done'>('sent')
  const till = counter && counter.lanes.length !== 2 ? 'another till' : 'till 2'
  return (
    <TaskCard label="Example task" status={status} title={`Open ${till} at ${counter?.label ?? 'Checkout A'}`}>
      <p className="task-reason">In this example, the checkout queue is spilling into the shared walkway.</p>
      <p className="muted small">You can practise here while you wait for an assignment. These buttons update only the example.</p>
      {status === 'done' ? (
        <div className="example-finish">
          <p>The supervisor’s next step would be to check the shared walkway and entrance.</p>
          <button type="button" className="btn" onClick={() => setStatus('sent')}>Restart example</button>
        </div>
      ) : (
        <TaskControls status={status} action="open_lane_2" onAdvance={() => setStatus(status === 'sent' ? 'acknowledged' : 'done')} />
      )}
    </TaskCard>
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
  const { frame, online, space } = useApp()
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
      <header className="workspace-head">
        <div>
          <div className="section-label">Operations / Floor team</div><h1>Floor team tasks</h1>
        </div>
        {staff && frame && <p>Scenario time <b className="mono">{frame.clock}</b> {frame.scenario && <span className="pill amber">SCENARIO</span>}</p>}
      </header>
      {err && <div className="err">{err}</div>}
      <div className="task-workspace">
        <div className="task-list">
          {!frame && <div className="card empty">{online ? 'Loading floor assignments…' : 'Waiting for the floor connection…'}</div>}
          {frame && tasks.length === 0 && <ExampleTask key={frame.site_id} counter={space?.service_points[0]} />}
          {tasks.map((t) => (
            <TaskCard key={t.id} label={`Task ${t.id}`} status={t.status} title={taskTitle(t)}>
              <p className="task-location">Location <b>{zoneName(space, t.zone)}</b></p>
              <div className="mono muted small who">{taskLine(t, 'staff')}</div>
              <Steps task={t} />
              <TaskControls status={t.status} action={t.action} busy={busy === t.id}
                onAdvance={() => act(t.id, t.status === 'sent' ? 'ack' : 'done')} onDecline={() => act(t.id, 'decline')} />
              {t.status === 'done' && (
                <div className="check">
                  Current floor after completion
                  {frame && (
                    <span className="check-levels">
                      walkway <LevelChip level={levelOf(frame.passage.los)} /> entrance <LevelChip level={levelOf(frame.entrance.los)} />
                    </span>
                  )}
                </div>
              )}
              {t.status === 'declined' && <div className="check amber">Task declined{t.acted_by ? ` by ${t.acted_by}` : ''}.</div>}
            </TaskCard>
          ))}
        </div>
        <aside className="card handoff">
          <h2 className="section-label">Where did this task come from?</h2>
          <ol>
            <li><strong>The supervisor reviews a response</strong><p>Live and Simulate help the supervisor compare what to do.</p></li>
            <li><strong>The supervisor sends the task</strong><p>The action and its location appear in the floor team’s task list.</p></li>
            <li><strong>Staff acknowledge and act</strong><p>After staff mark it complete, the supervisor rechecks the walkway and entrance.</p></li>
          </ol>
        </aside>
      </div>
      <section className="card task-session">
        <h2>{isSolo() ? 'Solo demo · this device' : 'Shared floor session'}</h2>
        <p>{isSolo() ? 'Assigned tasks and acknowledgements stay in this browser.' : 'Assigned tasks come from the shared floor session. Acknowledgements appear when the session confirms them.'}</p>
      </section>
    </div>
  )
}
