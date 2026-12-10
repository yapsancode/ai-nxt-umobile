import { useCallback, useEffect, useRef, useState } from 'react'
import { ApiError, api } from '../api/client'
import type { CheckinInfo, Ticket } from '../api/types'

// The customer's phone page (#/checkin). It is rendered by App BEFORE the join gate, so it never loads the
// dashboard shell, the top bar or the live stream. Everything here is plain fetch + timers (no rAF, no visibility).

const TERMS_V = 'v1'
const K_TICKET = 'flowline.checkin.ticket'
const K_MEMBER = 'flowline.checkin.member'
const K_TERMS = 'flowline.checkin.terms'

interface Remembered {
  id: string
  name?: string
  visits?: number
}

const lsGet = (k: string): string | null => {
  try {
    return localStorage.getItem(k)
  } catch {
    return null
  }
}
const lsSet = (k: string, v: string | null) => {
  try {
    if (v === null) localStorage.removeItem(k)
    else localStorage.setItem(k, v)
  } catch {
    /* private mode: the place is kept only while this page stays open */
  }
}
const readMember = (): Remembered | null => {
  try {
    const m = JSON.parse(lsGet(K_MEMBER) ?? 'null') as Remembered | null
    return m && typeof m.id === 'string' ? m : null
  } catch {
    return null
  }
}

const minText = (s: number) => (s < 45 ? 'under a minute' : `about ${Math.max(1, Math.round(s / 60))} min`)
const mmss = (s: number) => `${Math.floor(Math.max(0, s) / 60)}:${String(Math.floor(Math.max(0, s) % 60)).padStart(2, '0')}`
const people = (n: number) => (n === 1 ? '1 person' : `${n} people`)

const TERMS: string[] = [
  'This check-in gives you a place in line.',
  'A camera at the line counts people and, for a checked-in customer, follows their position in the line so the barrier can open at their turn. It does not recognise faces and no picture or video is kept.',
  'If you choose to become a member we keep a random member number, your first name if you give one, and the times you visit, to plan staffing. No phone number, no photo.',
  "You can leave the line, or use 'Forget me', at any time.",
  'This is a simulated demo.',
]

function Terms({ onClose }: { onClose: () => void }) {
  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    document.addEventListener('keydown', key)
    return () => document.removeEventListener('keydown', key)
  }, [onClose])
  return (
    <div className="ck-sheet-back" onClick={onClose}>
      <div className="ck-sheet" role="dialog" aria-modal="true" aria-label="Check-in terms" onClick={(e) => e.stopPropagation()}>
        <h2>Check-in terms</h2>
        <ol>
          {TERMS.map((t) => (
            <li key={t}>{t}</li>
          ))}
        </ol>
        <button type="button" className="ck-btn primary" onClick={onClose}>
          Close
        </button>
      </div>
    </div>
  )
}

