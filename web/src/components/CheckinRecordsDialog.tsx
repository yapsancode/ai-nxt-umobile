import { useEffect, useState } from 'react'
import { api } from '../api/client'
import type { CheckinRecords } from '../api/types'

const when = (iso?: string) => {
  if (!iso) return '–'
  const d = new Date(iso)
  return Number.isNaN(d.getTime()) ? '–' : d.toLocaleString([], { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
}
const mmss = (s?: number) => (s === undefined ? '–' : `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, '0')}`)
const STATUS: Record<string, string> = { waiting: 'Waiting', called: 'Called', entered: 'Entered', left: 'Left', expired: 'Expired' }

/** Does this server have the records endpoint? null = older server (the button stays hidden). */
export function useRecordsAvailable(): boolean {
  const [ok, setOk] = useState(false)
  useEffect(() => {
    let dead = false
    api
      .checkinRecords(1)
      .then((r) => !dead && setOk(r !== null))
      .catch(() => undefined)
    return () => {
      dead = true
    }
  }, [])
  return ok
}

/** What the check-in database holds, as two small tables. Refreshes every 5 s while open; scrolls inside itself. */
export function CheckinRecordsDialog({ onClose }: { onClose: () => void }) {
  const [r, setR] = useState<CheckinRecords | null>(null)
  const [tab, setTab] = useState<'members' | 'checkins'>('members')
  const [err, setErr] = useState<string | null>(null)
  useEffect(() => {
    let dead = false
    const load = () =>
      api
        .checkinRecords(50)
        .then((x) => !dead && (setR(x), setErr(null)))
        .catch((e: Error) => !dead && setErr(e.message))
    load()
    const id = window.setInterval(load, 5000)
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    document.addEventListener('keydown', key)
    return () => {
      dead = true
      window.clearInterval(id)
      document.removeEventListener('keydown', key)
    }
  }, [onClose])

  return (
    <div className="rec-back" onClick={onClose}>
      <div className="rec-panel" role="dialog" aria-modal="true" aria-label="Check-in records" onClick={(e) => e.stopPropagation()}>
        <div className="bar-head">
          <h2>Check-in records</h2>
          <button type="button" className="btn small" onClick={onClose}>
            Close
          </button>
        </div>
        {err && <div className="err">{err}</div>}
        {!r && !err && <div className="muted small">Loading</div>}
        {r && (
          <>
            <p className="bar-note">
              {r.stored === 'sqlite' ? 'Saved in the SQLite database on this server' : 'Kept in memory only: lost when the server restarts'} · {r.totals.members} members · {r.totals.checkins} check-ins
            </p>
            <div className="seg" role="tablist" aria-label="Records">
              <button type="button" role="tab" aria-selected={tab === 'members'} className={tab === 'members' ? 'on' : ''} onClick={() => setTab('members')}>
                Members
              </button>
              <button type="button" role="tab" aria-selected={tab === 'checkins'} className={tab === 'checkins' ? 'on' : ''} onClick={() => setTab('checkins')}>
                Check-ins
              </button>
            </div>
            <div className="rec-scroll">
              <div className="table-wrap">
                {tab === 'members' ? (
                  <table className="tbl">
                    <thead>
                      <tr>
                        <th>Member</th>
                        <th>First name</th>
                        <th>Joined</th>
                        <th className="num">Visits</th>
                        <th>Last visit</th>
                        <th>Terms</th>
                      </tr>
                    </thead>
                    <tbody>
                      {r.members.map((m) => (
                        <tr key={m.id_short}>
                          <td data-label="Member">{m.id_short}</td>
                          <td data-label="First name">{m.name || '–'}</td>
                          <td data-label="Joined">{when(m.joined_at)}</td>
                          <td className="num" data-label="Visits">{m.visits}</td>
                          <td data-label="Last visit">{when(m.last_visit)}</td>
                          <td data-label="Terms">{m.terms ?? '–'}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                ) : (
                  <table className="tbl">
                    <thead>
                      <tr>
                        <th>Ticket</th>
                        <th>Status</th>
                        <th>Who</th>
                        <th>Checked in</th>
                        <th>Called</th>
                        <th>Entered</th>
                        <th className="num">Waited</th>
                      </tr>
                    </thead>
                    <tbody>
                      {r.checkins.map((c, i) => (
                        <tr key={`${c.number}-${c.created_at}-${i}`}>
                          <td data-label="Ticket">{c.number}</td>
                          <td data-label="Status">{STATUS[c.status] ?? c.status}</td>
                          <td data-label="Who">{c.member ? 'Member' : 'Guest'}</td>
                          <td data-label="Checked in">{when(c.created_at)}</td>
                          <td data-label="Called">{when(c.called_at)}</td>
                          <td data-label="Entered">{when(c.entered_at)}</td>
                          <td className="num" data-label="Waited">{mmss(c.waited_s)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
                {(tab === 'members' ? r.members.length : r.checkins.length) === 0 && <div className="muted small">Nothing saved yet.</div>}
              </div>
            </div>
          </>
        )}
        <p className="bar-note">No phone numbers, photos or faces are stored.</p>
      </div>
    </div>
  )
}
