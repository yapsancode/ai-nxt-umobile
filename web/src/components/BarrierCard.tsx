import { useEffect, useState } from 'react'
import type { BarrierMode } from '../api/types'
import { QR } from './Presence'
import { CheckinRecordsDialog, useRecordsAvailable } from './CheckinRecordsDialog'
import { MODE_WORD, modeSentence, setBarrierMode, useBarrier } from './barrierStore'

const MODES: { m: BarrierMode; t: string }[] = [
  { m: 'off', t: 'Off' },
  { m: 'auto', t: 'Automatic' },
  { m: 'open', t: 'Open' },
  { m: 'closed', t: 'Closed' },
]
const KEY = 'flowline.barrier.card'
const mmss = (s: number) => `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, '0')}`

/** Manager's Team page: the customer check-in QR code, the barrier mode and today's numbers. Hidden when the server has no barrier. */
export function BarrierCard() {
  const b = useBarrier()
  const [open, setOpen] = useState(() => {
    try {
      return localStorage.getItem(KEY) !== '0'
    } catch {
      return true
    }
  })
  const [err, setErr] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [copied, setCopied] = useState(false)
  const [recs, setRecs] = useState(false)
  const recsOk = useRecordsAvailable()
  useEffect(() => {
    try {
      localStorage.setItem(KEY, open ? '1' : '0')
    } catch {
      /* private mode */
    }
  }, [open])
  // an older server (or solo mode) has no barrier: the card is not shown
  if (!b) return null

  // the page's own address plus the hash route, so it works behind any path or tunnel
  const url = `${window.location.origin}${window.location.pathname}#/checkin`
  const copy = () => {
    void navigator.clipboard?.writeText(url).then(() => {
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1500)
    })
  }
  const pick = (m: BarrierMode) => {
    setBusy(true)
    setErr(null)
    setBarrierMode(m)
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(false))
  }
  const t = b.today

  return (
    <section className="card bar-card" id="barrier-card" aria-label="Customer check-in">
      <div className="bar-head">
        <h2>Customer check-in</h2>
        <button type="button" className="linkbtn" onClick={() => setOpen(!open)} aria-expanded={open}>
          {open ? 'Hide' : 'Show'}
        </button>
      </div>
      {open && (
        <>
          <div className="bar-qr">
            <QR text={url} label="QR code for customer check-in" />
            <div className="bar-side">
              <div className="muted small">Customers scan this at the entrance to join the line.</div>
              <div className="bar-link">{url}</div>
              <button type="button" className="btn small" onClick={copy}>
                {copied ? 'Copied' : 'Copy link'}
              </button>
            </div>
          </div>
          <div className="seg bar-seg" role="group" aria-label="Barrier mode">
            {MODES.map((x) => (
              <button key={x.m} type="button" className={b.mode === x.m ? 'on' : ''} disabled={busy} aria-pressed={b.mode === x.m} onClick={() => pick(x.m)}>
                {x.t}
              </button>
            ))}
          </div>
          {err && <div className="err">{err}</div>}
          <p className="bar-note">
            {modeSentence(b)} {b.mode !== 'off' && <>Gate is {b.state === 'open' ? 'open' : 'closed'} now ({MODE_WORD[b.mode]}).</>}
          </p>
          <div className="bar-nums three">
            <div className="bar-num"><b>{b.in_line}</b><span>in line now</span></div>
            <div className="bar-num"><b>{b.waiting}</b><span>waiting to be called</span></div>
            <div className="bar-num"><b>{b.called}</b><span>called</span></div>
          </div>
          <div className="bar-nums">
            <div className="bar-num"><b>{t.checkins}</b><span>check-ins today</span></div>
            <div className="bar-num"><b>{t.members}</b><span>members</span></div>
            <div className="bar-num"><b>{t.returning}</b><span>returning</span></div>
            <div className="bar-num"><b>{t.avg_wait_s > 0 ? mmss(t.avg_wait_s) : '–'}</b><span>average wait</span></div>
          </div>
          <a className="linkbtn small" href="#/evaluation?customers" style={{ alignSelf: 'flex-start' }}>
            See customer numbers
          </a>
          {recsOk && (
            <button type="button" className="btn small" style={{ alignSelf: 'flex-start' }} onClick={() => setRecs(true)}>
              View records
            </button>
          )}
          <p className="bar-note">
            Held at the barrier (simulated customers): {b.held_sim} · {b.stored === 'sqlite' ? 'Saved in the database' : 'Kept in memory only'}
          </p>
        </>
      )}
      {recs && <CheckinRecordsDialog onClose={() => setRecs(false)} />}
    </section>
  )
}
