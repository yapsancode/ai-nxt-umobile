import { useEffect, useRef, useState } from 'react'
import { api } from '../api/client'
import type { PlanRequest, PlanResult, PlanSummary, Situation, WhatIfId } from '../api/types'
import { Icon } from '../components/Icon'
import { planErrorText } from '../components/Owner'
import { SimStage } from '../components/SimStage'
import { LEVEL_WORD, SHORT_LABEL, mmss, owner, useApp, type Tone } from '../util'

type Event = 'none' | 'bus_group' | 'staff_break' | 'lunch_rush'

const EVENTS: { v: Event; t: string }[] = [
  { v: 'none', t: 'Nothing' },
  { v: 'bus_group', t: 'Tour group arrives' },
  { v: 'staff_break', t: 'Cashier takes a break' },
  { v: 'lunch_rush', t: 'Lunch rush builds' },
]
const CHANGES: WhatIfId[] = ['do_nothing', 'open_lane_2', 'fold_line', 'reroute']
const SUPERMARKET_CHANGES: WhatIfId[] = [...CHANGES, 'single_line']
const WHENS: { v: number; t: string }[] = [
  { v: 0, t: 'Right away' },
  { v: 60, t: 'In 1 min' },
  { v: 120, t: 'In 2 min' },
  { v: 300, t: 'In 5 min' },
]

export function crowdWords(p: number): string {
  if (p === 0) return 'As busy as now'
  return p > 0 ? `${p}% busier` : `${-p}% quieter`
}

const num = (n: number) => (Math.abs(n - Math.round(n)) < 0.05 ? String(Math.round(n)) : n.toFixed(1))
const hm = (c: string | null | undefined) => (c ?? '').slice(0, 5)

/** Plain words for when the walkway stops being crowded. */
function clearWords(s: PlanSummary, endClock: string, lead: 'clear' | 'plain'): { text: string; tone: Tone } {
  if (s.walkway_clear_from_s === 0) return { text: lead === 'clear' ? 'Walkway never crowded' : 'never crowded', tone: 'green' }
  if (s.walkway_clear_from_s === null || !s.walkway_clear_clock) return { text: lead === 'clear' ? `Walkway still blocked at ${hm(endClock)}` : `still blocked at ${hm(endClock)}`, tone: 'red' }
  return { text: lead === 'clear' ? `Walkway clear from ${hm(s.walkway_clear_clock)}` : `clear from ${hm(s.walkway_clear_clock)}`, tone: 'green' }
}

function Seg<T extends string | number>({ value, options, onChange, label }: { value: T; options: { v: T; t: string }[]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="seg fill" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={String(o.v)} type="button" className={o.v === value ? 'on' : ''} onClick={() => onChange(o.v)}>
          {o.t}
        </button>
      ))}
    </div>
  )
}

function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="fr">
      <span className="fl">{label}</span>
      {children}
    </div>
  )
}

const ROWS: { label: string; f: (s: PlanSummary) => string }[] = [
  { label: 'Walkway blocked (min)', f: (s) => num(s.blocked_min) },
  { label: 'Average wait (m:ss)', f: (s) => mmss(s.avg_wait_s) },
  { label: 'Longest line (people)', f: (s) => String(s.peak_queue) },
  { label: 'Gave up (people)', f: (s) => String(s.gave_up) },
  { label: 'Extra staff (min)', f: (s) => num(s.extra_staff_min) },
]

