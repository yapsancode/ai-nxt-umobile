import { useEffect, useRef, useState, type ReactNode } from 'react'
import { api, isSolo } from '../api/client'
import type { Grade, Level, Space, Task } from '../api/types'
import { levelOf, LEVEL_TONE, LEVEL_WORD, taskLine, taskTitle, useApp, zoneName, type Tone } from '../util'
import { Icon } from '../components/Icon'
import { LevelChip } from '../components/Owner'

type ExamplePhase = 'assigned' | 'in_progress' | 'need_help' | 'under_review' | 'completed'
type SampleOutcome = 'both_clear' | 'entrance_blocked' | 'no_reading' | null
type Badge = { text: string; tone: Tone }

const STEPS = [
  { key: 'sent', t: 'Assigned' },
  { key: 'acknowledged', t: 'In progress' },
  { key: 'done', t: 'Completed' },
]

const EXAMPLE_STEPS = [
  { key: 'assigned', t: 'Assigned' },
  { key: 'in_progress', t: 'In progress' },
  { key: 'under_review', t: 'Under review' },
  { key: 'completed', t: 'Completed' },
]

const STATUS: Record<Task['status'], Badge> = {
  sent: { text: 'Awaiting acknowledgement', tone: 'amber' },
  acknowledged: { text: 'Acknowledged', tone: 'neutral' },
  done: { text: 'Completed', tone: 'green' },
  declined: { text: 'Declined', tone: 'red' },
}
const EXAMPLE_STATUS: Record<ExamplePhase, Badge> = {
  assigned: { text: 'Assigned', tone: 'amber' },
  in_progress: { text: 'In progress', tone: 'neutral' },
  need_help: { text: 'Need help', tone: 'amber' },
  under_review: { text: 'Under review', tone: 'amber' },
  completed: { text: 'Task closed', tone: 'green' },
}
const GUIDANCE: Record<Task['action'], string> = {
  open_lane_2: 'Confirm a cashier is available and keep the entrance clear as people move to the new till.',
  fold_line: 'Guide the queue back and forth inside the barriers. Leave the shared walkway clear.',
  reroute: 'Guide the tail of the queue into the store aisle. Keep the entrance and shared walkway clear.',
  single_line: 'Form one waiting line for the open tills and direct the next customer to a free cashier.',
  do_nothing: 'Monitor the queue, shared walkway and entrance.',
}

function Steps({ steps, current, tone }: { steps: typeof STEPS; current: string; tone?: 'red' | 'green' }) {
  const index = steps.findIndex((step) => step.key === current)
  return (
    <ol className="steps" aria-label="Task progress">
      {steps.map((step, i) => (
        <li key={step.key} className={i <= index ? `on ${tone ?? ''}`.trimEnd() : undefined}
          aria-current={i === index && tone !== 'red' ? 'step' : undefined}>
          <span />{step.t}
        </li>
      ))}
    </ol>
  )
}

function TaskCard({ state, badge, label, title, children }: {
  state: string; badge: Badge; label: string; title: string; children: ReactNode
}) {
  return (
    <article className={`card task ${state}`} aria-label={label}>
      <div className="task-top">
        <span className={`zchip ${badge.tone}`} role="status"><i />{badge.text}</span>
        <span className="section-label">{label}</span>
      </div>
      <h2>{title}</h2>
      {children}
    </article>
  )
}

function TaskGuidance({ action }: { action: Task['action'] }) {
  return (
    <div className="task-guidance">
      <h3>Before you act</h3>
      <p>{GUIDANCE[action]}</p>
    </div>
  )
}

function TaskControls({ status, action, onAdvance, onDecline, busy = false }: {
  status: Task['status']; action: Task['action']; onAdvance: () => void; onDecline?: () => void; busy?: boolean
}) {
  if (status !== 'sent' && status !== 'acknowledged') return null
  return (
    <>
      <TaskGuidance action={action} />
      <div className="task-actions">
        <button type="button" className="btn primary big" disabled={busy} onClick={onAdvance}>
          <Icon name="check" size={16} />{status === 'sent' ? 'Accept task' : 'Mark complete'}
        </button>
        {onDecline && <button type="button" className="btn big" disabled={busy} onClick={onDecline}>Decline</button>}
      </div>
    </>
  )
}

