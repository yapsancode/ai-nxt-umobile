import { useEffect, useMemo, useRef, useState } from 'react'
import { api } from '../api/client'
import type { Frame, LineMode, PlanEventKind, PlanRequest, PlanResult, PlanSummary, ScenarioControls, WhatIfId } from '../api/types'
import { ControlPanel } from '../components/ControlPanel'
import { Icon } from '../components/Icon'
import { planErrorText } from '../components/Owner'
import { SimGraphStage } from '../components/SimGraphStage'
import { AskBox } from '../components/AskBox'
import { CompareFixes } from '../components/CompareFixes'
import { VideoStart } from '../components/VideoStart'
import { ASK_EVENT, takeAskLoad, type AskLoad } from '../components/askInputs'
import type { AskNext, AskProposal } from '../api/types'
import { SendTo, type Assignee } from '../components/team/SendTo'
import { markersFromEdits } from '../components/chart/markers'
import {
  NO_EDITS,
  editCheckout,
  editsActive,
  fromPlanStart,
  panelRequest,
  sendActions,
  sideSummary,
  startFromLive,
  type CompareMode,
  type PanelEdits,
  type PanelStart,
  type Side,
  type TwoSides,
} from '../components/panelState'
import { hasBarriers, moveLabel, moveShort } from '../barriers'
import { venueText, venueWords } from '../venueWords'
import { isSelfService } from '../api/types'
import { ACTION_LABEL, LEVEL_WORD, SHORT_LABEL, mmss, owner, useApp, type Tone } from '../util'

const num = (n: number) => (Math.abs(n - Math.round(n)) < 0.05 ? String(Math.round(n)) : n.toFixed(1))
const hm = (c: string | null | undefined) => (c ?? '').slice(0, 5)

/** Plain words for when the walkway stops being crowded. */
function clearWords(s: PlanSummary, endClock: string, lead: 'clear' | 'plain'): { text: string; tone: Tone } {
  if (s.walkway_clear_from_s === 0) return { text: lead === 'clear' ? 'Walkway never crowded' : 'never crowded', tone: 'green' }
  if (s.walkway_clear_from_s === null || !s.walkway_clear_clock) return { text: lead === 'clear' ? `Walkway still blocked at ${hm(endClock)}` : `still blocked at ${hm(endClock)}`, tone: 'red' }
  return { text: lead === 'clear' ? `Walkway clear from ${hm(s.walkway_clear_clock)}` : `clear from ${hm(s.walkway_clear_clock)}`, tone: 'green' }
}

const ROWS: { label: string; f: (s: PlanSummary) => string }[] = [
  { label: 'Walkway blocked (min)', f: (s) => num(s.blocked_min) },
  { label: 'Average wait (m:ss)', f: (s) => mmss(s.avg_wait_s) },
  { label: 'Longest line (people)', f: (s) => String(s.peak_queue) },
  { label: 'Gave up (people)', f: (s) => String(s.gave_up) },
  { label: 'Extra staff (min)', f: (s) => num(s.extra_staff_min) },
  {
    // resource use: share of their open time the staffed checkouts spent serving
    label: 'Checkouts busy',
    f: (s) => {
      const b = (s.checkout_busy ?? []).filter((c) => !c.label.startsWith('Self'))
      return b.length === 0 ? '—' : b.map((c) => `${Math.round(c.busy_pct)}%`).join(' / ')
    },
  },
]

/** `40 s` / `4 min`, as the server words a walkway time. */
const blockedWords = (m: number) => (m < 0.05 ? '0 s' : m < 1 ? `${Math.round(m * 60)} s` : `${Math.round(m)} min`)

/** The AI's plan as short words for the banner: "Open Counter 2, folded line, about 6 people per line". */
const planWords = (p: AskProposal) =>
  p.changes
    .map((c) => (c.control === 'lanes' ? c.label : c.control === 'line' || c.control === 'line_hold' || c.control === 'cutoff' ? c.to : `${c.to} per line`))
    .join(', ')

/** "About 12:25, when the line is back to about 3 people: close Checkout 2 and free the cashier." */
const nextWords = (n: AskNext) => `${n.when ? `about ${n.when}, ` : ''}${n.trigger}: ${n.action}`

