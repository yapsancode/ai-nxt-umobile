import { useEffect, useRef, useState, type FormEvent } from 'react'
import { ApiError, api } from '../api/client'
import type { AskAnswer, AskCapacity } from '../api/types'
import { Icon } from './Icon'
import { venueText, venueWords } from '../venueWords'
import { askToSimulate, proposalToSimulate, toLoad } from './askInputs'
import { getAutoAsk, setAutoStatus, useAutoAsk } from './askAuto'
import { aiLabel, useApp, useVenue } from '../util'

const examples = () => ['How many customers can we handle?', 'I expect 500 people today']
const sleep = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms))

/** The first suggestion follows the floor: a busy walkway or line asks how to reduce the crowd; a calm floor asks what it can do. */
export const adviseQuestion = (busy: boolean) => (busy ? 'How do we reduce the crowd?' : 'We are quiet. What can we do?')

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
function basedOn(a: AskAnswer): string {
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
  if (kind === 'capacity') return typeof a.capacity?.safe_per_min === 'number'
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

/** The capacity numbers as small facts, in the venue's words ("5 /min safe now", "10 /min with Checkout 2"). */
function capacityFacts(c: AskCapacity | null | undefined): { k: string; v: string }[] {
  if (!c) return []
  const out = [
    { k: 'safe now', v: `${c.safe_per_min} /min` },
    { k: `${c.people_in_line === 1 ? 'person fits' : 'people fit'} in line`, v: String(c.people_in_line) },
  ]
  if (c.safe_per_min_one_more !== undefined && c.one_more_label) out.push({ k: `with ${c.one_more_label}`, v: `${c.safe_per_min_one_more} /min` })
  out.push({ k: 'arriving now', v: `${Number.isInteger(c.now_per_min) ? c.now_per_min : c.now_per_min.toFixed(1)} /min` })
  return out
}

/** Ask AI: a question in plain words. Hides itself when the server has no /api/ask. */
export function AskBox({ onOpened }: { onOpened?: () => void }) {
  const venue = useVenue()
  const { frame, space } = useApp()
  const vw = venueWords(space)
  const busy = !!frame && (frame.alert.level !== 'ok' || frame.queue.length >= 4 || frame.passage.los >= 'C')
  const auto = useAutoAsk()
  const handledAuto = useRef(0)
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

  // the guided run asks through this box: type the question in, ask, show the suggestion, press Yes after ~2 s
  useEffect(() => {
    if (!ok || auto.status !== 'typing' || !auto.question || handledAuto.current === auto.run) return
    handledAuto.current = auto.run
    const mine = auto.run
    const question = auto.question
    const alive = () => getAutoAsk().run === mine
    void (async () => {
      setOpen(false)
      setAns(null)
      for (let i = 1; i <= question.length; i++) {
        if (!alive()) return
        setQ(question.slice(0, i))
        await sleep(35)
      }
      await sleep(300)
      if (!alive()) return
      setAutoStatus('asking')
      const a = await askNow(question)
      if (!alive()) return
      if (!a?.proposal) {
        setAutoStatus('nothing')
        return
      }
      setAutoStatus('suggested')
      await sleep(2000)
      if (!alive()) return
      proposalToSimulate(question, a)
      setOpen(false)
      onOpened?.()
      setAutoStatus('applied')
    })()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ok, auto.status, auto.run, auto.question])

  if (!ok) return null

  const ask = (text: string) => void askNow(text)

  const askNow = (text: string): Promise<AskAnswer | null> => {
    const question = text.trim()
    if (!question || since !== null) return Promise.resolve(null)
    const id = ++run.current
    setQ(question)
    setSince(Date.now())
    setAns(null)
    setErr(null)
    setOpen(true)
    return api
      .ask(question)
      .then((a) => {
        if (id !== run.current) return null
        if (!a) setErr('Ask is not available on this server.')
        else setAns(a)
        return a
      })
      .catch((e: unknown) => {
        if (id !== run.current) return null
        if (e instanceof ApiError && e.status === 404) setErr('Ask is not available on this server.')
        else if (e instanceof ApiError && e.status === 429) setErr('Busy, try again in a moment.')
        else setErr(e instanceof Error ? e.message : 'Could not get an answer.')
        return null
      })
      .finally(() => id === run.current && setSince(null))
  }

  const submit = (e: FormEvent) => {
    e.preventDefault()
    ask(q)
  }

  const waiting = since !== null
  const f = ans?.intent?.kind === 'advise' ? [] : ans?.intent?.kind === 'capacity' ? capacityFacts(ans.capacity) : facts(ans?.result)

  return (
    <div className="askbox">
      <form className="ask-row" onSubmit={submit}>
        <Icon name="spark" size={16} />
        <input
          className="ask-input"
          value={q}
          maxLength={200}
          onChange={(e) => setQ(e.target.value)}
          placeholder="Ask AI: how many people do you expect, or when to close the line?"
          aria-label="Ask AI a question"
        />
        <button type="submit" className="btn small primary" disabled={waiting || !q.trim()}>
          {waiting ? `${elapsed} s` : 'Ask'}
        </button>
      </form>
      <div className="ask-chips" role="group" aria-label="Example questions">
        {[adviseQuestion(busy), ...examples()].map((x) => (
          <button key={x} type="button" className="ask-chip" disabled={waiting} onClick={() => ask(x)}>
            {x}
          </button>
        ))}
      </div>
      {open && (waiting || ans || err) && (
        <div className="ask-answer" role="dialog" aria-label="Answer from Ask AI" aria-live="polite">
          <div className="ask-head">
            <span className="chip mono">{aiLabel(ans?.source ?? 'hy4')}</span>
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
              {ans.proposal && (
                <div className="ask-plan">
                  <ul className="ask-changes" aria-label="What would change">
                    {ans.proposal.changes.map((c) => (
                      <li key={`${c.control}-${c.lane ?? c.label}`}>
                        <b>{venueText(c.label, vw)}</b>
                        <span>
                          {c.from} <i aria-hidden>→</i> {c.to}
                        </span>
                      </li>
                    ))}
                  </ul>
                  {(ans.proposal.next?.length ?? 0) > 0 && (
                    <div className="ask-next" aria-label="What to do next">
                      <b>Next</b>
                      {ans.proposal.next?.map((n) => (
                        <span key={`${n.when}-${n.action}`}>
                          {n.when ? `About ${n.when}, ` : ''}
                          {n.when ? n.trigger : n.trigger.charAt(0).toUpperCase() + n.trigger.slice(1)}: {n.action}.
                        </span>
                      ))}
                    </div>
                  )}
                  <div className="ask-do">
                    <span className="ask-yesno">Do you want me to apply this?</span>
                    <button
                      type="button"
                      className="btn small primary"
                      title="Opens Simulate with these settings on the After side and runs both on the same customers. Nothing changes on the floor."
                      onClick={() => {
                        proposalToSimulate(q, ans)
                        setOpen(false)
                        onOpened?.()
                      }}
                    >
                      <Icon name="play" size={14} />
                      Yes, apply it
                    </button>
                    <button type="button" className="btn small" onClick={() => setOpen(false)}>
                      No thanks
                    </button>
                  </div>
                  <div className="muted small">
                    Numbers from the simulator · nothing changes on the live floor until you say so
                  </div>
                </div>
              )}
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
                  {ans.intent?.kind === 'advise'
                    ? 'from the live floor now'
                    : ans.intent?.kind === 'capacity'
                      ? 'simulated · empty floor, today’s set-up'
                      : basedOn(ans)}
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
