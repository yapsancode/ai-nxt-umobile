import { useEffect, useState } from 'react'
import { api } from '../api/client'
import type { Place, Space } from '../api/types'
import { LocationPicker } from '../components/team/LocationPicker'
import { TaskCard } from '../components/team/TaskCard'
import { LiveRow } from '../components/team/useLiveLink'
import { useNewTaskAlert } from '../components/team/taskAlert'
import { useApp } from '../util'

/** The phone view: where I am, then my tasks with a map and a pin. Accept → Done, or Can't with a reason. */
export function TeamPhone() {
  const { frame, online } = useApp()
  const flash = useNewTaskAlert(frame?.tasks)
  const [space, setSpace] = useState<Space | null>(null)
  const [me, setMe] = useState<Place | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [busy, setBusy] = useState<number | null>(null)

  useEffect(() => {
    api.space().then(setSpace).catch(() => undefined)
  }, [online])

  const act = (id: number, a: 'ack' | 'done' | 'decline', reason?: string) => {
    setBusy(id)
    api
      .taskAct(id, a, reason)
      .then(() => setErr(null))
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(null))
  }

  const tasks = [...(frame?.tasks ?? [])].sort((a, b) => b.id - a.id)

  return (
    <div className={`page floor teamphone ${flash ? 'flash' : ''}`}>
      <div className="page-head">
        <div>
          <h1>Your tasks</h1>
          {!flash && <div className="hint">New jobs buzz your phone and show here.</div>}
        </div>
        <span className="phone-state">
          {!online && <span className="zchip amber"><i />Offline · reconnecting</span>}
          {frame && <span className="mono muted">{frame.clock}</span>}
        </span>
      </div>
      <LiveRow data={frame} />
      <LocationPicker space={space} onChange={setMe} />
      {err && <div className="err">{err}</div>}
      {tasks.length === 0 && <div className="card empty">{online ? 'Nothing to do right now. New jobs show up here.' : 'Server offline. Retrying'}</div>}
      {tasks.map((t) => (
        <TaskCard key={t.id} t={t} space={space} me={me} online={online} busy={busy === t.id} onAct={act} />
      ))}
    </div>
  )
}
