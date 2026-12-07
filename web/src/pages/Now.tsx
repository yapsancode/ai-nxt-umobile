import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api } from '../api/client'
import type { Frame, HistoryEvent, Recommendation, Task, WhatIf, WhatIfOption } from '../api/types'
import { Icon } from '../components/Icon'
import { FloorPlan, Legend, viewFromFrame } from '../components/FloorPlan'
import { Floor3D } from '../components/Floor3D'
import { LevelChip, bannerOf, planErrorText } from '../components/Owner'
import { AlertCard, DataKept, ForecastLine, Measures, RecordsTable, Trend } from '../components/Widgets'
import { ACTION_LABEL, LEVEL_TONE, levelOf, minutes, mmss, owner, useApp, waitWords } from '../util'

const SOURCE: Record<Recommendation['source'], string> = { hy4: 'HY4', codebuddy: 'CodeBuddy', fallback: 'Built-in advice' }

function pickOption(w: WhatIf | null): { best: WhatIfOption | null; dn: WhatIfOption | null; others: WhatIfOption[] } {
  if (!w) return { best: null, dn: null, others: [] }
  const dn = w.options.find((o) => o.id === 'do_nothing') ?? null
  const acts = w.options.filter((o) => o.id !== 'do_nothing')
  const best = w.options.find((o) => o.recommended) ?? [...acts].sort((a, b) => a.blocked_s - b.blocked_s || a.avg_wait_s - b.avg_wait_s)[0] ?? null
  return { best, dn, others: w.options.filter((o) => o !== best) }
}

function benefit(o: WhatIfOption, dn: WhatIfOption | null): string {
  const parts: string[] = []
  if (o.id === 'do_nothing') return 'Keeping things as they are is fine for now.'
  const blockedMin = o.blocked_s / 60
  if (o.blocked_s === 0) parts.push('Keeps the walkway free')
  else if (dn && dn.blocked_s > o.blocked_s) parts.push(`Walkway blocked ${minutes(blockedMin)} instead of ${minutes(dn.blocked_s / 60)}`)
  else parts.push(`Walkway still blocked about ${minutes(blockedMin)}`)
  if (dn && Math.abs(dn.avg_wait_s - o.avg_wait_s) >= 5) parts.push(`waits ${o.avg_wait_s < dn.avg_wait_s ? 'drop' : 'rise'} from ${mmss(dn.avg_wait_s)} to ${mmss(o.avg_wait_s)}`)
  else parts.push(`waits stay about ${mmss(o.avg_wait_s)}`)
  parts.push(o.staff_delta > 0 ? `needs ${o.staff_delta} more staff` : 'no extra staff')
  return parts.join(' · ')
}

