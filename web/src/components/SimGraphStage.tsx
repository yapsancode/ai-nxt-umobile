import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { PlanResult, PlanRun, Space } from '../api/types'
import { Floor3D } from './Floor3D'
import { FloorLegend } from './FloorLegend'
import type { FloorView } from './FloorPlan'
import { Icon } from './Icon'
import { useInterp } from './replay'
import { FlowChart, ChartModeToggle, useChartMode } from './chart/FlowChart'
import { clearInfo, fromPlanRun, type ChartMarker } from './chart/chartData'
import { LEVEL_TONE, LEVEL_WORD, mmss } from '../util'
import { DataTag } from './DataTag'

type Mode = 'mine' | 'nothing' | 'side'
const SPEEDS = [1, 5, 20]
const SPEED_HINT = 'Only changes how fast the replay plays, not how fast customers are served.'
const OPEN_KEY = 'flowline.chart.open'

/** Whether the graph under the floor is expanded. Remembered on this device. */
function useGraphOpen(): [boolean, (v: boolean) => void] {
  const [open, setOpen] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem(OPEN_KEY) !== 'closed'
    } catch {
      return true
    }
  })
  const set = useCallback((v: boolean) => {
    setOpen(v)
    try {
      window.localStorage.setItem(OPEN_KEY, v ? 'open' : 'closed')
    } catch {
      /* private mode: keep going */
    }
  }, [])
  return [open, set]
}

function Pane({ title, run, space, pos, preview }: { title: string; run: PlanRun; space: Space; pos: number; preview?: [number, number][] | null }) {
  const interp = useInterp(run)
  const i = Math.max(0, Math.min(run.samples.length - 1, Math.floor(pos)))
  const s = run.samples[i]
  const view: FloorView = useMemo(() => ({ dots: interp(pos), lanesOpen: s.lanes_open, walkway: s.walkway_level, entrance: s.entrance_level, preview }), [interp, pos, s, preview])
  return (
    <div className="pane">
      <div className="pane-floor">
        <Floor3D space={space} view={view} density={s.walkway} smooth={false} netScope="sim" />
      </div>
      <div className="strip pane-cap" role="status">
        <b>{title}</b>
        <span className="muted">
          {s.queue} in line · wait {mmss(s.wait_s)}
        </span>
        <span className="strip-chips">
          <span className={`zchip ${LEVEL_TONE[s.walkway_level]}`}>
            <i />
            Walkway {LEVEL_WORD[s.walkway_level].toLowerCase()}
          </span>
          <span className={`zchip ${LEVEL_TONE[s.entrance_level]}`}>
            <i />
            Entrance {LEVEL_WORD[s.entrance_level].toLowerCase()}
          </span>
        </span>
      </div>
    </div>
  )
}

/**
 * Simulate's main view: the floor (2D or 3D) is the large view. The graph sits UNDER it in a
 * collapsible strip: expanded it shows the simple/detailed chart, collapsed it keeps the floor
 * big and shows one line of numbers. `above` is rendered on top (the Ask box).
 */
