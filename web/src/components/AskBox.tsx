import { useEffect, useRef, useState, type FormEvent } from 'react'
import { ApiError, api } from '../api/client'
import type { AskAnswer } from '../api/types'
import { Icon } from './Icon'
import { askToSimulate, toLoad } from './askInputs'
import { useVenue } from '../util'

const examples = (lanes: string) => ['I expect 500 people today', `How many ${lanes} at 12:30?`, 'When should we close the line tonight?']

// does this server have /api/ask? asked once per page load
let probe: Promise<boolean> | null = null
const askAvailable = () => (probe ??= api.has('/api/ask'))

/** Seconds since `since` (ms), ticking every second. */
function useElapsed(since: number | null): number {
  const [s, setS] = useState(0)
  useEffect(() => {
    if (since === null) return
    setS(0)
    const t = window.setInterval(() => setS(Math.floor((Date.now() - since) / 1000)), 1000)
    return () => window.clearInterval(t)
  }, [since])
  return s
}

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

/** "based on 4 past Wednesdays (synthetic)" from the server's inputs_used + intent. */
export function basedOn(a: AskAnswer): string {
  const d = a.inputs_used?.days_used
  const n = Array.isArray(d) ? d.length : typeof d === 'number' ? d : null
  const weekday = a.intent?.weekday ? cap(a.intent.weekday) : new Date().toLocaleDateString('en-GB', { weekday: 'long' })
  const syn = a.inputs_used?.synthetic === false ? '' : ' (synthetic)'
  if (n === null) return `based on past ${weekday}s${syn}`
  return `based on ${n} past ${weekday}${n === 1 ? '' : 's'}${syn}`
}

/** Only for answers about an expected crowd or staffing, and only when the server's own numbers (never the prose) give Simulate something to load. */
function canTry(a: AskAnswer): boolean {
  const kind = a.intent?.kind
  if (kind !== 'expected_crowd' && kind !== 'staffing' && kind !== 'closing') return false
  return toLoad('', a).peak_per_min !== null
}

/** A few scalar numbers from `result`, as small facts under the answer (labels in plain words). */
function facts(result: Record<string, unknown> | undefined): { k: string; v: string }[] {
  if (!result) return []
  const out: { k: string; v: string }[] = []
  for (const [k, v] of Object.entries(result)) {
    if (out.length >= 6) break
    if (typeof v === 'number' && Number.isFinite(v)) out.push({ k: k.replace(/_/g, ' '), v: Number.isInteger(v) ? String(v) : v.toFixed(1) })
    else if (typeof v === 'string' && v.length <= 12) out.push({ k: k.replace(/_/g, ' '), v })
  }
  return out
}

/** Ask HY4 a question in plain words. Hides itself when the server has no /api/ask. */
export function AskBox({ onOpened }: { onOpened?: () => void }) {
  const venue = useVenue()
  const [ok, setOk] = useState<boolean | null>(null)
  const [q, setQ] = useState('')
  const [since, setSince] = useState<number | null>(null)
  const [ans, setAns] = useState<AskAnswer | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [open, setOpen] = useState(false)
  const run = useRef(0)
  const elapsed = useElapsed(since)

  useEffect(() => {
    let dead = false
    void askAvailable().then((v) => !dead && setOk(v))
    return () => {
      dead = true
    }
  }, [])

  if (!ok) return null

  const ask = (text: string) => {
    const question = text.trim()
    if (!question || since !== null) return
    const id = ++run.current
    setQ(question)
    setSince(Date.now())
    setAns(null)
    setErr(null)
    setOpen(true)
    api
      .ask(question)
      .then((a) => {
        if (id !== run.current) return
        if (!a) setErr('Ask is not available on this server.')
        else setAns(a)
      })
      .catch((e: unknown) => {
        if (id !== run.current) return
        if (e instanceof ApiError && e.status === 404) setErr('Ask is not available on this server.')
        else if (e instanceof ApiError && e.status === 429) setErr('Busy, try again in a moment.')
        else setErr(e instanceof Error ? e.message : 'Could not get an answer.')
      })
      .finally(() => id === run.current && setSince(null))
  }

  const submit = (e: FormEvent) => {
    e.preventDefault()
    ask(q)
  }

  const waiting = since !== null
  const f = facts(ans?.result)

  return (
    <div className="askbox">
      <form className="ask-row" onSubmit={submit}>
        <Icon name="spark" size={16} />
        <input
          className="ask-input"
          value={q}
          maxLength={200}
          onChange={(e) => setQ(e.target.value)}
          placeholder="Ask HY4: how many people do you expect, or when to close the line?"
          aria-label="Ask HY4 a question"
        />
        <button type="submit" className="btn small primary" disabled={waiting || !q.trim()}>
          {waiting ? `${elapsed} s` : 'Ask'}
        </button>
      </form>
      <div className="ask-chips" role="group" aria-label="Example questions">
        {examples(venue.lanes).map((x) => (
          <button key={x} type="button" className="ask-chip" disabled={waiting} onClick={() => ask(x)}>
            {x}
          </button>
        ))}
      </div>
      {open && (waiting || ans || err) && (
        <div className="ask-answer" role="dialog" aria-label="Answer from HY4" aria-live="polite">
          <div className="ask-head">
            <span className="chip mono">{ans?.source === 'cli' ? 'HY4 (WorkBuddy CLI)' : 'HY4'}</span>
            <span className="ask-q">{q}</span>
            <button type="button" className="x" aria-label="Close" onClick={() => setOpen(false)}>
              <Icon name="close" size={16} />
            </button>
          </div>
          {waiting && (
            <div className="muted">
              <span className="spin" /> Asking the AI… {elapsed} s <span className="small">(usually a few seconds)</span>
            </div>
          )}
          {err && !waiting && <div className="notice">{err}</div>}
          {ans && !waiting && (
            <>
              <p className="ask-text">{ans.answer}</p>
              {f.length > 0 && (
                <div className="ask-facts">
                  {f.map((x) => (
                    <span key={x.k}>
                      <b>{x.v}</b> {x.k}
                    </span>
                  ))}
                </div>
              )}
              <div className="ask-foot">
                <span className="muted small">
                  {basedOn(ans)}
                  {ans.source === 'template' ? ' · built-in wording' : ''}
                </span>
                {canTry(ans) && (
                  <button
                    type="button"
                    className="btn small primary"
                    title="Opens Simulate with the customers per minute from this answer's numbers"
                    onClick={() => {
                      askToSimulate(q, ans)
                      setOpen(false)
                      onOpened?.()
                    }}
                  >
                    <Icon name="play" size={14} />
                    Try this in Simulate
                  </button>
                )}
              </div>
            </>
          )}
        </div>
      )}
    </div>
  )
}