export function Simulate() {
  const { frame, space, online } = useApp()
  const [from, setFrom] = useState<'live' | 'fresh'>('live')
  const [event, setEvent] = useState<Event>('none')
  const [crowd, setCrowd] = useState(0)
  const [svc, setSvc] = useState(10)
  const [lanes, setLanes] = useState<number>(1)
  const [change, setChange] = useState<WhatIfId>('do_nothing')
  const [when, setWhen] = useState(0)
  const [mins, setMins] = useState(15)
  const [nonce, setNonce] = useState(0)

  const [res, setRes] = useState<PlanResult | null>(null)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<string | null>(null)
  const [sent, setSent] = useState(false)
  const [sending, setSending] = useState(false)
  const [sendErr, setSendErr] = useState<string | null>(null)

  const reqId = useRef(0)
  const immediate = useRef(true)
  // take a fresh copy of the live floor when the view opens and on 'Copy live again';
  // every other adjustment re-runs from that same frozen moment
  const recopy = useRef(true)
  const liveLanes = useRef<number>(1)
  liveLanes.current = frame?.lanes_open ?? 1
  const hasFrame = frame !== null
  const maxTills = Math.max(1, frame?.lanes.filter((l) => l.kind === 'staffed').length ?? 2)
  const isMarket = frame?.site_id === 'mall-supermarket'
  const changes = isMarket ? SUPERMARKET_CHANGES : CHANGES

  // re-run about 400 ms after any change; answers that arrive late are ignored
  useEffect(() => {
    if (!hasFrame) return
    const id = ++reqId.current
    const delay = immediate.current ? 0 : 400
    immediate.current = false
    setBusy(true)
    const sit: Situation = event !== 'none' ? event : from === 'live' ? 'as_now' : 'normal'
    const req: PlanRequest = {
      from,
      situation: sit,
      crowd_pct: crowd,
      lanes: from === 'live' ? liveLanes.current : lanes,
      minutes: mins,
      action: change,
      action_at_s: when,
      ...(svc !== 10 ? { service_s: svc } : {}),
    }
    const t = window.setTimeout(() => {
      if (from === 'live' && recopy.current) {
        req.recopy = true
        recopy.current = false
      }
      api
        .plan(req)
        .then((r) => {
          if (id !== reqId.current) return
          setRes(r)
          setErr(null)
        })
        .catch((e) => id === reqId.current && setErr(planErrorText(e)))
        .finally(() => id === reqId.current && setBusy(false))
    }, delay)
    return () => window.clearTimeout(t)
  }, [hasFrame, from, event, crowd, svc, lanes, change, when, mins, nonce])

  useEffect(() => {
    setSent(false)
    setSendErr(null)
  }, [change, when, from, nonce])

  const copyAgain = () => {
    immediate.current = true
    recopy.current = true
    setFrom('live')
    setNonce((n) => n + 1)
  }

  const send = () => {
    setSending(true)
    setSendErr(null)
    api
      .dispatch(change)
      .then(() => setSent(true))
      .catch((e: Error) => setSendErr(e.message))
      .finally(() => setSending(false))
  }

  if (!frame) return <div className="card empty">{online ? 'Waiting for the first update' : 'Server offline. Retrying'}</div>

  const s0 = res?.baseline.samples[0]
  const start = s0
    ? from === 'live'
      ? `Copied from live at ${s0.clock} · ${s0.queue} in line · walkway ${LEVEL_WORD[s0.walkway_level].toLowerCase()}`
      : `Empty shop at ${s0.clock} · ${s0.lanes_open} ${s0.lanes_open === 1 ? 'till' : 'tills'}`
    : from === 'live'
      ? 'Copying the live floor…'
      : 'Setting up an empty shop…'

  const end = res?.baseline.samples[res.baseline.samples.length - 1]?.clock ?? ''
  const mine = res ? clearWords(res.suggested.summary, end, 'clear') : null
  const nothing = res ? clearWords(res.baseline.summary, end, 'plain') : null
  const doNothing = change === 'do_nothing'
  const canSend = from === 'live' && when === 0 && !doNothing

  return (
    <div className="ctl">
      {space && res ? (
        <SimStage res={res} space={space} />
      ) : (
        <section className="stage">
          <div className="empty">{err ?? 'Running the simulation…'}</div>
        </section>
      )}

      <aside className="rpanel simpanel">
        <section className="sec">
          <h4>1 · Starting point</h4>
          <div className="startline">{start}</div>
          <div className="fr tight">
            <span className="fl">Start from</span>
            <Seg
              value={from}
              label="Start from"
              options={[
                { v: 'live', t: 'Live now' },
                { v: 'fresh', t: 'Empty shop' },
              ]}
              onChange={(v) => {
                immediate.current = true
                setFrom(v)
              }}
            />
            <button type="button" className="btn small" onClick={copyAgain}>
              Copy live again
            </button>
          </div>
        </section>

        <section className="sec">
          <h4>2 · Adjust <span className="h4-sub">what happens next</span></h4>
          <div className="slider">
            <div className="slider-head">
              <label htmlFor="crowd">Crowd</label>
              <output>{crowdWords(crowd)}</output>
            </div>
            <input
              id="crowd"
              type="range"
              min={-50}
              max={100}
              step={5}
              value={crowd}
              style={{ ['--pct' as string]: `${((crowd + 50) / 150) * 100}%` }}
              onChange={(e) => setCrowd(Number(e.target.value))}
              aria-valuetext={crowdWords(crowd)}
            />
          </div>
          <div className="chipgrid" role="group" aria-label="Something happens">
            {EVENTS.map((e) => (
              <button key={e.v} type="button" className={`chipbtn ${event === e.v ? 'on' : ''}`} onClick={() => setEvent(e.v)}>
                {e.t}
              </button>
            ))}
          </div>
          <div className="fr tight spaced">
            <span className="fl">Seconds per customer</span>
            <div className="step">
              <button type="button" aria-label="Fewer seconds" disabled={svc <= 5} onClick={() => setSvc(svc - 5)}>−</button>
              <output>{svc} s</output>
              <button type="button" aria-label="More seconds" disabled={svc >= 40} onClick={() => setSvc(svc + 5)}>+</button>
            </div>
            {from === 'fresh' && (
              <>
                <span className="fl">Tills at start</span>
                <Seg
                  value={lanes}
                  label="Tills at start"
                  options={Array.from({ length: maxTills }, (_, i) => ({ v: i + 1, t: String(i + 1) }))}
                  onChange={(v) => setLanes(v as number)}
                />
              </>
            )}
          </div>
        </section>

        <section className="sec">
          <h4>3 · Your change</h4>
          <Seg value={change} label="Your change" options={changes.map((c) => ({ v: c, t: SHORT_LABEL[c] }))} onChange={setChange} />
          <Field label="Make the change">
            <Seg value={when} label="Make the change" options={WHENS} onChange={setWhen} />
          </Field>
          <Field label="Show the next">
            <Seg
              value={mins}
              label="Show the next"
              options={[10, 15, 20].map((m) => ({ v: m, t: `${m} min` }))}
              onChange={setMins}
            />
          </Field>
        </section>

        <section className={`sec result ${busy ? 'busy' : ''}`} aria-live="polite">
          <h4>
            Result {busy && <i className="spin" role="status" aria-label="Running" />}
          </h4>
          {err && <div className={err.startsWith('Planner is starting') ? 'notice' : 'err'}>{err}</div>}
          {!res && !err && <div className="muted small">Running the simulation…</div>}
          {res && mine && nothing && (
            <>
              {doNothing ? (
                <div className="headline">
                  <span className={`zchip ${nothing.tone}`}><i />{nothing.tone === 'green' ? 'Clear' : 'Blocked'}</span>
                  <b>Doing nothing: {nothing.text}</b>
                </div>
              ) : (
                <>
                  <div className="headline">
                    <span className={`zchip ${mine.tone}`}><i />{mine.tone === 'green' ? 'Clears' : 'Blocked'}</span>
                    <b>{mine.text}</b>
                  </div>
                  <div className="muted small">Doing nothing: {nothing.text}</div>
                </>
              )}
              <table className="rtbl">
                <thead>
                  <tr>
                    <th />
                    <th>{doNothing ? 'Doing nothing' : 'Your change'}</th>
                    {!doNothing && <th>Do nothing</th>}
                  </tr>
                </thead>
                <tbody>
                  {ROWS.map((r) => (
                    <tr key={r.label}>
                      <td>{r.label}</td>
                      <td className="y">{r.f(res.suggested.summary)}</td>
                      {!doNothing && <td className="n">{r.f(res.baseline.summary)}</td>}
                    </tr>
                  ))}
                </tbody>
              </table>
              {res.others.length > 0 && (
                <div className="others">
                  <div className="fl block">Other changes</div>
                  {res.others.map((o) => {
                    const c = clearWords(o.summary, end, 'plain')
                    return (
                      <button key={o.action} type="button" className="orow" onClick={() => setChange(o.action)} title={`Switch your change to: ${owner(o.label)}`}>
                        <span>{SHORT_LABEL[o.action] ?? owner(o.label)}</span>
                        <span className="muted">{c.text} · blocked {num(o.summary.blocked_min)} min</span>
                      </button>
                    )
                  })}
                </div>
              )}
              <div className="verdict-s muted">{owner(res.verdict)}</div>
            </>
          )}
        </section>

        {from === 'live' && !doNothing && (
        <footer className="simfoot">
          {canSend ? (
            <>
              <button type="button" className="btn primary" disabled={sending || sent} onClick={send}>
                <Icon name={sent ? 'check' : 'send'} size={14} />
                {sent ? 'Sent to floor team' : sending ? 'Sending…' : 'Send to floor team'}
              </button>
              {sendErr && <span className="err-s">{sendErr}</span>}
            </>
          ) : (
            <span className="muted small">Choose "Right away" to send this to the floor team.</span>
          )}
        </footer>
        )}
      </aside>
    </div>
  )
}
