import { useState } from 'react'
import { api } from '../api/client'
import type { Task } from '../api/types'
import { useApp } from '../util'

const STEPS: { key: 'sent' | 'acknowledged' | 'done'; t: string }[] = [
  { key: 'sent', t: 'Sent' },
  { key: 'acknowledged', t: 'Acknowledged' },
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
          <div className="kicker">Floor team</div>
          <h1>Your tasks</h1>
        </div>
        {frame && <span className="mono muted">{frame.clock}</span>}
      </div>
      {err && <div className="err">{err}</div>}
      {tasks.length === 0 && <div className="card empty">{online ? 'No tasks. Waiting for the supervisor to dispatch.' : 'Server offline. Retrying'}</div>}
      {tasks.map((t) => (
        <div key={t.id} className={`card task ${t.status}`}>
          <div className="task-top">
            <span className="mono muted">#{t.id} · {t.zone}</span>
            <span className="mono muted">sent {t.created}</span>
          </div>
          <h2>{t.title}</h2>
          <Steps status={t.status} />
          {t.status === 'sent' && (
            <div className="task-actions">
              <button type="button" className="btn primary big" disabled={busy === t.id} onClick={() => act(t.id, 'ack')}>
                Acknowledge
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
              Checked at {t.done ?? '–'}: {frame ? `Passage LOS ${frame.passage.los} · Entrance LOS ${frame.entrance.los}` : '–'}
            </div>
          )}
          {t.status === 'declined' && <div className="check amber">Declined. Supervisor has been told.</div>}
        </div>
      ))}
    </div>
  )
}
