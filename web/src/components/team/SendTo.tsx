import { useApp } from '../../util'
import { taskPoint, useSuggest, useTeam } from './useTeam'

export type Assignee = number | string | null

/**
 * "Send to: Everyone / a person". The nearest free person is suggested. Renders nothing when the
 * server has no team roster, so a task goes to everyone as before.
 */
export function SendTo({ value, onChange }: { value: Assignee; onChange: (a: Assignee) => void }) {
  const { space } = useApp()
  const { members } = useTeam()
  const sug = useSuggest(taskPoint(space), members)
  if (members === null) return null
  const available = members.filter((m) => m.status !== 'offline')
  if (available.length === 0) return null
  const sel = value === null ? '' : String(value)
  return (
    <label className="sendto">
      <span className="muted small">Send to</span>
      <select value={sel} onChange={(e) => onChange(e.target.value === '' ? null : (available.find((m) => String(m.id) === e.target.value)?.id ?? null))}>
        <option value="">Everyone (first to accept)</option>
        {available.map((m) => {
          const near = sug && String(sug.id) === String(m.id)
          return (
            <option key={String(m.id)} value={String(m.id)}>
              {near ? '★ ' : ''}
              {m.name}
              {near ? ` · nearest free${sug?.distance_m ? `, ${Math.round(sug.distance_m)} m` : ''}` : m.status === 'on_task' ? ' · on a task' : ''}
              {m.location ? ` · ${m.location.label}` : ''}
            </option>
          )
        })}
      </select>
      {sug && String(sug.id) !== sel && (
        <button type="button" className="linkbtn small" onClick={() => onChange(sug.id)}>
          Use nearest free: {sug.name}
        </button>
      )}
    </label>
  )
}