type ZoneReading = { grade: Grade; observedAt?: string } | null
type RouteReadings = { walkway: ZoneReading; entrance: ZoneReading }

function ZoneBox({ name, reading, recorded }: { name: string; reading: ZoneReading; recorded: boolean }) {
  const level = reading ? levelOf(reading.grade.los) : null
  const tone = level === 'clear' ? 'green' : level && LEVEL_TONE[level]
  return (
    <div className={`route-box ${level ?? 'unknown'} ${tone ?? ''}`.trimEnd()}>
      <h4 className="zone-label">{name}</h4>
      {level && reading ? (
        <>
          <div className="zone-level"><LevelChip level={level} /></div>
          <div className="zone-detail">{Number.isFinite(reading.grade.density) ? `${reading.grade.density.toFixed(2)} p/m²` : '— — —'}</div>
          <div className="zone-detail">{reading.observedAt ? `Observed at ${reading.observedAt}` : 'Fresh sample reading'}</div>
        </>
      ) : (
        <>
          <div className="zone-level">{recorded ? 'No usable reading at this check' : 'Waiting for a fresh reading'}</div>
          <div className="zone-detail">— — —</div>
        </>
      )}
    </div>
  )
}

function routeSummary(walkway: Level | null, entrance: Level | null, recorded: boolean) {
  if (!walkway && !entrance) {
    const text = recorded
      ? 'Neither zone had a usable reading at this check.'
      : 'No fresh reading since the action. Check on site or wait for the next update.'
    return { tone: 'unknown', text }
  }
  if (walkway === 'clear' && entrance === 'clear') {
    return { tone: 'clear', text: recorded ? 'Both zones were clear at this check.' : 'Both zones clear. Visitors can get through.' }
  }
  const walk = walkway ? `Walkway ${LEVEL_WORD[walkway].toLowerCase()}.` : 'Walkway reading unavailable.'
  const entry = entrance ? `Entrance ${LEVEL_WORD[entrance].toLowerCase()}.` : 'Entrance reading unavailable.'
  const text = !walkway || entrance === 'clear' ? `${entry} ${walk}` : `${walk} ${entry}`
  const next = [
    walkway === 'blocked' && 'Check the queue at the walkway.',
    entrance === 'blocked' && 'Check the queue tail at the entrance.',
  ].filter(Boolean).join(' ')
  return { tone: 'mixed', text, next }
}

function RouteCheck({ readings, sample = false, offline = false, children }: {
  readings: RouteReadings | null; sample?: boolean; offline?: boolean; children?: ReactNode
}) {
  const summary = offline ? { tone: 'unknown', text: 'Offline. Current floor conditions are unknown.', next: '' } : readings && routeSummary(
    readings.walkway && levelOf(readings.walkway.grade.los),
    readings.entrance && levelOf(readings.entrance.grade.los),
    !sample,
  )
  return (
    <section className="route-review">
      <h3>Did the route clear?</h3>
      {children}
      {readings && summary ? (
        <>
          <div className="route-check">
            <ZoneBox name="Walkway" reading={readings.walkway} recorded={!sample} />
            <ZoneBox name="Entrance" reading={readings.entrance} recorded={!sample} />
          </div>
          {sample && <p className="route-caption">Simulated sample · for demo practice</p>}
          <div className={`route-summary ${summary.tone}`} aria-live="polite">
            {summary.text}{summary.next && <> <span className="next-step">{summary.next}</span></>}
          </div>
        </>
      ) : sample && <p className="muted small">Choose a sample outcome to see the zone readings.</p>}
    </section>
  )
}

