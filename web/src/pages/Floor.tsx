import { useState } from 'react'
import { api } from '../api/client'
import type { Task } from '../api/types'
import { levelOf, owner, useApp } from '../util'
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

export function Floor() {
  const { frame, online } = useApp()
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
    <div className="page floor">
      <div className="page-head">
        <div>
          <h1>Your tasks</h1>
        </div>
        {frame && <span className="mono muted">{frame.clock}</span>}
      </div>
      {err && <div className="err">{err}</div>}
      {tasks.length === 0 && <div className="card empty">{online ? 'Nothing to do right now. New jobs show up here.' : 'Server offline. Retrying'}</div>}
      {tasks.map((t) => (
        <div key={t.id} className={`card task ${t.status}`}>
          <div className="task-top">
            <span className="muted">Task {t.id}</span>
            <span className="muted">sent {t.created.slice(0, 5)}</span>
          </div>
          <h2>{owner(t.title)}</h2>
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
