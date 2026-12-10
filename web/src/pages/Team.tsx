import { useState } from 'react'
import { api } from '../api/client'
import { FloorPlan, viewFromFrame, type FloorView } from '../components/FloorPlan'
import { BarrierCard } from '../components/BarrierCard'
import { Roster } from '../components/team/Roster'
import { TaskCard } from '../components/team/TaskCard'
import { teamView } from '../components/team/teamView'
import { useTeam } from '../components/team/useTeam'
import { useApp } from '../util'

/** The manager's Team page: the roster and join code, the floor with team markers and task pins, and the tasks. */
export function Team() {
  const { frame, space, online } = useApp()
  const { members } = useTeam()
  const [err, setErr] = useState<string | null>(null)
  const [busy, setBusy] = useState<number | null>(null)

  const act = (id: number, a: 'ack' | 'done' | 'decline', reason?: string) => {
    setBusy(id)
    api
      .taskAct(id, a, reason)
      .then(() => setErr(null))
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(null))
  }
  const tasks = [...(frame?.tasks ?? [])].sort((a, b) => b.id - a.id)
  const view: FloorView | null = frame ? { ...viewFromFrame(frame), ...teamView(members, frame.tasks) } : null

  return (
    <div className="teampage">
      <div className="team-left">
        <Roster />
        <BarrierCard />
      </div>
      <div className="team-right">
        <section className="card teammap">
          <div className="roster-head">
            <h2>Floor</h2>
            <span className="muted small">Letters are people; the ring is where a job is waiting</span>
          </div>
          <div className="teammap-view">{space && view ? <FloorPlan space={space} view={view} /> : <div className="empty">Loading floor plan</div>}</div>
        </section>
        <section className="card teamtasks">
          <div className="roster-head">
            <h2>Tasks</h2>
            {frame && <span className="mono muted small">{frame.clock}</span>}
          </div>
          {err && <div className="err">{err}</div>}
          <div className="teamtasks-list">
            {tasks.length === 0 && <div className="muted small">{online ? 'No tasks yet. Send one from Live or Simulate.' : 'Server offline. Retrying'}</div>}
            {tasks.map((t) => (
              <TaskCard key={t.id} t={t} space={null} online={online} busy={busy === t.id} onAct={act} />
            ))}
          </div>
        </section>
      </div>
    </div>
  )
}
