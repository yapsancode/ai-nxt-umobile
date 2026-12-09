import { useState } from 'react'
import { api } from '../../api/client'
import type { TeamMember } from '../../api/types'
import { clockSecs, mmss, useApp, useSession } from '../../util'
import { JoinQr } from './JoinQr'
import { initials } from './places'
import { useTeam } from './useTeam'

const STATUS: Record<TeamMember['status'], { word: string; tone: string }> = {
  free: { word: 'Free', tone: 'green' },
  on_task: { word: 'On a task', tone: 'neutral' },
  offline: { word: 'Offline', tone: 'amber' },
}

/** Seconds since an ISO time or a clock text ("12:04:09"), against the floor clock for the latter. */
function ago(v: string | number | null | undefined, floorClock: string | undefined): number | null {
  if (v === null || v === undefined || v === '') return null
  if (typeof v === 'number') return v
  const d = Date.parse(v)
  if (!Number.isNaN(d) && /\d{4}-/.test(v)) return Math.max(0, Math.round((Date.now() - d) / 1000))
  const a = clockSecs(v)
  const b = clockSecs(floorClock)
  return a !== null && b !== null && b >= a ? b - a : null
}

export const seenText = (m: TeamMember, floorClock: string | undefined): string => {
  const s = ago(m.last_seen, floorClock)
  if (s === null) return m.status === 'offline' ? 'not seen for a while' : ''
  return s < 5 ? 'seen just now' : `seen ${s < 90 ? `${Math.round(s)} s` : mmss(s)} ago`
}

function Row({ m, floorClock, onRemove, busy }: { m: TeamMember; floorClock: string | undefined; onRemove: () => void; busy: boolean }) {
  const st = STATUS[m.status] ?? STATUS.free
  const since = m.status === 'on_task' ? ago(m.task_since, floorClock) : null
  return (
    <li className={`mem st-${m.status}`}>
      <span className="mem-av" aria-hidden="true">{initials(m.name)}</span>
      <div className="mem-main">
        <div className="mem-name">
          <b>{m.name}</b>
          {m.role && m.role !== 'staff' && <span className="muted small">{m.role}</span>}
        </div>
        <div className="muted small mem-sub">
          {m.location ? `at ${m.location.label}` : 'location not shared'}
          {m.status === 'on_task' && m.task_id !== null && m.task_id !== undefined ? ` · task ${m.task_id}${since !== null ? ` for ${mmss(since)}` : ''}` : ''}
          {m.status === 'offline' ? ` · ${seenText(m, floorClock)}` : ''}
        </div>
      </div>
      <span className={`zchip ${st.tone}`} title={m.status === 'offline' ? 'No news for 30 seconds. Their open task went back to unassigned.' : undefined}>
        <i />
        {st.word}
      </span>
      <button type="button" className="linkbtn small" disabled={busy} onClick={onRemove} aria-label={`Remove ${m.name}`}>
        Remove
      </button>
    </li>
  )
}

/** The manager's roster: who is on shift, where, doing what; names for the shift; the join QR. */
export function Roster() {
  const { members, loaded, reload } = useTeam()
  const { frame } = useApp()
  const me = useSession()?.me
  const [names, setNames] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<string | null>(null)
  const room = me?.room ?? null

  const run = (f: () => Promise<unknown>) => {
    setBusy(true)
    setErr(null)
    f()
      .then(reload)
      .catch((e: unknown) => setErr(e instanceof Error ? e.message : 'That did not work.'))
      .finally(() => setBusy(false))
  }
  const saveNames = () => {
    const list = names
      .split(/[\n,]/)
      .map((s) => s.trim())
      .filter(Boolean)
    if (list.length === 0) return
    run(() => api.setRoster(list).then(() => setNames('')))
  }

  const free = members?.filter((m) => m.status === 'free').length ?? 0
  const onTask = members?.filter((m) => m.status === 'on_task').length ?? 0
  const off = members?.filter((m) => m.status === 'offline').length ?? 0

  return (
    <section className="card roster">
      <div className="roster-head">
        <h2>Team</h2>
        {members && members.length > 0 && (
          <span className="muted small">
            {free} free · {onTask} on a task{off > 0 ? ` · ${off} offline` : ''}
          </span>
        )}
      </div>
      {members === null ? (
        <div className="muted small">{loaded ? 'The team list is not available on this server. Tasks still work: send one from Live or Simulate.' : 'Loading the team…'}</div>
      ) : members.length === 0 ? (
        <div className="muted small">Nobody has joined yet. Scan the code below, or add names for this shift.</div>
      ) : (
        <ul className="mems">
          {members.map((m) => (
            <Row key={String(m.id)} m={m} floorClock={frame?.clock} busy={busy} onRemove={() => run(() => api.removeMember(m.id))} />
          ))}
        </ul>
      )}
      {err && <div className="err">{err}</div>}
      {members !== null && (
        <div className="shift">
          <label htmlFor="shift-names" className="muted small">
            This shift's names (one per line or separated by commas)
          </label>
          <div className="shift-row">
            <textarea id="shift-names" className="input" rows={2} value={names} placeholder="Aisyah, Chong, Ravi, Mei Ling" onChange={(e) => setNames(e.target.value)} />
            <button type="button" className="btn" disabled={busy || !names.trim()} onClick={saveNames}>
              Set team
            </button>
          </div>
        </div>
      )}
      <JoinQr room={room} />
    </section>
  )
}
