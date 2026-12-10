import { useCallback, useEffect, useMemo, useState } from 'react'
import { api } from '../api/client'
import type { Frame, HistoryEvent, Level, Recommendation, Task, WhatIf, WhatIfOption } from '../api/types'
import { Icon, type IconName } from '../components/Icon'
import { FloorPlan, viewFromFrame } from '../components/FloorPlan'
import { Floor3D } from '../components/Floor3D'
import { FloorLegend } from '../components/FloorLegend'
import { standingInWalkway } from '../components/Owner'
import { AlertCard, DataKept, ForecastLine, Measures, RecordsTable } from '../components/Widgets'
import { hasBarriers, moveLabel, moveShort } from '../barriers'
import { AskBox } from '../components/AskBox'
import { LiveGraph } from '../components/livegraph/LiveGraph'
import { SendTo, type Assignee } from '../components/team/SendTo'
import { teamView } from '../components/team/teamView'
import { useTeam } from '../components/team/useTeam'
import { LiveTrend } from '../components/chart/LiveTrend'
import { useTheme } from '../theme'
import { WAGE_NOTE, decideBy, staffCostText } from '../money'
import { routeCheckLine } from '../components/team/TaskCard'
import { ACTION_LABEL, LEVEL_TONE, aiLabel, LEVEL_WORD, clockSecs, levelOf, minutes, mmss, owner, taskLine, useApp, useVenue } from '../util'
import { staffedVenueWords, venueText, venueWords } from '../venueWords'
import { isSelfService } from '../api/types'


/** Seconds since the AI request went out: the model usually answers in a few seconds. */
function Waiting() {
  const [s, setS] = useState(0)
  useEffect(() => {
    const t = window.setInterval(() => setS((x) => x + 1), 1000)
    return () => window.clearInterval(t)
  }, [])
  return (
    <div className="muted">
      <span className="spin" /> Asking the AI… {s} s <span className="small">(usually a few seconds)</span>
    </div>
  )
}

function pickOption(w: WhatIf | null): { best: WhatIfOption | null; dn: WhatIfOption | null; others: WhatIfOption[] } {
  if (!w) return { best: null, dn: null, others: [] }
  const dn = w.options.find((o) => o.id === 'do_nothing') ?? null
  const acts = w.options.filter((o) => o.id !== 'do_nothing')
  const best = w.options.find((o) => o.recommended && o.id !== 'do_nothing') ?? [...acts].sort((a, b) => a.blocked_s - b.blocked_s || a.avg_wait_s - b.avg_wait_s)[0] ?? null
  return { best, dn, others: acts.filter((o) => o !== best) }
}

function effect(o: WhatIfOption, dn: WhatIfOption | null, horizonS: number): string {
  const parts: string[] = []
  const bm = o.blocked_s / 60
  if (o.blocked_s === 0) parts.push('Walkway stays clear')
  else if (dn && dn.blocked_s > o.blocked_s) parts.push(`Walkway blocked ${minutes(dn.blocked_s / 60)} → ${minutes(bm)}`)
  else parts.push(`Walkway blocked ~${minutes(bm)}`)
  if (dn && Math.abs(dn.avg_wait_s - o.avg_wait_s) >= 5) parts.push(`wait ${mmss(dn.avg_wait_s)} → ${mmss(o.avg_wait_s)}`)
  else parts.push(`wait ${mmss(o.avg_wait_s)}`)
  // staff-minutes over the what-if horizon (the same window every option is judged on), costed at the assumed wage
  const staffMin = Math.max(0, o.staff_delta) * (horizonS / 60)
  parts.push(o.staff_delta > 0 ? `+${o.staff_delta} staff · ${Math.round(staffMin)} staff-min · ${staffCostText(staffMin)}` : 'no extra staff · RM 0.00')
  return parts.join(' · ')
}

const secs = clockSecs

