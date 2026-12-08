import { useState, type FormEvent } from 'react'
import { ApiError, api } from '../api/client'
import { ThemeToggle } from './ThemeToggle'
import { LogoMark } from './Logo'
import type { Me, Role } from '../api/types'

const NAME_KEY = 'flowline_name'

function remembered(): string {
  try {
    return window.localStorage.getItem(NAME_KEY) ?? ''
  } catch {
    return ''
  }
}

/** Compact join card: shown when the server wants a room code and this browser has no session. */
export function Join({ onJoined, notice }: { onJoined: (me: Me) => void; notice?: string }) {
  const fromUrl = new URLSearchParams(window.location.search).get('room') ?? ''
  const [code, setCode] = useState(fromUrl.replace(/\D/g, '').slice(0, 4))
  const [name, setName] = useState(remembered)
  const [role, setRole] = useState<Role>('manager')
  const [err, setErr] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (code.length !== 4) return setErr('The room code is 4 digits.')
    if (!name.trim()) return setErr('Enter your name so the team knows who you are.')
    setBusy(true)
    setErr(null)
    api
      .join(code, name.trim(), role)
      .then((me) => {
        try {
          window.localStorage.setItem(NAME_KEY, me.name)
        } catch {
          /* ignore */
        }
        // staff always land on the phone task view; a ?room= link is no longer needed
        window.history.replaceState(null, '', window.location.pathname + (role === 'staff' ? '#/floor' : '#/'))
        onJoined(me)
      })
      .catch((e: unknown) => {
        if (e instanceof ApiError && e.status === 403) setErr('That room code is not right. Check the host screen.')
        else if (e instanceof ApiError && e.status === 429) setErr('Too many tries. Wait a minute and try again.')
        else setErr(e instanceof Error ? e.message : 'Could not reach the server.')
      })
      .finally(() => setBusy(false))
  }

  return (
    <div className="join-wrap">
      <ThemeToggle className="theme-corner" />
      <form className="card join" onSubmit={submit} aria-labelledby="join-h">
        <div className="wordmark join-mark">
          <LogoMark size={26} />
          <span>Flowline</span>
        </div>
        <h1 id="join-h">Join the Flowline demo</h1>
        <p className="muted small">Simulated shop floor. Nothing here is a real camera feed.</p>
        {notice && <div className="notice">{notice}</div>}
        <label>
          Room code
          <input
            className="input code mono"
            inputMode="numeric"
            pattern="[0-9]*"
            autoComplete="one-time-code"
            maxLength={4}
            placeholder="0000"
            value={code}
            onChange={(e) => setCode(e.target.value.replace(/\D/g, '').slice(0, 4))}
            autoFocus={!fromUrl}
          />
        </label>
        <label>
          Your name
          <input className="input" value={name} maxLength={24} autoComplete="given-name" placeholder="e.g. Aina" onChange={(e) => setName(e.target.value)} />
        </label>
        <div className="join-role" role="group" aria-label="Role">
          <button type="button" className={role === 'manager' ? 'on' : ''} aria-pressed={role === 'manager'} onClick={() => setRole('manager')}>
            <b>Manager</b>
            <span>iPad · decides</span>
          </button>
          <button type="button" className={role === 'staff' ? 'on' : ''} aria-pressed={role === 'staff'} onClick={() => setRole('staff')}>
            <b>Floor staff</b>
            <span>phone · acts</span>
          </button>
        </div>
        {err && (
          <div className="err" role="alert">
            {err}
          </div>
        )}
        <button type="submit" className="btn primary big" disabled={busy}>
          {busy ? 'Joining' : 'Join'}
        </button>
      </form>
    </div>
  )
}