/** The note on the After side when the plan holds or cuts off the line: "Line held at 5 · Line closed until the line is down to 3". */
export const lineRuleNote = (e: { lineHold?: number | null; cutoffUntil?: number | null }, closedUntil?: string | null) =>
  [
    e.cutoffUntil != null ? (closedUntil ? `Line closed until ${closedUntil}` : `Line closed until it is down to ${e.cutoffUntil}`) : null,
    e.lineHold != null ? `Line held at ${e.lineHold}` : null,
  ]
    .filter(Boolean)
    .join(' · ')

/** A plan from the Ask box that is applied to the After side (the question, who worded it, the plan). */
interface Applied {
  question: string
  source: string | null
  plan: AskProposal
}

export function Simulate() {
  const { frame, space, online } = useApp()
  const vw = venueWords(space)
  const [from, setFrom] = useState<'live' | 'fresh'>('live')
  /** The fresh start came from the measured clip ("Simulate from this clip"). */
  const [viaVideo, setViaVideo] = useState(false)
  const [edits, setEdits] = useState<PanelEdits>(NO_EDITS)
  // Compare: 'fix' = one change against doing nothing (the default); 'two' = two situations of your own, A and B
  const [cmp, setCmp] = useState<CompareMode>('fix')
  const two = cmp === 'two'
  const [sides, setSides] = useState<TwoSides | null>(null)
  const [side, setSide] = useState<Side>('A')
  const [pair, setPair] = useState<Record<Side, PlanResult> | null>(null)
  /** Each side's last answer by request, so editing one side runs only that side (same frozen copy, same seed). */
  const pairCache = useRef<Partial<Record<Side, { key: string; res: PlanResult }>>>({})
  /** The side the panel is editing: A fix edits, or A / B. */
  const cur: PanelEdits = two && sides ? sides[side] : edits
  const [mins, setMins] = useState(15)
  const [nonce, setNonce] = useState(0)
  // the live floor as it was when this copy was taken (the starting point must not tick along with the clock)
  const [snap, setSnap] = useState<{ c: ScenarioControls | null; frame: Frame } | null>(null)

  const [res, setRes] = useState<PlanResult | null>(null)
  const [resFrom, setResFrom] = useState<'live' | 'fresh'>('live')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<string | null>(null)
  const [sent, setSent] = useState(false)
  const [sending, setSending] = useState(false)
  const [sendErr, setSendErr] = useState<string | null>(null)
  // "Apply to the live floor": the plan from Ask AI set straight on the live controls
  const [liveBusy, setLiveBusy] = useState(false)
  const [liveDone, setLiveDone] = useState(false)
  const [liveErr, setLiveErr] = useState<string | null>(null)
  const [assignee, setAssignee] = useState<Assignee>(null)

  // "Open in Simulate" from the Ask box: use the inputs the answer was based on
  const [askLoad, setAskLoad] = useState<AskLoad | null>(null)
  // "Yes, apply it": the AI's control plan, waiting for the starting point to be known, then applied to the After side
  const [pendingPlan, setPendingPlan] = useState<AskLoad | null>(null)
  const [applied, setApplied] = useState<Applied | null>(null)
  const [showResult, setShowResult] = useState(false)
  const [appliedCount, setAppliedCount] = useState(0)
  useEffect(() => {
    const apply = (l: AskLoad | null) => {
      if (!l) return
      if (l.proposal) {
        // run on the very copy of the live floor the answer was made from, so the numbers match it
        recopy.current = false
        immediate.current = true
        setCmp('fix')
        setFrom('live')
        setViaVideo(false)
        setAskLoad(null)
        setPendingPlan(l)
        return
      }
      setAskLoad(l)
      setCmp('fix')
      if (l.capacity) {
        // a capacity answer was measured from an empty shop: start there, one customer a minute above the safe rate
        recopy.current = false
        immediate.current = true
        setViaVideo(false)
        setFrom('fresh')
      }
      if (l.peak_per_min !== null) setEdits((e) => ({ ...e, customers: Math.max(0, Math.min(30, Math.round(l.peak_per_min!))) }))
    }
    apply(takeAskLoad())
    const f = (ev: Event) => apply((ev as CustomEvent<AskLoad>).detail)
    window.addEventListener(ASK_EVENT, f)
    return () => window.removeEventListener(ASK_EVENT, f)
  }, [])

  const reqId = useRef(0)
  const immediate = useRef(true)
  /** Last request sent; the Compare fixes table re-runs each option from these same conditions. */
  const lastReq = useRef<PlanRequest | null>(null)
  // take a fresh copy of the live floor when the view opens and on 'Copy live again';
  // every other adjustment re-runs from that same frozen moment
  const recopy = useRef(true)
  const liveLanes = useRef<number>(1)
  liveLanes.current = frame?.lanes_open ?? 1
  const hasFrame = frame !== null

  const takeSnap = (f: Frame) => {
    api
      .scenario()
      .then((c) => setSnap({ c, frame: f }))
      .catch(() => setSnap({ c: null, frame: f }))
  }
  const firstFrame = useRef<Frame | null>(null)
  firstFrame.current = frame
  useEffect(() => {
    if (hasFrame && !snap && firstFrame.current) takeSnap(firstFrame.current)
  }, [hasFrame, snap])

  // where the panel starts from: the server's answer when it sends one, else the live floor / site as we know it
  const start: PanelStart | null = useMemo(() => {
    const sr = two ? (pair?.A ?? res) : res
    if (sr?.start && resFrom === from) return fromPlanStart(sr.start)
    if (!snap) return null
    const live = startFromLive(snap.c, snap.frame, vw)
    if (from === 'live') return live
    const firstStaffed = live.checkouts.findIndex((c) => !isSelfService(c.kind))
    return { ...live, clock: '12:00', line: 'normal', checkouts: live.checkouts.map((c, i) => (isSelfService(c.kind) ? c : { ...c, open: i === firstStaffed })) }
  }, [res, pair, two, resFrom, from, snap])
  const startRef = useRef<PanelStart | null>(null)
  startRef.current = start

  // "Check first" from the quiet-time advice on Live (#/simulate?close=<id>): Before keeps that
  // checkout open, After closes it right away, on the same customers.
  const closeAsked = useRef<string | null>(new URLSearchParams(window.location.hash.split('?')[1] ?? '').get('close'))
  useEffect(() => {
    const id = closeAsked.current
    if (!id || !start || from !== 'live') return
    closeAsked.current = null
    setEdits((e) => editCheckout(e, start, id, { open: false, at_s: 0 }))
    window.history.replaceState(null, '', '#/simulate')
  }, [start, from])

  useEffect(() => {
    const l = pendingPlan
    if (!l?.proposal || !start || from !== 'live') return
    const checkouts: PanelEdits['checkouts'] = {}
    let line: LineMode | null = null
    let lineLimit: number | null = null
    let lineHold: number | null = null
    let cutoffUntil: number | null = null
    for (const c of l.proposal.changes) {
      if (c.control === 'lanes' && c.lane) checkouts[c.lane] = { open: c.value === 'open', at_s: 0 }
      else if (c.control === 'line') line = c.value as LineMode
      else if (c.control === 'line_limit') lineLimit = Number(c.value)
      else if (c.control === 'line_hold') lineHold = Number(c.value)
      else if (c.control === 'cutoff') cutoffUntil = Number(c.value)
    }
    setPendingPlan(null)
    immediate.current = true
    setEdits({ ...NO_EDITS, checkouts, line, lineAt: 0, lineLimit, lineHold, cutoffUntil })
    setNonce((n) => n + 1)
    setApplied({ question: l.question, source: l.source ?? null, plan: l.proposal })
    setLiveDone(false)
    setLiveErr(null)
    setShowResult(false)
    setAppliedCount((n) => n + 1)
  }, [pendingPlan, start, from])
  // the result line appears after about 20 s of watching the two runs
  useEffect(() => {
    if (!applied) return
    const t = window.setTimeout(() => setShowResult(true), 20000)
    return () => window.clearTimeout(t)
  }, [applied])

  // re-run about 400 ms after any change; answers that arrive late are ignored
  useEffect(() => {
    if (!hasFrame || (two && !sides)) return
    const id = ++reqId.current
    const delay = immediate.current ? 0 : 400
    immediate.current = false
    setBusy(true)
    const t = window.setTimeout(() => {
      const st = startRef.current
      // the frozen copy is retaken at most once per run, on the first request sent
      let retake = false
      if (from === 'live' && recopy.current) {
        retake = true
        recopy.current = false
        pairCache.current = {}
      }
      if (two && sides) {
        // one request per side, one after the other (the server allows one plan at a time); only the first can retake the copy
        void (async () => {
          try {
            const out: Partial<Record<Side, PlanResult>> = {}
            for (const k of ['A', 'B'] as const) {
              const req = panelRequest(sides[k], st, from, mins, liveLanes.current)
              const key = JSON.stringify(req)
              const hit = pairCache.current[k]
              if (hit && hit.key === key) {
                out[k] = hit.res
                continue
              }
              if (retake) {
                req.recopy = true
                retake = false
              }
              const r = await api.plan(req)
              if (id !== reqId.current) return
              pairCache.current[k] = { key, res: r }
              out[k] = r
            }
            if (id !== reqId.current) return
            setPair({ A: out.A!, B: out.B! })
            setResFrom(from)
            setErr(null)
          } catch (e) {
            if (id === reqId.current) setErr(planErrorText(e))
          } finally {
            if (id === reqId.current) setBusy(false)
          }
        })()
        return
      }
      const req: PlanRequest = panelRequest(edits, st, from, mins, liveLanes.current)
      if (retake) req.recopy = true
      lastReq.current = req
      api
        .plan(req)
        .then((r) => {
          if (id !== reqId.current) return
          setRes(r)
          setResFrom(from)
          setErr(null)
        })
        .catch((e) => id === reqId.current && setErr(planErrorText(e)))
        .finally(() => id === reqId.current && setBusy(false))
    }, delay)
    return () => window.clearTimeout(t)
  }, [hasFrame, from, edits, sides, two, mins, nonce])

  useEffect(() => {
    setSent(false)
    setSendErr(null)
  }, [edits, from, nonce])

  /** Switch between "From live" (one fix against doing nothing) and "Custom situations" (A and B). A fix's edits stay as they are; A and B are seeded from them the first time. */
  const switchCompare = (m: CompareMode) => {
    if (m === cmp) return
    immediate.current = true
    if (m === 'two') {
      setSides((s0) => s0 ?? { A: edits, B: edits })
      setPair(null)
    }
    setCmp(m)
  }
  /** Clear every change on the side(s) in use, back to the starting point. */
  const clearEdits = () => {
    setEdits(NO_EDITS)
    setSides((s0) => s0 && { A: NO_EDITS, B: NO_EDITS })
  }

  const restart = (f: 'live' | 'fresh') => {
    immediate.current = true
    setViaVideo(false)
    clearEdits()
    setFrom(f)
    if (f === 'live' && frame) {
      recopy.current = true
      takeSnap(frame)
      setNonce((n) => n + 1)
    }
  }
  const copyAgain = () => {
    immediate.current = true
    setViaVideo(false)
    recopy.current = true
    clearEdits()
    setFrom('live')
    if (frame) takeSnap(frame)
    setNonce((n) => n + 1)
  }

  const set = (f: (e: PanelEdits) => PanelEdits) => (two ? setSides((s0) => (s0 ? { ...s0, [side]: f(s0[side]) } : s0)) : setEdits((e) => f(e)))
  const toggleEvent = (k: PlanEventKind) =>
    set((e) => ({ ...e, events: e.events.some((x) => x.kind === k) ? e.events.filter((x) => x.kind !== k) : [...e.events, { kind: k, at_s: 120 }] }))
  const setLine = (m: LineMode) => set((e) => ({ ...e, line: start && m === start.line ? null : m }))

  /** Try one of the "other changes" in the panel. */
  const tryStock = (a: WhatIfId) => {
    if (!start) return
    if (a === 'open_lane_2') {
      const next = start.checkouts.find((c) => !isSelfService(c.kind) && !c.open && cur.checkouts[c.id]?.open === undefined)
      if (next) set((e) => editCheckout(e, start, next.id, { open: true, at_s: 0 }))
    } else if (a === 'fold_line') setLine('folded')
    else if (a === 'reroute') setLine('into_aisle')
    else if (a === 'single_line') setLine('shared')
    set((e) => ({ ...e, lineAt: 0 }))
  }

  const sendPlan = start ? sendActions(edits, start) : { actions: [], later: false, unsendable: false }
  const send = async () => {
    setSending(true)
    setSendErr(null)
    try {
      for (const a of sendPlan.actions) await api.dispatch(a, assignee)
      setSent(true)
    } catch (e) {
      setSendErr(e instanceof Error ? e.message : String(e))
    } finally {
      setSending(false)
    }
  }

  // line option preview: hover/focus, or ~4 s after a pick
  const [previews, setPreviews] = useState<Partial<Record<string, [number, number][]>> | null>(null)
  const [hoverMode, setHoverMode] = useState<LineMode | null>(null)
  const [pickedMode, setPickedMode] = useState<LineMode | null>(null)
  const pickTimer = useRef<number | undefined>(undefined)
  const siteKey = frame?.site_id ?? space?.id ?? ''
  useEffect(() => {
    let dead = false
    setPreviews(null)
    api.linePreview().then((p) => !dead && setPreviews(p ?? null)).catch(() => undefined)
    return () => {
      dead = true
    }
  }, [siteKey])
  useEffect(() => () => window.clearTimeout(pickTimer.current), [])
  const clickPreview = (m: LineMode) => {
    setPickedMode(m)
    window.clearTimeout(pickTimer.current)
    pickTimer.current = window.setTimeout(() => setPickedMode(null), 4000)
  }
  const shownMode = hoverMode ?? pickedMode
  const previewKey = shownMode === 'folded' ? 'folded' : shownMode === 'into_aisle' ? 'into_aisle' : shownMode === 'normal' ? 'normal' : null
  const previewPath = previewKey ? (previews?.[previewKey] ?? null) : null

  // "Two situations": the stage and table read A as the left run and B as the right one
  const twoRes = useMemo<PlanResult | null>(() => (pair ? { ...pair.A, baseline: pair.A.suggested, suggested: pair.B.suggested } : null), [pair])

  if (!frame) return <div className="card empty">{online ? 'Waiting for the first update' : 'Server offline. Retrying'}</div>

  const startRes = two ? (pair?.A ?? res) : res
  const s0 = startRes?.baseline.samples[0]
  const openNow = start?.checkouts.filter((c) => c.open).length ?? 0
  const startText = s0
    ? from === 'live'
      ? `Copied from live at ${s0.clock.slice(0, 5)} · ${s0.queue} in line · walkway ${LEVEL_WORD[s0.walkway_level].toLowerCase()}`
      : `${viaVideo ? 'From the clip' : 'Empty shop'} at ${s0.clock.slice(0, 5)} · ${openNow} ${openNow === 1 ? vw.lane : vw.lanes} open${viaVideo && edits.customers !== null ? ` · ${edits.customers} customers a minute` : ''}`
    : from === 'live'
      ? 'Copying the live floor…'
      : 'Setting up an empty shop…'

  const end = startRes?.baseline.samples[startRes.baseline.samples.length - 1]?.clock ?? ''
  const mine = res ? clearWords(res.suggested.summary, end, 'clear') : null
  const nothing = res ? clearWords(res.baseline.summary, end, 'plain') : null
  const changed = editsActive(edits)
  const sideText = (k: Side) => (start && sides ? sideSummary(sides[k], start, vw.lane, vw.lanes) : '')
  const stageRes = two ? twoRes : res
  const doNothing = !changed
  const closeId = start ? Object.keys(edits.checkouts).find((id) => edits.checkouts[id].open === false) : undefined
  const closeName = start?.checkouts.find((c) => c.id === closeId)?.label ?? `a ${vw.lane}`
  const canSend = from === 'live' && !sendPlan.later && sendPlan.actions.length > 0
  // a hold or cut-off has no stock response to send: the team's tasks are open / close a lane and the line layout
  const ruleNote =
    edits.lineHold != null || edits.cutoffUntil != null
      ? 'Holding or cutting off the line cannot be sent as a task yet: tell the team directly.'
      : ''
  // people asked to come back in the After run (the Before run never has the hold or the cut-off)
  const askedBack = res ? Math.max(0, (res.suggested.summary.balked ?? 0) - (res.baseline.summary.balked ?? 0)) : 0
  // when a cut-off reopens, as a clock time on the After run's own samples
  const reopenAt = res?.suggested.summary.line_reopened_at_s
  const reopenClock = reopenAt === undefined ? null : (res?.suggested.samples.find((s) => s.t >= reopenAt)?.clock.slice(0, 5) ?? null)

  /** Set the Ask AI plan on the live floor's own controls (lanes open or closed, line layout), then show Live. */
  const applyLive = () => {
    if (!applied) return
    const checkouts = applied.plan.changes.filter((c) => c.control === 'lanes' && c.lane).map((c) => ({ id: c.lane as string, open: c.value === 'open' }))
    const line = applied.plan.changes.find((c) => c.control === 'line')?.value as LineMode | undefined
    const hold = applied.plan.changes.find((c) => c.control === 'line_hold')
    const cutoff = applied.plan.changes.some((c) => c.control === 'cutoff')
    if (!checkouts.length && !line && !hold) {
      setLiveErr('Nothing here can be set on the live floor. Send it to the team as a task.')
      return
    }
    setLiveBusy(true)
    setLiveErr(null)
    api
      .setScenario({
        ...(checkouts.length ? { checkouts } : {}),
        ...(line ? { line } : {}),
        // the hold is the floor's own rule: a customer who sees more than N in the shortest line is asked to come back
        ...(hold ? { behaviour: { ...(snap?.c?.behaviour ?? {}), balk_at: Number(hold.value) } } : {}),
      })
      .then(() => {
        setLiveDone(true)
        // a cut-off cannot be set on the live floor: stay here so the note about it stays in view
        if (!cutoff) window.location.hash = '#/live'
      })
      .catch((e) => setLiveErr(e instanceof Error ? e.message : 'Could not change the live floor'))
      .finally(() => setLiveBusy(false))
  }

  const above = (
    <>
      <AskBox />
      {!two && applied && (
        <div className="askload ask-applied" role="status">
          <span>
            <b>Applied from Ask AI:</b> {planWords(applied.plan)} · both sides run on the same customers
            {showResult && res && editsActive(edits) && (
              <>
                {' · '}
                <b>
                  {res.suggested.summary.blocked_min < 0.05
                    ? `Walkway stays clear instead of blocked ${blockedWords(res.baseline.summary.blocked_min)}`
                    : `Walkway blocked ${blockedWords(res.suggested.summary.blocked_min)} instead of ${blockedWords(res.baseline.summary.blocked_min)}`}
                </b>
                {` · average wait ${mmss(res.suggested.summary.avg_wait_s)} instead of ${mmss(res.baseline.summary.avg_wait_s)}`}
                {askedBack > 0 && ` · ${askedBack} ${askedBack === 1 ? 'person' : 'people'} asked to come back later`}
              </>
            )}
            {(applied.plan.next?.length ?? 0) > 0 && (
              <>
                {' · '}
                <b>Next:</b> {applied.plan.next?.map(nextWords).join('. Then ')}
              </>
            )}
          </span>
          {liveDone ? (
            <span className="ok small">Set on the live floor</span>
          ) : (
            <button type="button" className="btn small" onClick={applyLive} disabled={liveBusy} title="Sets these controls on the live floor now: opens or closes the lanes and changes the line. No task is sent to the team.">
              Apply to the live floor
            </button>
          )}
          {liveErr && <span className="err small">{liveErr}</span>}
          {applied.plan.changes.some((c) => c.control === 'cutoff') && (
            <span className="muted small" role="note">
              Cut-off is shown in Simulate only; send it to the team as a task
            </span>
          )}
          <button type="button" className="linkbtn small" onClick={() => setApplied(null)}>
            Hide
          </button>
        </div>
      )}
      {askLoad && (
        <div className="askload" role="status">
          <span>
            Loaded from your question: “{askLoad.question}”
            {askLoad.capacity
              ? ` · ${Math.round(askLoad.peak_per_min ?? 0)} customers a minute from an empty shop, one more than the ${askLoad.capacity.safe_per_min} a minute that stayed safe`
              : askLoad.peak_per_min !== null
                ? ` · busiest time about ${Math.round(askLoad.peak_per_min)} customers a minute`
                : ''}
            {askLoad.days_used !== null ? ` · based on ${askLoad.days_used} past ${askLoad.weekday ? `${askLoad.weekday}s` : 'days'}${askLoad.synthetic ? ' (synthetic)' : ''}` : ''}
          </span>
          <button type="button" className="linkbtn small" onClick={() => setAskLoad(null)}>
            Hide
          </button>
        </div>
      )}
    </>
  )

  return (
    <div className="ctl">
      {space && stageRes ? (
        <SimGraphStage key={cmp} res={stageRes} space={space} markers={two ? [] : markersFromEdits(edits, start, stageRes.suggested, hasBarriers(space))} previewPath={previewPath} noDoNothing={!two && doNothing} above={above} sideBySide={appliedCount} afterNote={two ? undefined : lineRuleNote(edits, reopenClock)} two={two ? { a: sideText('A'), b: sideText('B') } : undefined} />
      ) : (
        <div className="simleft">
          {above}
          <section className="stage">
            <div className="empty">{err ?? 'Running the simulation…'}</div>
          </section>
        </div>
      )}

      <aside className="rpanel simpanel">
        <div className="simscroll">
          {start ? (
            <ControlPanel
              mode="plan"
              start={start}
              edits={cur}
              onCustomers={(n) => set((e) => ({ ...e, customers: n === start.customers ? null : n }))}
              onPassers={(n) => set((e) => ({ ...e, passers: n === start.passers ? null : n }))}
              behaviourPreset={edits.behaviourPreset}
              onBehaviourPreset={(v) => set((e) => ({ ...e, behaviourPreset: v }))}
              onCheckout={(id, patch) => set((e) => editCheckout(e, start, id, patch))}
              onCheckoutAt={(id, at_s) => set((e) => editCheckout(e, start, id, { at_s }))}
              onLine={(m) => {
                setLine(m)
                if (m !== 'normal') clickPreview(m)
              }}
              onPreview={setHoverMode}
              onLineAt={(v) => set((e) => ({ ...e, lineAt: v }))}
              onEvent={toggleEvent}
              onEventAt={(k, v) => set((e) => ({ ...e, events: e.events.map((x) => (x.kind === k ? { ...x, at_s: v } : x)) }))}
              minutes={mins}
              onMinutes={setMins}
              header={
                <>
                <section className="cp-sec">
                  <h4>Compare</h4>
                  <div className="seg fill" role="group" aria-label="Compare">
                    <button
                      type="button"
                      className={!two && from === 'live' ? 'on' : ''}
                      title="A copy of the live floor: doing nothing against your change"
                      onClick={() => {
                        switchCompare('fix')
                        if (from !== 'live') restart('live')
                      }}
                    >
                      From live
                    </button>
                    <button type="button" className={two ? 'on' : ''} title="Two situations of your own, A and B, each with its own customers and controls" onClick={() => switchCompare('two')}>
                      Custom situations
                    </button>
                  </div>
                  {two && (
                    <>
                      <div className="fr tight">
                        <div className="seg fill" role="group" aria-label="Which side you are editing">
                          {(['A', 'B'] as const).map((k) => (
                            <button key={k} type="button" className={side === k ? 'on' : ''} onClick={() => setSide(k)} title={sideText(k)}>
                              {k}
                            </button>
                          ))}
                        </div>
                        <button type="button" className="btn small" onClick={() => sides && setSides({ ...sides, B: sides.A })} disabled={!sides}>
                          Copy A to B
                        </button>
                      </div>
                      <div className="muted small">Editing {side}: {sideText(side)}. Both start from the same moment; they differ only in what you set.</div>
                    </>
                  )}
                </section>
                <section className="cp-sec">
                  <h4>Starting point</h4>
                  <div className="startline">{startText}</div>
                  <div className="fr tight">
                    {/* From live always starts from the live copy; the choice belongs to Custom situations (and to a start from a clip or an Ask answer) */}
                    {(two || from === 'fresh') && (
                    <div className="seg fill" role="group" aria-label="Start from">
                      <button type="button" className={from === 'live' ? 'on' : ''} onClick={() => from !== 'live' && restart('live')}>
                        Live copy
                      </button>
                      <button type="button" className={from === 'fresh' ? 'on' : ''} onClick={() => from !== 'fresh' && restart('fresh')}>
                        Empty shop
                      </button>
                    </div>
                    )}
                    <button type="button" className="btn small" onClick={copyAgain} title="Takes a fresh copy of the live floor and clears your changes.">
                      ↻ Start again from now
                    </button>
                  </div>
                  <div className="muted small">Takes a fresh copy of the live floor and clears your changes.</div>
                  <VideoStart
                    siteId={frame?.site_id ?? space?.id ?? ''}
                    serviceS={start.checkouts.find((c) => !isSelfService(c.kind))?.service_s ?? 10}
                    onUse={(n, svc) => {
                      // one checkout open, as in the clip; customers and time per customer from the clip when measured
                      restart('fresh')
                      let next: PanelEdits = { ...NO_EDITS, customers: n }
                      if (svc !== null) for (const c of start.checkouts) if (!isSelfService(c.kind)) next = editCheckout(next, start, c.id, { service_s: svc })
                      setEdits(next)
                      setSides((s0) => s0 && { A: next, B: next })
                      setViaVideo(true)
                    }}
                  />
                </section>
                </>
              }
            />
          ) : (
            <div className="muted small cp-sec">Copying the live floor…</div>
          )}

          <section className={`sec result ${busy ? 'busy' : ''}`} aria-live="polite">
            <h4>
              Result {busy && <i className="spin" role="status" aria-label="Running" />}
            </h4>
            {err && <div className={err.startsWith('Planner is starting') ? 'notice' : 'err'}>{err}</div>}
            {!stageRes && !err && <div className="muted small">Running the simulation…</div>}
            {two && pair && twoRes && (
              <>
                {(['A', 'B'] as const).map((k) => {
                  const c = clearWords(pair[k].suggested.summary, end, 'plain')
                  return (
                    <div className="headline" key={k}>
                      <span className={`zchip ${c.tone}`}><i />{k}</span>
                      <b>{k} · {sideText(k)}: walkway {c.text}</b>
                    </div>
                  )
                })}
                <table className="rtbl">
                  <thead>
                    <tr>
                      <th />
                      <th title={sideText('A')}>A</th>
                      <th title={sideText('B')}>B</th>
                    </tr>
                  </thead>
                  <tbody>
                    {ROWS.map((r) => (
                      <tr key={r.label}>
                        <td>{venueText(r.label, vw)}</td>
                        <td className="n">{r.f(pair.A.suggested.summary)}</td>
                        <td className="y">{r.f(pair.B.suggested.summary)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                <div className="verdict-s muted">Each side is its own run of the next {mins} min with its own settings (simulated).</div>
              </>
            )}
            {!two && res && mine && nothing && (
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
                      {!doNothing && <th title="Do nothing">Before</th>}
                      <th title={doNothing ? undefined : 'With your change'}>{doNothing ? 'Doing nothing' : 'After'}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {ROWS.map((r) => (
                      <tr key={r.label}>
                        <td>{venueText(r.label, vw)}</td>
                        {!doNothing && <td className="n">{r.f(res.baseline.summary)}</td>}
                        <td className="y">{r.f(res.suggested.summary)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                {res.others.length > 0 && (
                  <div className="others">
                    <div className="fl block">Other changes to try</div>
                    {res.others.filter((o) => o.action !== 'single_line' || hasBarriers(space)).map((o) => {
                      const c = clearWords(o.summary, end, 'plain')
                      return (
                        <button key={o.action} type="button" className="orow" onClick={() => tryStock(o.action)} title={`Try: ${moveLabel(o.action, hasBarriers(space), venueText(ACTION_LABEL[o.action] ?? '', vw) || undefined, owner(o.label, vw))}`}>
                          <span>{moveShort(o.action, hasBarriers(space), venueText(SHORT_LABEL[o.action] ?? '', vw) || undefined, owner(o.label, vw))}</span>
                          <span className="muted">{c.text} · blocked {num(o.summary.blocked_min)} min</span>
                        </button>
                      )
                    })}
                  </div>
                )}
                <div className="verdict-s muted">{owner(res.verdict, vw)}</div>
                <CompareFixes base={res ? lastReq.current : null} checkouts={start?.checkouts ?? []} />
              </>
            )}
          </section>
        </div>

        {two && (
          <footer className="simfoot">
            <span className="muted small">Switch to From live to send a change to the team.</span>
          </footer>
        )}
        {!two && from === 'live' && changed && (
          <footer className="simfoot">
            {canSend ? (
              <>
                <SendTo value={assignee} onChange={setAssignee} />
                <button type="button" className="btn primary" disabled={sending || sent} onClick={send}>
                  <Icon name={sent ? 'check' : 'send'} size={14} />
                  {sent ? 'Sent to the team' : sending ? 'Sending…' : sendPlan.actions.length > 1 ? `Send ${sendPlan.actions.length} tasks to the team` : sendPlan.actions[0] === 'close_checkout' ? `Send to team: close ${closeName}` : 'Send to the team'}
                </button>
                {sendErr && <span className="err-s">{sendErr}</span>}
                {ruleNote && <span className="muted small">{ruleNote}</span>}
              </>
            ) : (
              <span className="muted small">
                {sendPlan.later
                  ? 'Choose "now" for each change to send it to the team.'
                  : ruleNote || `Changing how fast a ${vw.lane} serves is not a task for the team.`}
              </span>
            )}
          </footer>
        )}
      </aside>
    </div>
  )
}
