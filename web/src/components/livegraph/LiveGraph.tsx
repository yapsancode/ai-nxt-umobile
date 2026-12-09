// Live page: last hour (measured) flowing into the next 15 minutes (forecast), in a collapsible strip under the floor.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api } from '../../api/client'
import type { Frame, PlanRequest } from '../../api/types'
import { Icon } from '../Icon'
import { ChartModeToggle, FlowChart, useChartMode } from '../chart/FlowChart'
import { nearest } from '../chart/chartData'
import { LEVEL_WORD, clockSecs, useApp } from '../../util'
import { emptyStore, forecastFromPlan, ingest, shortForecast, summarise, summaryText, buildRun, taskMarkers, clockText, type Forecast15, type SeriesStore } from './liveSeries'

const OPEN_KEY = 'flowline.livegraph.open'
const REFRESH_MS = 30_000

// kept for the whole page session, so leaving Live and coming back does not empty the graph
let store: SeriesStore = emptyStore()

/** Default: expanded when the screen is tablet-sized or larger, collapsed on a phone. Then remembered. */
function useOpen(): [boolean, (v: boolean) => void] {
  const [open, setOpen] = useState<boolean>(() => {
    try {
      const v = window.localStorage.getItem(OPEN_KEY)
      if (v) return v === 'open'
    } catch {
      /* private mode */
    }
    // two-column Live only (wider than 900 px): open when the floor keeps >= 360 px beside the 262 px strip
    // (top bar 44 + padding 16 + Ask box ~90 + gaps 16 + strip 262 + floor status bar ~46 + floor 360 = 834)
    return window.innerWidth > 900 && window.innerHeight >= 834
  })
  const set = useCallback((v: boolean) => {
    setOpen(v)
    try {
      window.localStorage.setItem(OPEN_KEY, v ? 'open' : 'closed')
    } catch {
      /* keep going */
    }
  }, [])
  return [open, set]
}

/**
 * The do-nothing future from now: the same POST /api/plan call "Simulate from now" makes (from live, as_now, 15 min,
 * baseline run). At most one call per 30 s, and again when the alert level changes. Never throws.
 */
function usePlanForecast(frame: Frame | null, online: boolean): Forecast15 | null {
  const [fc, setFc] = useState<Forecast15 | null>(null)
  const ref = useRef(frame)
  ref.current = frame
  const busy = useRef(false)
  const lastAt = useRef(0)
  const lastLevel = useRef('')
  const alive = useRef(true)
  const level = frame?.alert.level ?? ''
  const site = frame?.site_id ?? ''

  const fetchNow = useCallback(() => {
    const f = ref.current
    if (!f || busy.current) return
    const nowCs = clockSecs(f.clock)
    if (nowCs === null) return
    busy.current = true
    lastAt.current = Date.now()
    const req: PlanRequest = { from: 'live', situation: 'as_now', crowd_pct: 0, lanes: Math.max(1, f.lanes_open), minutes: 15, action: 'do_nothing', action_at_s: 0, recopy: true, seed: 42 }
    api
      .plan(req)
      .then((r) => alive.current && setFc(forecastFromPlan(r, nowCs)))
      .catch(() => alive.current && setFc(null))
      .finally(() => {
        busy.current = false
      })
  }, [])

  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])

  // a new site or a changed alert level: ask again (the 30 s limit is for the steady state)
  useEffect(() => {
    if (!online || !site) return
    lastLevel.current = level
    setFc(null)
    fetchNow()
  }, [online, site, fetchNow]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!online || !level || lastLevel.current === level) return
    lastLevel.current = level
    fetchNow()
  }, [level, online, fetchNow])

  useEffect(() => {
    if (!online) return
    const id = window.setInterval(() => {
      if (Date.now() - lastAt.current >= REFRESH_MS) fetchNow()
    }, 5000)
    return () => window.clearInterval(id)
  }, [online, fetchNow])

  return fc
}