export function CheckinApp() {
  const [info, setInfo] = useState<CheckinInfo | null>(null)
  const [infoErr, setInfoErr] = useState<string | null>(null)
  const [ticket, setTicket] = useState<Ticket | null>(null)
  const [token, setToken] = useState<string | null>(() => lsGet(K_TICKET))
  const [member, setMember] = useState<Remembered | null>(readMember)
  const [err, setErr] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [agree, setAgree] = useState(() => lsGet(K_TERMS) === TERMS_V && readMember() !== null)
  const [wantMember, setWantMember] = useState(false)
  const [name, setName] = useState('')
  const [terms, setTerms] = useState(false)
  const [now, setNow] = useState(() => Date.now())
  const first = useRef<number | null>(null) // people ahead when we first saw the ticket: the progress bar's start
  const buzzed = useRef(false)

  const adopt = useCallback((t: Ticket) => {
    setTicket(t)
    if (t.member) {
      const m: Remembered = { id: t.member.id, name: t.member.name, visits: t.member.visits }
      lsSet(K_MEMBER, JSON.stringify(m))
      setMember(m)
    }
  }, [])

  // one QR scan counted per page open (failures are ignored)
  useEffect(() => {
    void api.checkinScan()
  }, [])

  // the line as it is now, for the welcome screen (every 5 s)
  useEffect(() => {
    if (token) return
    let dead = false
    const load = () =>
      api
        .checkinInfo()
        .then((i) => !dead && (setInfo(i), setInfoErr(null)))
        .catch((e: Error) => !dead && setInfoErr(e.message))
    load()
    const id = window.setInterval(load, 5000)
    return () => {
      dead = true
      window.clearInterval(id)
    }
  }, [token])

  // the ticket, every 2 s; a 404 means it is no longer valid
  useEffect(() => {
    if (!token) return
    let dead = false
    const load = () =>
      api
        .ticket(token)
        .then((t) => !dead && (adopt(t), setErr(null)))
        .catch((e: unknown) => {
          if (dead) return
          if (e instanceof ApiError && e.status === 404) {
            lsSet(K_TICKET, null)
            setToken(null)
            setTicket(null)
            first.current = null
            buzzed.current = false
          } else setErr('Cannot reach the line. Trying again.')
        })
    load()
    const id = window.setInterval(load, 2000)
    return () => {
      dead = true
      window.clearInterval(id)
    }
  }, [token, adopt])

  // a clock for the countdown
  useEffect(() => {
    if (ticket?.status !== 'called') return
    const id = window.setInterval(() => setNow(Date.now()), 500)
    return () => window.clearInterval(id)
  }, [ticket?.status])

  // buzz once when it becomes our turn
  useEffect(() => {
    if (ticket?.status === 'called' && !buzzed.current) {
      buzzed.current = true
      try {
        navigator.vibrate?.(200)
      } catch {
        /* not supported */
      }
    }
    if (ticket?.status === 'waiting' && first.current === null) first.current = Math.max(1, ticket.ahead)
  }, [ticket])

  const run = (f: () => Promise<Ticket | void>) => {
    setBusy(true)
    setErr(null)
    f()
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(false))
  }

  const checkIn = () =>
    run(async () => {
      const body: Parameters<typeof api.checkin>[0] = { terms: TERMS_V }
      if (member) body.member_id = member.id
      else if (wantMember) body.join = name.trim() ? { name: name.trim().slice(0, 24) } : {}
      const t = await api.checkin(body)
      lsSet(K_TERMS, TERMS_V)
      lsSet(K_TICKET, t.token)
      first.current = null
      buzzed.current = false
      setToken(t.token)
      adopt(t)
    })

  const enter = () => token && run(async () => adopt(await api.ticketEnter(token)))
  const leave = () => token && run(async () => adopt(await api.ticketLeave(token)))
  const again = () => {
    lsSet(K_TICKET, null)
    setToken(null)
    setTicket(null)
    setErr(null)
    first.current = null
    buzzed.current = false
  }
  const forget = () => {
    if (!member) return
    run(async () => {
      await api.forgetMember(member.id)
      lsSet(K_MEMBER, null)
      lsSet(K_TERMS, null)
      setMember(null)
      setAgree(false)
    })
  }

  const noun = info?.lane_noun ?? 'checkout'
  const st = ticket?.status
  let body: React.ReactNode

  if (!token || !ticket) {
    // ---------------------------------------------------------------- a. welcome
    const barrierOn = info && info.barrier.mode !== 'off'
    body = infoErr && !info ? (
      <div className="ck-card">
        <h1>Check in</h1>
        <p className="ck-sub">{infoErr}</p>
      </div>
    ) : (
      <div className="ck-card">
        <div className="ck-kicker">{info?.site_name ?? 'Loading'}</div>
        <h1>{member ? `Welcome back${member.name ? `, ${member.name}` : ''}` : 'Check in to join the line'}</h1>
        {member && <p className="ck-sub">{member.visits ? `${member.visits} ${member.visits === 1 ? 'visit' : 'visits'} so far` : 'Good to see you again'}</p>}
        <p className="ck-now">
          {info
            ? barrierOn
              ? `About ${people(info.waiting)} ahead · ${minText(info.est_wait_s)}`
              : 'Check in'
            : ' '}
          {barrierOn && <span className="ck-est"> estimate · simulated</span>}
        </p>
        <label className="ck-check">
          <input type="checkbox" checked={agree} onChange={(e) => setAgree(e.target.checked)} />
          <span>
            I agree to the check-in terms{' '}
            <button type="button" className="ck-link" onClick={() => setTerms(true)}>
              Read the terms
            </button>
          </span>
        </label>
        <button type="button" className="ck-btn primary" disabled={busy || !agree || !info} onClick={checkIn}>
          {busy ? 'Checking in…' : 'Check in'}
        </button>
        {!member && (
          <>
            <label className="ck-check">
              <input type="checkbox" checked={wantMember} onChange={(e) => setWantMember(e.target.checked)} />
              <span>Become a member (optional)</span>
            </label>
            {wantMember && (
              <label className="ck-field">
                <span>First name (optional)</span>
                <input className="ck-input" maxLength={24} value={name} onChange={(e) => setName(e.target.value)} autoComplete="given-name" placeholder="First name" />
              </label>
            )}
          </>
        )}
        <p className="ck-priv">
          The camera counts people and never recognises faces. Joining is optional: a member is a random number, an optional first name and visit times. No phone number, no photo.{' '}
          <button type="button" className="ck-link" onClick={() => setTerms(true)}>
            Read the terms
          </button>
        </p>
        {member && (
          <button type="button" className="ck-link ck-forget" onClick={forget} disabled={busy}>
            Forget me
          </button>
        )}
      </div>
    )
  } else if (st === 'waiting') {
    // ---------------------------------------------------------------- b. waiting
    const f = first.current ?? Math.max(1, ticket.ahead)
    const pct = Math.round(Math.min(1, Math.max(0.06, 1 - ticket.ahead / f)) * 100)
    body = (
      <div className="ck-card">
        <div className="ck-kicker">Your place in the {noun} line</div>
        <div className="ck-num" aria-label={`Your number ${ticket.number}`}>{ticket.number}</div>
        <p className="ck-big">{ticket.ahead === 0 ? 'You are next' : `${people(ticket.ahead)} ahead of you`}</p>
        <p className="ck-sub">
          {minText(ticket.est_wait_s)} <span className="ck-est">estimate · simulated</span>
        </p>
        <div className="ck-bar" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100} aria-label="Progress in the line">
          <i style={{ width: `${pct}%` }} />
        </div>
        <p className="ck-sub">You can walk around; keep this page open.</p>
        <button type="button" className="ck-btn" disabled={busy} onClick={leave}>
          Leave the line
        </button>
      </div>
    )
  } else if (st === 'called') {
    // ---------------------------------------------------------------- c. your turn
    const left = ticket.enter_by ? (Date.parse(ticket.enter_by) - now) / 1000 : null
    body = (
      <div className="ck-card ck-go">
        <div className="ck-kicker">Your number {ticket.number}</div>
        <h1>It is your turn. Walk to the barrier.</h1>
        {left !== null && <div className="ck-count" role="timer">{left > 0 ? mmss(left) : '0:00'}</div>}
        <p className="ck-sub">{left !== null && left <= 0 ? 'Time is nearly up. Press the button if you are there.' : 'Press the button when you are at the barrier.'}</p>
        <button type="button" className="ck-btn primary" disabled={busy} onClick={enter}>
          I am at the barrier
        </button>
        <button type="button" className="ck-btn" disabled={busy} onClick={leave}>
          Leave the line
        </button>
      </div>
    )
  } else if (st === 'entered') {
    // ---------------------------------------------------------------- d. in
    body = (
      <div className="ck-card ck-go">
        <h1>You are in. Thank you.</h1>
        {ticket.member && <p className="ck-sub">Visit {ticket.member.visits} recorded</p>}
        <button type="button" className="ck-btn" onClick={again}>
          Done
        </button>
      </div>
    )
  } else {
    body = (
      <div className="ck-card">
        <h1>{st === 'expired' ? 'Your turn passed' : 'You left the line'}</h1>
        <p className="ck-sub">{st === 'expired' ? 'You did not reach the barrier in time, so your place was given up.' : 'Your place was released.'}</p>
        <button type="button" className="ck-btn primary" onClick={again}>
          Check in again
        </button>
      </div>
    )
  }

  return (
    <div className="ck">
      <header className="ck-top">
        <span className="ck-logo">Flowline</span>
        <span className="ck-sim">Simulated demo</span>
      </header>
      <main className="ck-main">
        {body}
        {err && (
          <div className="ck-err" role="alert">
            {err}
          </div>
        )}
      </main>
      <footer className="ck-foot">Simulated demo · the camera counts people, it does not recognise faces</footer>
      {terms && <Terms onClose={() => setTerms(false)} />}
    </div>
  )
}