function TodaySoFar({ online }: { online: boolean }) {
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
  const rows = items
    .filter((h) => ['alert', 'dispatch', 'check', 'done'].includes(h.kind))
    .map((h) => {
      let text = ''
      let tone: 'red' | 'amber' | 'green' | 'neutral' = 'neutral'
      if (h.kind === 'alert') {
        text = /reach the passage/i.test(h.text) ? 'Alert: the line was heading for the walkway' : 'Alert'
        tone = 'amber'
      } else if (h.kind === 'dispatch') text = 'Sent to floor team'
      else if (h.kind === 'done') {
        tone = 'green'
        text = /lane 2|till 2/i.test(h.text) ? 'Till 2 opened' : /fold/i.test(h.text) ? 'Line folded inside the barriers' : /reroute|redirect|aisle/i.test(h.text) ? 'Line sent into the shop aisle' : 'Done by the floor team'
      } else {
        tone = 'green'
        text = h.passage_los && h.entrance_los ? `Check: walkway ${levelOf(h.passage_los)}, entrance ${levelOf(h.entrance_los)}` : 'Check done'
      }
      return { clock: h.clock, text, tone, key: `${h.t}-${h.kind}` }
    })
    .reverse()
    .slice(0, 8)
  return (
    <section className="card">
      <h2>Today so far</h2>
      {rows.length === 0 ? (
        <p className="muted">Nothing yet. Alerts and actions will show up here.</p>
      ) : (
        <ul className="today">
          {rows.map((r) => (
            <li key={r.key}>
              <span className="mono muted">{r.clock.slice(0, 5)}</span>
              <span className={`dot ${r.tone}`} />
              <span>{r.text}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}

export function Now() {
  const { frame, space, online, setPlan } = useApp()
  const level = frame?.alert.level ?? 'ok'
  const needsAction = level !== 'ok'

  const [w, setW] = useState<WhatIf | null>(null)
  const [wErr, setWErr] = useState<string | null>(null)
  const [showOthers, setShowOthers] = useState(false)
  const [sent, setSent] = useState<Task | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [rec, setRec] = useState<Recommendation | null>(null)
  const [recBusy, setRecBusy] = useState(false)
  const [recErr, setRecErr] = useState<string | null>(null)
  const [playErr, setPlayErr] = useState<string | null>(null)
  const [details, setDetails] = useState(false)
  const [heat, setHeat] = useState(false)

  const lanesRef = useRef(1)
  lanesRef.current = frame?.lanes_open ?? 1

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
      setSent(null)
      setRec(null)
    }
  }, [needsAction])

  const { best, dn, others } = useMemo(() => pickOption(w), [w])

  const dispatch = useCallback((id: Parameters<typeof api.dispatch>[0]) => {
    setBusy(id)
    api
      .dispatch(id)
      .then((t) => {
        setSent(t)
        setWErr(null)
      })
      .catch((e: Error) => setWErr(e.message))
      .finally(() => setBusy(null))
  }, [])

  const playOut = () => {
    setBusy('play')
    setPlayErr(null)
    api
      .plan({ from: 'live', situation: 'as_now', crowd_pct: 0, lanes: lanesRef.current >= 2 ? 2 : 1, minutes: 15 })
      .then((r) => {
        setPlan(r)
        window.location.hash = '#/compare'
      })
      .catch((e) => setPlayErr(planErrorText(e)))
      .finally(() => setBusy(null))
  }

  const askHy4 = () => {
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
  const banner = bannerOf(frame, space)
  const q = frame.queue
  const pl = levelOf(frame.passage.los)
  const el = levelOf(frame.entrance.los)

  return (
    <div className="now">
      <div className={`banner ${banner.tone}`} role="status">
        <Icon name={banner.tone === 'green' ? 'check' : banner.tone === 'red' ? 'ban' : 'alert'} size={30} />
        <div>
          <div className="banner-text">{banner.text}</div>
          {banner.note && <div className="banner-note">{banner.note}</div>}
        </div>
      </div>

      <div className="big-tiles">
        <div className="big-tile">
          <div className="bt-label"><Icon name="users" size={18} />Waiting in line</div>
          <div className="bt-value">{q.length} <small>{q.length === 1 ? 'person' : 'people'}</small></div>
          <div className="bt-sub">{q.length === 0 ? 'No wait' : `${waitWords(q.est_wait_s)} wait`}</div>
        </div>
        <div className={`big-tile ${LEVEL_TONE[pl]}`}>
          <div className="bt-label"><Icon name="arrows" size={18} />Walkway</div>
          <div className="bt-value"><LevelChip level={pl} /></div>
          <div className="bt-sub">{pl === 'clear' ? 'People can pass freely' : pl === 'busy' ? 'Getting full' : pl === 'crowded' ? 'Hard to pass' : 'People cannot pass'}</div>
        </div>
        <div className={`big-tile ${LEVEL_TONE[el]}`}>
          <div className="bt-label"><Icon name="door" size={18} />Entrance</div>
          <div className="bt-value"><LevelChip level={el} /></div>
          <div className="bt-sub">{el === 'clear' ? 'Easy to get in' : el === 'busy' ? 'Getting full' : el === 'crowded' ? 'Hard to get in' : 'Cannot get in'}</div>
        </div>
      </div>

      {needsAction && (
        <section className="card action-card">
          <div className="kicker">What to do</div>
          {!best && !wErr && <p className="muted">Working out the best move</p>}
          {wErr && !best && <div className="err">{wErr}</div>}
          {best && (
            <>
              <h2 className="action-title">{best.id === 'do_nothing' ? 'No action needed yet' : ACTION_LABEL[best.id] ?? owner(best.label)}</h2>
              <p className="action-sub">{benefit(best, dn)}</p>
              {sent ? (
                <div className="flash block">Sent to the floor team: {owner(sent.title)}. <a href="#/floor">Open floor team view</a></div>
              ) : (
                <div className="action-btns">
                  {best.id !== 'do_nothing' && (
                    <button type="button" className="btn primary xl" disabled={busy !== null} onClick={() => dispatch(best.id)}>
                      <Icon name="send" size={18} />{busy === best.id ? 'Sending' : 'Send to floor team'}
                    </button>
                  )}
                  <button type="button" className="btn xl" disabled={busy !== null} onClick={playOut}>
                    <Icon name="play" size={18} />{busy === 'play' ? 'Preparing' : 'See it play out'}
                  </button>
                </div>
              )}
              {playErr && <div className="err">{playErr}</div>}
              {wErr && <div className="err">{wErr}</div>}
              <div className="action-links">
                <button type="button" className="linkbtn" onClick={() => setShowOthers(!showOthers)} aria-expanded={showOthers}>
                  {showOthers ? 'Hide other options' : 'Other options'}
                </button>
                <button type="button" className="linkbtn" onClick={askHy4} disabled={recBusy}>
                  {recBusy ? 'Asking HY4' : 'Ask HY4 for advice'}
                </button>
              </div>
              {showOthers && (
                <ul className="others">
                  {others.map((o) => (
                    <li key={o.id}>
                      <b>{ACTION_LABEL[o.id] ?? owner(o.label)}</b>
                      <span>Walkway blocked {minutes(o.blocked_s / 60)}</span>
                      <span>Wait {mmss(o.avg_wait_s)}</span>
                      {o.id !== 'do_nothing' && !sent && (
                        <button type="button" className="btn small" disabled={busy !== null} onClick={() => dispatch(o.id)}>Send instead</button>
                      )}
                    </li>
                  ))}
                </ul>
              )}
              {recErr && <div className="err">{recErr}</div>}
              {rec && (
                <blockquote className="advice">
                  <div className="advice-head">
                    <span className="chip">{SOURCE[rec.source]}</span>
                    <b>{ACTION_LABEL[rec.move] ?? owner(rec.title)}</b>
                  </div>
                  <p>{owner(rec.reason)}</p>
                  {rec.move !== 'do_nothing' && rec.move !== best.id && !sent && (
                    <button type="button" className="btn small" disabled={busy !== null} onClick={() => dispatch(rec.move)}>Send this instead</button>
                  )}
                </blockquote>
              )}
            </>
          )}
        </section>
      )}

      <section className="card plan-card">
        <div className="plan-head">
          <h2>{space?.name ?? 'Floor plan'}</h2>
          {space?.assumed_dimensions && <span className="hint">Floor size assumed: {space.width_m} × {space.depth_m} m</span>}
        </div>
        <div className="plan-wrap">
          {space ? <Floor3D space={space} view={viewFromFrame(frame)} density={frame.passage.density} /> : <div className="empty">Loading floor plan</div>}
          {frame.scenario && <span className="plan-badge pill amber">SCENARIO</span>}
        </div>
        <Legend />
      </section>

      <TodaySoFar online={online} />

      <section className="card">
        <button type="button" className="collapse-row" onClick={() => setDetails(!details)} aria-expanded={details}>
          <span><h2>Details for staff and judges</h2><span className="muted">Technical readings: crowd grades, confidence, zone records</span></span>
          <Icon name="chevron" size={20} style={{ transform: details ? 'rotate(180deg)' : undefined }} />
        </button>
        {details && <Details frame={frame} heat={heat} setHeat={setHeat} />}
      </section>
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
        <div className="tile"><div className="tile-label">Link (simulated)</div><div className="tile-value">{frame.link.mode === '5g' ? '5G slice' : 'Crowded Wi-Fi'}<small>{frame.link.latency_ms} ms · {frame.link.dropped_pct.toFixed(1)}% dropped · frame age {frame.link.frame_age_s.toFixed(1)} s</small></div></div>
      </div>
      <div className="below">
        <AlertCard alert={frame.alert} />
        <div className="stack">
          <Measures frame={frame} space={space} />
          <ForecastLine frame={frame} />
        </div>
      </div>
      <Trend trend={frame.trend} />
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