function Spark({ trend }: { trend: Frame['trend'] }) {
  const link = useTheme().palette.link
  const pts = trend.slice(-60)
  if (pts.length < 2) return <svg width={60} height={18} aria-hidden="true" />
  const max = Math.max(3, ...pts.map((p) => p.queue))
  const d = pts.map((p, i) => `${i === 0 ? 'M' : 'L'}${((i / (pts.length - 1)) * 58 + 1).toFixed(1)} ${(16 - (p.queue / max) * 14).toFixed(1)}`).join(' ')
  return (
    <svg width={60} height={18} viewBox="0 0 60 18" aria-label="Line length, last 10 minutes" role="img">
      <path d={d} fill="none" stroke={link} strokeWidth={1.5} strokeLinejoin="round" />
    </svg>
  )
}

function Chip({ level }: { level: Level }) {
  return (
    <span className={`zchip ${LEVEL_TONE[level]}`}>
      <i />
      {LEVEL_WORD[level]}
    </span>
  )
}

function ZoneRow({ icon, name, chip, children, extra }: { icon: IconName; name: string; chip: Level; children: React.ReactNode; extra?: React.ReactNode }) {
  return (
    <div className={`zrow ${LEVEL_TONE[chip]}`}>
      <Icon name={icon} size={16} />
      <span className="zname">{name}</span>
      <Chip level={chip} />
      {extra}
      <span className="znum">{children}</span>
    </div>
  )
}

function useToday(online: boolean, frame: Frame | null) {
  const [items, setItems] = useState<HistoryEvent[]>([])
  useEffect(() => {
    if (!online) return
    let alive = true
    const load = () => api.history().then((h) => alive && setItems(h)).catch(() => undefined)
    load()
    const id = window.setInterval(load, 3000)
    return () => {
      alive = false
      window.clearInterval(id)
    }
  }, [online])
  const alerts = items.filter((h) => h.kind === 'alert').length
  const actions = items.filter((h) => h.kind === 'dispatch').length
  let blocked = 0
  let start: number | null = null
  for (const h of items) {
    if (h.kind === 'alert' && start === null) start = h.t
    else if ((h.kind === 'check' || h.kind === 'done') && start !== null) {
      blocked += Math.max(0, h.t - start)
      start = null
    }
  }
  if (start !== null && frame && (frame.alert.level === 'alert' || frame.alert.level === 'critical')) blocked += Math.max(0, frame.t - start)
  return { alerts, actions, blocked }
}

function TaskRow({ t, nowS, onResend, busy }: { t: Task; nowS: number | null; onResend: (t: Task) => void; busy: boolean }) {
  const vw = useVenue()
  // The supervisor can close a task themselves (it was done in person, or they did it): the floor then
  // shows the change and the walkway and entrance are checked a minute later, as when staff press Done.
  const [marking, setMarking] = useState(false)
  const [markErr, setMarkErr] = useState<string | null>(null)
  const open = t.status === 'sent' || t.status === 'acknowledged'
  const markDone = () => {
    setMarking(true)
    setMarkErr(null)
    api
      .taskAct(t.id, 'done')
      .catch((e: Error) => setMarkErr(e.message))
      .finally(() => setMarking(false))
  }
  const created = secs(t.created)
  const silent = t.status === 'sent' && nowS !== null && created !== null ? nowS - created : 0
  const noReply = silent > 60
  const label = t.status === 'sent' ? 'Sent' : t.status === 'acknowledged' ? 'Got it' : t.status === 'done' ? 'Done' : "Can't"
  const tone = t.status === 'done' ? 'green' : t.status === 'declined' ? 'red' : t.status === 'acknowledged' ? 'neutral' : 'amber'
  return (
    <li className={`trow ${noReply ? 'amber' : tone}`}>
      <div className="trow-top">
        <b>{owner(t.title, vw)}</b>
        <span className={`zchip ${noReply ? 'amber' : tone}`}>
          <i />
          {noReply ? `No reply ${mmss(silent)}` : label}
        </span>
      </div>
      <div className="trow-sub mono">
        {taskLine(t)}
      </div>
      {t.status === 'done' && t.route_check && <div className="trow-sub mono">{routeCheckLine(t.route_check)}</div>}
      {open && (
        <div className="trow-btns">
          <button type="button" className="btn small" disabled={busy || marking} onClick={markDone} title="It has been done on the floor. Flowline then checks the walkway and the entrance.">
            {marking ? 'Marking…' : 'Mark done'}
          </button>
          {noReply && (
            <button type="button" className="btn small" disabled={busy} onClick={() => onResend(t)}>
              Resend
            </button>
          )}
        </div>
      )}
      {markErr && <div className="err">{markErr}</div>}
    </li>
  )
}