function CompletedRoute({ check, online }: { check: Task['route_check']; online: boolean }) {
  const readings = check ? {
    walkway: check.passage && { grade: check.passage, observedAt: check.checked_at },
    entrance: check.entrance && { grade: check.entrance, observedAt: check.checked_at },
  } : null
  return <RouteCheck readings={readings} offline={!online}>
    {check ? <p>{online ? 'Recorded check' : 'Last known check'} at {check.checked_at}</p> :
      <p role="status">{online ? 'Waiting for the one-minute post-action check.' : 'Offline. No post-action check received.'}</p>}
  </RouteCheck>
}

const HELP_REASONS = ['No spare staff', 'Equipment unavailable', 'Route blocked']
type Blocker = { reason: string; note: string }

function HelpPanel({ onReport, onCancel }: { onReport: (blocker: Blocker) => void; onCancel: () => void }) {
  const [reason, setReason] = useState('')
  const [note, setNote] = useState('')
  return (
    <form className="need-help-panel" onSubmit={(event) => {
      event.preventDefault()
      if (reason) onReport({ reason, note: note.trim() })
    }}>
      <h3>What’s blocking the task?</h3>
      <div className="reason-chips" role="group" aria-label="Reason for help">
        {HELP_REASONS.map((choice) => (
          <button key={choice} type="button" className={`reason-chip${reason === choice ? ' selected' : ''}`}
            aria-pressed={reason === choice} onClick={() => setReason(choice)}>{choice}</button>
        ))}
      </div>
      <label>Note (optional)<input className="need-help-note" value={note} onChange={(event) => setNote(event.target.value)} /></label>
      <div className="task-actions">
        <button type="submit" className="btn primary big" disabled={!reason}>Report</button>
        <button type="button" className="btn big" onClick={onCancel}>Cancel</button>
      </div>
    </form>
  )
}

const SAMPLE_OPTIONS: { key: NonNullable<SampleOutcome>; label: string; readings: RouteReadings }[] = [
  {
    key: 'both_clear', label: 'Both clear',
    readings: { walkway: { grade: { los: 'A', density: 0.22 } }, entrance: { grade: { los: 'A', density: 0.31 } } },
  },
  {
    key: 'entrance_blocked', label: 'Entrance still blocked',
    readings: { walkway: { grade: { los: 'A', density: 0.22 } }, entrance: { grade: { los: 'E', density: 1.34 } } },
  },
  { key: 'no_reading', label: 'No fresh reading', readings: { walkway: null, entrance: null } },
]