export function LiveGraph() {
  const { frame, online } = useApp()
  const [open, setOpen] = useOpen()
  const [mode, setMode] = useChartMode()
  const [st, setSt] = useState<SeriesStore>(store)
  const [sel, setSel] = useState<number | null>(null)
  const planFc = usePlanForecast(frame, online)

  useEffect(() => {
    if (!frame) return
    const next = ingest(store, frame)
    if (next !== store) {
      if (next.site !== store.site || next.samples[0] !== store.samples[0]) setSel(null)
      store = next
      setSt(next)
    }
  }, [frame])

  const nowCs = st.samples.length ? st.samples[st.samples.length - 1].cs : null
  // a plan forecast that no longer lines up with the floor clock (reset, site switch) is not used
  const fc: Forecast15 | null = useMemo(() => {
    if (nowCs === null || !frame) return null
    if (planFc && planFc.from_cs <= nowCs + 5 && planFc.points[planFc.points.length - 1].cs > nowCs + 30) return planFc
    const last = st.samples[st.samples.length - 1]
    return shortForecast(frame, nowCs, last.queue, last.density)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [planFc, nowCs, frame?.forecast, st])

  const live = useMemo(() => buildRun(st, fc), [st, fc])
  const sum = useMemo(() => summarise(st, fc), [st, fc])
  const markers = useMemo(() => (live && frame ? taskMarkers(frame.tasks, live.startCs, live.startCs + live.run.points[live.run.points.length - 1].t) : []), [live, frame?.tasks]) // eslint-disable-line react-hooks/exhaustive-deps

  if (!frame) return null
  const simulated = frame.scenario
  const measuredName = simulated ? 'measured (simulated floor)' : 'measured'
  const fcName = fc?.kind === 'run' ? 'forecast: simulated run from now, same customers model' : 'short forecast only (next 3 min, straight line)'

  const pt = live && sel !== null ? live.run.points[nearest(live.run.points, sel)] : null
  const isFc = pt && live ? pt.t > live.nowAt + 0.5 : false

  return (
    <section className={`chartcard livegraph ${open ? 'open' : 'closed'} ${mode}`}>
      <div className="cc-head">
        <button type="button" className="cc-toggle" onClick={() => setOpen(!open)} aria-expanded={open} aria-controls="live-graph" title={open ? 'Collapse the graph to make the floor bigger' : 'Expand the graph'}>
          <Icon name="chevron" size={14} style={{ transform: open ? 'rotate(180deg)' : undefined }} />
          <b>Last hour · next 15 min</b>
          <span className="muted small">{open ? 'Collapse' : 'Expand'}</span>
        </button>
        {!open && <span className="muted small cc-summary">{summaryText(sum, fc)}</span>}
        <span className="spacer" />
        {open && (
          <>
            <ChartModeToggle mode={mode} onChange={setMode} />
            {simulated && (
              <span className="pill amber" title="The floor is simulated, not a camera feed">
                SCENARIO
              </span>
            )}
          </>
        )}
      </div>
      {open && (
        <div id="live-graph" className="cc-body">
          {live ? (
            <FlowChart
              after={live.run}
              mode={mode}
              xKind="clock"
              clockBase={live.startCs}
              nowAt={live.nowAt}
              densityRef={{ value: 0.72, label: 'alert 0.72 p/m² (level D)' }}
              markers={markers}
              pos={sel ?? undefined}
              onSeek={(t) => setSel(t)}
              afterName={measuredName}
              minHeight={96}
              legendExtra={
                <>
                  <span>
                    <i className="ln dash" />
                    {fcName}
                  </span>
                </>
              }
            />
          ) : (
            <div className="muted small lg-empty">Collecting history… the line fills in as the floor runs.</div>
          )}
          <div className="muted small cc-hint lg-sel" role="status" aria-live="polite">
            {pt ? (
              <>
                <b className="mono">{pt.clock}</b> · {isFc ? 'forecast' : 'measured'} · {Math.round(pt.queue)} waiting · walkway {pt.density.toFixed(2)} people/m² ({LEVEL_WORD[pt.level].toLowerCase()})
                {isFc && fc?.kind === 'run' && pt.wait_s !== null ? ` · wait ~${Math.round(pt.wait_s / 60)} min` : ''}
              </>
            ) : (
              <>Tap the graph for the values at a time · now {nowCs !== null ? clockText(nowCs) : '–'} · walkway people/m² in Detailed</>
            )}
          </div>
        </div>
      )}
    </section>
  )
}