export function SimGraphStage({ res, space, markers, above, noDoNothing, previewPath, sideBySide, two, afterNote }: { res: PlanResult; afterNote?: string; space: Space; markers: ChartMarker[]; above?: ReactNode; noDoNothing?: boolean; previewPath?: [number, number][] | null; sideBySide?: number; /** "Two situations": `res.baseline` is side A and `res.suggested` side B; headings and legend say A / B. */ two?: { a: string; b: string } }) {
  const mine = res.suggested
  const nothing = res.baseline
  const n = Math.max(2, Math.min(mine.samples.length, nothing.samples.length))
  const [mode, setMode] = useState<Mode>(two ? 'side' : 'mine')
  // the AI's plan was just applied (the counter changes): show Before and After next to each other
  useEffect(() => {
    if (sideBySide) setMode('side')
  }, [sideBySide])
  const [pos, setPos] = useState(0) // in samples (one is 2 s of floor time)
  const [playing, setPlaying] = useState(true)
  const [speed, setSpeed] = useState(5)
  const posRef = useRef(0)
  const [cmode, setCmode] = useChartMode()
  const [graphOpen, setGraphOpen] = useGraphOpen()

  // a new run starts from the beginning, playing at 5x
  useEffect(() => {
    posRef.current = 0
    setPos(0)
    setSpeed(5)
    setPlaying(true)
  }, [res])

  useEffect(() => {
    if (!playing) return
    let raf = 0
    let last = performance.now()
    let lastDraw = 0
    const tick = (now: number) => {
      const dt = (now - last) / 1000
      last = now
      posRef.current = Math.min(n - 1, posRef.current + (dt * speed) / 2)
      if (now - lastDraw > 33 || posRef.current >= n - 1) {
        lastDraw = now
        setPos(posRef.current)
      }
      if (posRef.current >= n - 1) {
        setPlaying(false)
        return
      }
      raf = requestAnimationFrame(tick)
    }
    raf = requestAnimationFrame(tick)
    return () => cancelAnimationFrame(raf)
  }, [playing, speed, n])

  const seekS = (t: number) => {
    const v = Math.max(0, Math.min(n - 1, t / 2))
    posRef.current = v
    setPos(v)
  }
  const toggle = () => {
    if (!playing && posRef.current >= n - 1) seekS(0)
    setPlaying(!playing)
  }
  const clock = mine.samples[Math.min(n - 1, Math.floor(pos))]?.clock ?? ''
  const startClock = mine.samples[0]?.clock.slice(0, 5)

  const after = useMemo(() => fromPlanRun(mine), [mine])
  const before = useMemo(() => fromPlanRun(nothing), [nothing])
  const clear = useMemo(() => clearInfo(mine), [mine])
  const beforeClear = useMemo(() => clearInfo(nothing), [nothing])

  const sum = mine.summary
  const clearTxt = sum.walkway_clear_from_s === 0
    ? 'Never crowded'
    : sum.walkway_clear_clock
      ? `Clears at ${sum.walkway_clear_clock.slice(0, 5)}`
      : 'Still crowded'
  const short = `${clearTxt} · peak ${sum.peak_queue} · blocked ${sum.blocked_min} min`

  const playBar = (
    <div className="pb-top pb-inline" role="group" aria-label="Replay">
      <button type="button" className="btn primary round" onClick={toggle} aria-label={playing ? 'Pause' : 'Play'}>
        <Icon name={playing ? 'pause' : 'play'} size={16} />
      </button>
      <span className="muted small" title={SPEED_HINT}>Watch speed</span>
      <div className="seg" role="group" aria-label="Watch speed" title={SPEED_HINT}>
        {SPEEDS.map((s) => (
          <button key={s} type="button" className={speed === s ? 'on' : ''} onClick={() => setSpeed(s)}>
            {s}x
          </button>
        ))}
      </div>
      <span className="mono pb-clock">{clock.slice(0, 8)}</span>
    </div>
  )

  return (
    <div className="simleft">
      {above}

      <section className="stage">
        <div className="stage-head">
          <div className="seg" role="group" aria-label="Floor view">
            {/* before -> after: doing nothing on the left, the change on the right */}
            <button type="button" className={mode === 'nothing' ? 'on' : ''} onClick={() => setMode('nothing')}>
              {two ? 'A' : 'Before'}
            </button>
            <button type="button" className={mode === 'mine' ? 'on' : ''} onClick={() => setMode('mine')}>
              {two ? 'B' : 'After'}
            </button>
            <button type="button" className={mode === 'side' ? 'on' : ''} onClick={() => setMode('side')}>
              Side by side
            </button>
          </div>
          <span className="muted small stage-now">Floor at this moment</span>
        </div>
        <div className="stage-view">
          <div className={`panes ${mode === 'side' ? 'two' : ''}${two ? ' sit' : ''}`}>
            {mode !== 'mine' && <Pane title={two ? `A · ${two.a}` : 'Before · do nothing'} run={nothing} space={space} pos={pos} preview={previewPath} />}
            {mode !== 'nothing' && <Pane title={two ? `B · ${two.b}` : 'After · your change'} run={mine} space={space} pos={pos} preview={previewPath} />}
          </div>
        </div>
        <div className="stage-foot">
          <FloorLegend netScope="sim" />
          {playBar}
        </div>
      </section>

      <section className={`chartcard ${graphOpen ? 'open' : 'closed'}`}>
        <div className="cc-head">
          <button type="button" className="cc-toggle" onClick={() => setGraphOpen(!graphOpen)} aria-expanded={graphOpen} aria-controls="sim-chart" title={graphOpen ? 'Collapse the graph to make the floor bigger' : 'Expand the graph'}>
            <Icon name="chevron" size={14} style={{ transform: graphOpen ? 'rotate(180deg)' : undefined }} />
            <b>Forecast replay · next {Math.round(((mine.samples.length - 1) * 2) / 60)} min</b>
            <span className="muted small">{graphOpen ? 'Collapse' : 'Expand'}</span>
          </button>
          {afterNote && (
            <span className="chip mono" role="note" title="Applies to the After side only">
              After: {afterNote}
            </span>
          )}
          {!graphOpen && <span className="muted small cc-summary">{short}</span>}
          <span className="spacer" />
          {graphOpen && (
            <>
              <ChartModeToggle mode={cmode} onChange={setCmode} />
              <DataTag kind="simulated" title="This is a simulation, not the camera feed" />
            </>
          )}
        </div>
        {graphOpen && (
          <div id="sim-chart" className="cc-body">
            <FlowChart
              after={noDoNothing ? before : after}
              before={noDoNothing ? null : before}
              clear={noDoNothing ? beforeClear : clear}
              markers={markers}
              mode={cmode}
              pos={pos * 2}
              onSeek={seekS}
              startClock={startClock}
              afterName={two ? 'B' : noDoNothing ? 'Doing nothing' : 'After'}
              beforeName={two ? 'A' : 'Before'}
            />
            <div className="muted small cc-hint">Click or drag on the graph to jump the floor to that moment.</div>
          </div>
        )}
      </section>
    </div>
  )
}