function ExampleTask({ counter }: { counter?: Space['service_points'][number] }) {
  const [phase, setPhase] = useState<ExamplePhase>('assigned')
  const [outcome, setOutcome] = useState<SampleOutcome>(null)
  const [helpOpen, setHelpOpen] = useState(false)
  const [blocker, setBlocker] = useState<Blocker | null>(null)
  const [followUp, setFollowUp] = useState('')
  const till = counter && counter.lanes.length !== 2 ? 'another till' : 'till 2'
  const selected = SAMPLE_OPTIONS.find((option) => option.key === outcome)

  function startReview() {
    setFollowUp('')
    setOutcome(null)
    setPhase('under_review')
  }

  function requestFollowUp() {
    setFollowUp(outcome === 'entrance_blocked'
      ? 'Check the queue tail at the entrance, then submit the task for review again.'
      : 'Check the walkway and entrance on site or wait for a fresh reading, then submit the task for review again.')
    setPhase('in_progress')
  }

  return (
    <TaskCard label="Example task" state={phase} badge={EXAMPLE_STATUS[phase]} title={`Open ${till} at ${counter?.label ?? 'Checkout A'}`}>
      <p className="task-reason">In this example, the checkout queue is spilling into the shared walkway.</p>
      <p className="practice-label muted small">Practice only · No updates sent</p>
      <Steps steps={EXAMPLE_STEPS} current={phase === 'need_help' ? 'in_progress' : phase} tone={phase === 'completed' ? 'green' : undefined} />
      {phase === 'assigned' && (
        <>
          <TaskGuidance action="open_lane_2" />
          <div className="task-actions">
            <button type="button" className="btn primary big" onClick={() => setPhase('in_progress')}><Icon name="check" size={16} />Accept task</button>
          </div>
        </>
      )}
      {phase === 'in_progress' && (
        <>
          {followUp && <p className="task-blocker"><strong>Follow-up</strong> · {followUp}</p>}
          {helpOpen ? (
            <HelpPanel onCancel={() => setHelpOpen(false)} onReport={(report) => {
              setBlocker(report)
              setHelpOpen(false)
              setPhase('need_help')
            }} />
          ) : (
            <div className="task-actions">
              <button type="button" className="btn primary big" onClick={startReview}>Submit for review</button>
              <button type="button" className="btn big" onClick={() => setHelpOpen(true)}>Need help</button>
            </div>
          )}
        </>
      )}
      {phase === 'need_help' && blocker && (
        <>
          <div className="task-blocker">
            <div className="blocker-label">Blocker</div>
            <strong>{blocker.reason}</strong>
            {blocker.note && <div className="blocker-note">{blocker.note}</div>}
          </div>
          <div className="task-actions">
            <button type="button" className="btn primary big" onClick={() => { setBlocker(null); setPhase('in_progress') }}>Resume task</button>
          </div>
        </>
      )}
      {phase === 'under_review' && (
        <>
          <RouteCheck sample readings={selected?.readings ?? null}>
            <p className="section-label">Supervisor preview</p>
            <div className="reason-chips" role="group" aria-label="Sample outcome">
              {SAMPLE_OPTIONS.map(({ key, label }) => (
                <button key={key} type="button" className={`reason-chip${outcome === key ? ' selected' : ''}`}
                  aria-pressed={outcome === key} onClick={() => setOutcome(key)}>{label}</button>
              ))}
            </div>
          </RouteCheck>
          {selected && <div className="task-actions">
            {outcome === 'both_clear'
              ? <button type="button" className="btn primary big" onClick={() => setPhase('completed')}>Close task</button>
              : <button type="button" className="btn primary big" onClick={requestFollowUp}>Request follow-up</button>}
          </div>}
        </>
      )}
      {phase === 'completed' && (
        <div className="task-actions">
          <button type="button" className="btn big" onClick={() => { setOutcome(null); setPhase('assigned') }}>Restart example</button>
        </div>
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
            <TaskCard key={t.id} label={`Task ${t.id}`} state={t.status} badge={STATUS[t.status]} title={taskTitle(t)}>
              <p className="task-location">Location <b>{zoneName(space, t.zone)}</b></p>
              <div className="mono muted small who">{taskLine(t, 'staff')}</div>
              <Steps steps={STEPS} current={t.status === 'declined' ? 'sent' : t.status}
                tone={t.status === 'declined' ? 'red' : t.status === 'done' ? 'green' : undefined} />
              <TaskControls status={t.status} action={t.action} busy={busy === t.id}
                onAdvance={() => act(t.id, t.status === 'sent' ? 'ack' : 'done')} onDecline={() => act(t.id, 'decline')} />
              {t.status === 'done' && <CompletedRoute check={t.route_check} online={online} />}
              {t.status === 'declined' && <div className="check amber">Task declined{t.acted_by ? ` by ${t.acted_by}` : ''}.</div>}
            </TaskCard>
          ))}
        </div>
        <aside className="card handoff">
          <h2 className="section-label">Where did this task come from?</h2>
          <ol>
            <li><strong>The supervisor reviews a response</strong><p>Live and Simulate help the supervisor compare what to do.</p></li>
            <li><strong>The supervisor sends the task</strong><p>The action and its location appear on the floor team's phone.</p></li>
            <li><strong>Staff accept and act</strong><p>After staff mark complete, the card shows whether the walkway and entrance cleared.</p></li>
            <li><strong>The supervisor checks the result</strong><p>If a zone is still blocked, the card says where to check next.</p></li>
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
