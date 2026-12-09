import { useEffect, useState } from 'react'
import { api } from '../../api/client'
import type { Place, Space } from '../../api/types'
import { namedPlaces } from './places'

const KEY = 'flowline.team.where'

export const savedPlace = (): Place | null => {
  try {
    const s = window.localStorage.getItem(KEY)
    return s ? (JSON.parse(s) as Place) : null
  } catch {
    return null
  }
}

/** "I'm at ..." for a phone: tap a named place and tell the server. Remembers the last choice on this phone. */
export function LocationPicker({ space, onChange }: { space: Space | null; onChange?: (p: Place | null) => void }) {
  const [open, setOpen] = useState(false)
  const [here, setHere] = useState<Place | null>(savedPlace)
  const [err, setErr] = useState<string | null>(null)
  const places = namedPlaces(space)

  // after a server restart it has forgotten where we are: say it again once
  useEffect(() => {
    const p = savedPlace()
    if (p) void api.setLocation({ label: p.label, x: p.x, y: p.y }).catch(() => undefined)
    onChange?.(p)
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, when the page opens
  }, [])

  const pick = (p: Place) => {
    setHere(p)
    setOpen(false)
    setErr(null)
    onChange?.(p)
    try {
      window.localStorage.setItem(KEY, JSON.stringify(p))
    } catch {
      /* private mode */
    }
    api.setLocation({ label: p.label, x: p.x, y: p.y }).catch((e: unknown) => setErr(e instanceof Error ? e.message : 'Could not tell the supervisor.'))
  }

  if (places.length === 0) return null
  return (
    <div className="where">
      <button type="button" className="where-btn" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className="muted">I'm at</span>
        <b>{here ? here.label : 'choose where you are'}</b>
        <span aria-hidden="true">{open ? '▴' : '▾'}</span>
      </button>
      {err && <div className="err-s">{err}</div>}
      {open && (
        <div className="where-list" role="listbox" aria-label="Where are you?">
          {places.map((p) => (
            <button key={p.label} type="button" role="option" aria-selected={here?.label === p.label} className={here?.label === p.label ? 'on' : ''} onClick={() => pick(p)}>
              {p.label}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