export function Now() {
  const { frame, space, online } = useApp()
  const level = frame?.alert.level ?? 'ok'
  const needsAction = level !== 'ok'

  const [w, setW] = useState<WhatIf | null>(null)
  const [wErr, setWErr] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [rec, setRec] = useState<Recommendation | null>(null)
  const [recBusy, setRecBusy] = useState(false)
  const [recErr, setRecErr] = useState<string | null>(null)
  const [pop, setPop] = useState(false)
  const [details, setDetails] = useState(false)
  const [heat, setHeat] = useState(false)
  const today = useToday(online, frame)
  const [assignee, setAssignee] = useState<Assignee>(null)
  const { members } = useTeam()

  useEffect(() => {
    if (!needsAction || !online) return
    let alive = true
    const load = () =>
      api
        .whatif()
        .then((v) => {
          if (alive) {
            setW(v)
            setWErr(null)
          }
        })
        .catch((e: Error) => alive && setWErr(e.message))
    load()
    const id = window.setInterval(load, 8000)
    return () => {
      alive = false
      window.clearInterval(id)
    }
  }, [needsAction, online])

  useEffect(() => {
    if (!needsAction) {
      setRec(null)
      setPop(false)
    }
  }, [needsAction])

  const { best, dn, others } = useMemo(() => pickOption(w), [w])

  const dispatch = useCallback((id: Parameters<typeof api.dispatch>[0]) => {
    setBusy(id)
    api
      .dispatch(id, assignee)
      .then(() => setWErr(null))
      .catch((e: Error) => setWErr(e.message))
      .finally(() => setBusy(null))
  }, [assignee])

  const askHy4 = () => {
    setPop(true)
    // Keep a real AI answer; ask again if the last one was the built-in fallback.
    if (recBusy || (rec && rec.source !== 'fallback')) return
    setRecBusy(true)
    setRecErr(null)
    api
      .recommend()
      .then(setRec)
      .catch((e: Error) => setRecErr(e.message))
      .finally(() => setRecBusy(false))
  }

  if (!frame) {
    return <div className="card empty">{online ? 'Waiting for the first update' : 'Server offline. Retrying'}</div>
  }

  const q = frame.queue
  const pl = levelOf(frame.passage.los)
  const el = levelOf(frame.entrance.los)
  const standing = standingInWalkway(frame, space)
  const a = frame.alert
  const lineLevel: Level = level === 'alert' || level === 'critical' ? 'blocked' : level === 'review' ? 'crowded' : level === 'watch' || q.length >= 4 ? 'busy' : 'clear'
  const f = frame.forecast
  const open = frame.lanes_open
  const vw = venueWords(space)
  const checkouts = open >= 2 ? `${vw.Lanes} 1–${open}` : `${vw.Lane} 1`
  const blocking = level === 'alert' || level === 'critical' || level === 'review'

  let strip: string
  if (level === 'ok') strip = 'All clear · line fits its area'
  else if (blocking) strip = `${level === 'review' ? 'Review · people standing in walkway' : 'Line blocking walkway'} · ${standing} in walkway${a.overlap_s > 0 ? ` · ${Math.round(a.overlap_s)} s` : ''}`
  else strip = f.spill_in_s !== null && f.spill_in_s >= 5 ? `Getting busy · line reaches walkway in ~${mmss(f.spill_in_s)}` : `Getting busy · arrivals above ${vw.lane} capacity`
  const stripTone = level === 'ok' ? 'green' : level === 'watch' ? 'amber' : level === 'review' ? 'amber' : 'red'

  let fc: string
  if (blocking) fc = 'Line is in the walkway now'
  else if (f.spill_in_s !== null) fc = f.spill_in_s < 5 ? 'Line is reaching the walkway now' : `Line reaches walkway in ~${mmss(f.spill_in_s)}`
  else fc = `Steady: ${vw.lanes} keep up`

  // resource use: how busy each open staffed checkout is (an older server sends no busy_pct)
  const staffedOpen = frame.lanes.filter((l) => !isSelfService(l.kind) && l.serving && l.busy_pct !== undefined)
  const busyText = staffedOpen.length > 0 ? staffedOpen.map((l) => `${Math.round(l.busy_pct ?? 0)}%`).join(' / ') : null
  const quiet = !needsAction ? (frame.staffing ?? null) : null

  // decide-by: predicted time the line reaches the walkway minus the move's setup time (assumed)
  const decide = best ? decideBy({ clockS: secs(frame.clock), spillInS: f.spill_in_s, blockingNow: blocking, action: best.id }) : null

  const active = (id: string) => frame.tasks.some((t) => t.action === id && (t.status === 'sent' || t.status === 'acknowledged'))
  const tasks = [...frame.tasks].sort((x, y) => y.id - x.id)
  const nowS = secs(frame.clock)
  const stale = frame.records.some((r) => r.status !== 'ok')

  return (
    <div className="ctl">
      <div className="livecol">
      <AskBox />
      <section className="stage">
        <div className="stage-view">
          {space ? <Floor3D space={space} view={{ ...viewFromFrame(frame), ...teamView(members, frame.tasks) }} density={frame.passage.density} netScope="live" /> : <div className="empty">Loading floor plan</div>}
          <span className="feedlabel mono">Simulated camera feed</span>
          {space?.assumed_dimensions && <span className="assumed mono">Floor size assumed · {space.width_m} × {space.depth_m} m</span>}
        </div>
        <div className="stage-foot">
          <div className={`strip ${stripTone}`} role="status">
            <span className={`zchip ${stripTone}`}>
              <i />
              {level === 'ok' ? 'Clear' : level === 'watch' ? 'Watch' : level === 'review' ? 'Review' : 'Alert'}
            </span>
            <span>{strip}</span>
            {stale && <span className="muted">· some counts stale</span>}
          </div>
          <FloorLegend netScope="live" />
        </div>
      </section>
      <LiveGraph />
      </div>

      <aside className="rpanel">
        <section className="sec simcta">
          <div>
            <b>What if…?</b>
            <div className="muted small">Copy this moment, try changes.</div>
          </div>
          <a className="btn primary" href="#/simulate">
            <Icon name="play" size={14} />
            Simulate from now
          </a>
        </section>
        <section className="sec">
          <h4>Zones</h4>
          <ZoneRow icon="till" name={`Line · ${checkouts}`} chip={lineLevel} extra={<Spark trend={frame.trend} />}>
            {q.length} waiting · ~{mmss(q.est_wait_s)}
          </ZoneRow>
          <ZoneRow icon="arrows" name="Walkway" chip={pl}>
            {frame.passage.density.toFixed(2)} p/m² · {standing} standing
          </ZoneRow>
          <ZoneRow icon="door" name="Entrance" chip={el}>
            {frame.entrance.density.toFixed(2)} p/m² · {LEVEL_WORD[el].toLowerCase()}
          </ZoneRow>
        </section>

        <section className="sec">
          <h4>Forecast</h4>
          <div className="fc">{fc}</div>
          <div className="muted small">Arrivals {Math.round(f.arrivals_per_min)}/min · capacity {Math.round(f.capacity_per_min)}/min</div>
          {busyText && (
            <div className="muted small" title={`Share of the last 5 minutes each open staffed ${staffedVenueWords(space).lane} spent serving`}>
              {vw.Lanes} busy {busyText}
            </div>
          )}
        </section>

        <section className="sec rec">
          <h4>Recommended</h4>
          {!needsAction && !quiet && <div className="muted noact"><Icon name="check" size={14} /> No action needed</div>}
          {quiet && (
            <>
              <div className="rec-title">Quiet: close {quiet.label}</div>
              <div className="muted small">
                {quiet.label} busy {Math.round(quiet.busy_pct)}% · {Math.round(quiet.customers_per_min)}/min arriving, the rest serve {Math.round(quiet.capacity_after_per_min)}/min. Free the cashier to restock or help on the floor.
              </div>
              <div className="rec-btns">
                <button type="button" className="btn primary" disabled={busy !== null || active('close_checkout')} onClick={() => dispatch('close_checkout')}>
                  <Icon name="send" size={16} />
                  {active('close_checkout') ? 'Sent' : busy === 'close_checkout' ? 'Sending…' : 'Send'}
                </button>
                <a className="btn" href={`#/simulate?close=${encodeURIComponent(quiet.lane_id)}`} title="Before: keep it open · After: close it, on the same customers">
                  Check first
                </a>
              </div>
              <SendTo value={assignee} onChange={setAssignee} />
            </>
          )}
          {needsAction && !best && !wErr && <div className="muted">Working out the best move…</div>}
          {needsAction && best && (
            <>
              <div className="rec-title">{moveLabel(best.id, hasBarriers(space), venueText(ACTION_LABEL[best.id] ?? '', vw) || undefined, owner(best.label, vw))}</div>
              <div className="muted small">{effect(best, dn, w?.horizon_s ?? 600)}</div>
              {decide && (
                <div className="decide-by" role="status">
                  <b>{decide.kind === 'now' ? 'Decide now' : `Decide by ${decide.at}`}</b>
                  <span className="muted small"> · {decide.kind === 'at' ? `takes ~${Math.round(decide.setupS / 60)} min to set up (assumed) · ` : ''}{WAGE_NOTE}</span>
                </div>
              )}
              <div className="rec-btns">
                <button type="button" className="btn primary" disabled={busy !== null || active(best.id)} onClick={() => dispatch(best.id)}>
                  <Icon name="send" size={16} />
                  {active(best.id) ? 'Sent' : busy === best.id ? 'Sending…' : 'Send'}
                </button>
                <button type="button" className="btn icon" onClick={askHy4} title="Ask AI" aria-label="Ask AI" aria-expanded={pop}>
                  <Icon name="spark" size={16} />
                </button>
              </div>
              <SendTo value={assignee} onChange={setAssignee} />
              {others.filter((o) => o.id !== 'single_line' || hasBarriers(space)).length > 0 && (
                <div className="others-row">
                  <span className="mono olbl">Other options</span>
                  <div className="seg">
                    {others.filter((o) => o.id !== 'single_line' || hasBarriers(space)).map((o) => (
                      <button key={o.id} type="button" disabled={busy !== null || active(o.id)} onClick={() => dispatch(o.id)} title={`Send: ${moveLabel(o.id, hasBarriers(space), venueText(ACTION_LABEL[o.id] ?? '', vw) || undefined, owner(o.label, vw))}`}>
                        {o.id === 'fold_line' ? moveShort('fold_line', hasBarriers(space), 'Fold line', '') : o.id === 'reroute' ? 'Into aisle' : o.id === 'open_lane_2' ? `Another ${staffedVenueWords(space).lane}` : o.id === 'single_line' ? 'Shared line' : owner(o.label, vw)} · {minutes(o.blocked_s / 60)}
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </>
          )}
          {wErr && <div className="err">{wErr}</div>}
          {pop && (
            <div className="popover" role="dialog" aria-label="AI advice">
              <div className="pop-head">
                <span className="chip">{rec ? (rec.source === 'fallback' ? 'Built-in advice' : aiLabel(rec.source, rec.model)) : 'AI'}</span>
                <button type="button" className="x" aria-label="Close" onClick={() => setPop(false)}>
                  <Icon name="close" size={16} />
                </button>
              </div>
              {recBusy && <Waiting />}
              {recErr && <div className="err">{recErr}</div>}
              {rec && !recBusy && (
                <>
                  <b>{moveLabel(rec.move, hasBarriers(space), venueText(ACTION_LABEL[rec.move] ?? '', vw) || undefined, owner(rec.title, vw))}</b>
                  <p>{owner(rec.reason, vw)}</p>
                  {rec.source !== 'fallback' && rec.latency_ms > 0 && (
                    <div className="muted small">
                      {aiLabel(rec.source, rec.model)} · {(rec.latency_ms / 1000).toFixed(1)} s · confidence {Math.round(rec.confidence * 100)}%
                    </div>
                  )}
                  {rec.source === 'fallback' && rec.error && (
                    <div className="muted small">
                      AI unavailable ({rec.error.slice(0, 120)}).{' '}
                      <button type="button" className="linkbtn" onClick={askHy4}>
                        Try again
                      </button>
                    </div>
                  )}
                  {rec.move !== 'do_nothing' && (
                    <button type="button" className="btn small" disabled={busy !== null || active(rec.move)} onClick={() => dispatch(rec.move)}>
                      Send this
                    </button>
                  )}
                </>
              )}
            </div>
          )}
        </section>

        <section className="sec team">
          <h4>Team</h4>
          <div className="muted small devices">
            Phones: Team page{' '}
            <a href="#/team" target="_blank" rel="noreferrer">
              Open <Icon name="external" size={12} />
            </a>
          </div>
          {tasks.length === 0 ? (
            <div className="muted small">No tasks yet. Send one above.</div>
          ) : (
            <ul className="tasks">
              {tasks.map((t) => (
                <TaskRow key={t.id} t={t} nowS={nowS} busy={busy !== null} onResend={(x) => dispatch(x.action)} />
              ))}
            </ul>
          )}
        </section>

        <footer className="foot">
          <span className="small">
            Today: {today.alerts} {today.alerts === 1 ? 'alert' : 'alerts'} · {today.actions} {today.actions === 1 ? 'action' : 'actions'} · {today.blocked >= 30 ? `walkway blocked ${minutes(today.blocked / 60)}` : 'walkway never blocked'}
          </span>
          <button type="button" className="linkbtn" onClick={() => setDetails(true)}>
            Details
          </button>
        </footer>

        {details && (
          <div className="drawer" role="dialog" aria-label="Details">
            <div className="drawer-head">
              <h2>Details</h2>
              <button type="button" className="btn icon" aria-label="Close details" onClick={() => setDetails(false)}>
                <Icon name="close" size={16} />
              </button>
            </div>
            <div className="drawer-body">
              <Details frame={frame} heat={heat} setHeat={setHeat} />
            </div>
          </div>
        )}
      </aside>
    </div>
  )
}

function Details({ frame, heat, setHeat }: { frame: Frame; heat: boolean; setHeat: (v: boolean) => void }) {
  const { space } = useApp()
  return (
    <div className="details">
      <div className="grades">
        <div className="tile"><div className="tile-label">Walkway grade</div><div className="tile-value">LOS {frame.passage.los}<small>{frame.passage.density.toFixed(2)} p/m²</small></div></div>
        <div className="tile"><div className="tile-label">Entrance grade</div><div className="tile-value">LOS {frame.entrance.los}<small>{frame.entrance.density.toFixed(2)} p/m²</small></div></div>
        <div className="tile"><div className="tile-label">Link (simulated)</div><div className="tile-value">{frame.link.mode === '5g' ? '5G' : 'Crowded Wi-Fi'}<small>{frame.link.latency_ms} ms · {frame.link.dropped_pct.toFixed(1)}% dropped · frame age {frame.link.frame_age_s.toFixed(1)} s</small></div></div>
      </div>
      <div className="below">
        <AlertCard alert={frame.alert} />
        <div className="stack">
          <Measures frame={frame} space={space} />
          <ForecastLine frame={frame} />
        </div>
      </div>
      <LiveTrend trend={frame.trend} />
      <RecordsTable records={frame.records} />
      <div className="card">
        <div className="row-split">
          <b>Crowd heat map</b>
          <button type="button" className={`btn small ${heat ? 'primary' : ''}`} onClick={() => setHeat(!heat)} aria-pressed={heat}>{heat ? 'Hide' : 'Show'}</button>
        </div>
        {heat && space && <div className="plan-wrap" style={{ marginTop: 10 }}><FloorPlan space={space} view={viewFromFrame(frame, true)} /></div>}
      </div>
      <DataKept />
    </div>
  )
}
