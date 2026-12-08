import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { PlanResult, PlanRun, Space } from '../api/types'
import { Floor3D } from './Floor3D'
import { FloorLegend } from './FloorLegend'
import type { FloorView } from './FloorPlan'
import { Icon } from './Icon'
import { useInterp } from './replay'
import { FlowChart, ChartModeToggle, useChartMode } from './chart/FlowChart'
import { clearInfo, fromPlanRun, type ChartMarker } from './chart/chartData'
import { LEVEL_TONE, LEVEL_WORD, mmss } from '../util'

type Mode = 'mine' | 'nothing' | 'side'
const SPEEDS = [1, 5, 20]

function Pane({ title, run, space, pos }: { title: string; run: PlanRun; space: Space; pos: number }) {
  const interp = useInterp(run)
  const i = Math.max(0, Math.min(run.samples.length - 1, Math.floor(pos)))
  const s = run.samples[i]
  const view: FloorView = useMemo(() => ({ dots: interp(pos), lanesOpen: s.lanes_open, walkway: s.walkway_level, entrance: s.entrance_level }), [interp, pos, s])
  return (
    <div className="pane">
      <div className="pane-floor">
        <Floor3D space={space} view={view} density={s.walkway} smooth={false} />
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
 * Simulate's main view: the graph (line length, walkway blocked, clears at, Before dashed vs After solid)
 * with the play bar, and the floor as a smaller panel underneath. `above` is rendered on top (the Ask box).
 */
export function SimGraphStage({ res, space, markers, above, noDoNothing }: { res: PlanResult; space: Space; markers: ChartMarker[]; above?: ReactNode; noDoNothing?: boolean }) {
  const mine = res.suggested
  const nothing = res.baseline
  const n = Math.max(2, Math.min(mine.samples.length, nothing.samples.length))
  const [mode, setMode] = useState<Mode>('mine')
  const [pos, setPos] = useState(0) // in samples (one is 2 s of floor time)
  const [playing, setPlaying] = useState(true)
  const [speed, setSpeed] = useState(5)
  const posRef = useRef(0)
  const [cmode, setCmode] = useChartMode()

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

  return (
    <div className="simleft">
      {above}
      <section className="chartcard">
        <FlowChart
          after={noDoNothing ? before : after}
          before={noDoNothing ? null : before}
          clear={noDoNothing ? beforeClear : clear}
          markers={markers}
          mode={cmode}
          pos={pos * 2}
          onSeek={seekS}
          startClock={startClock}
          afterName={noDoNothing ? 'Doing nothing' : 'After'}
          beforeName="Before"
          title={
            <>
              <b>Line and walkway over time</b>
            </>
          }
          toggle={
            <div className="fc-tools">
              <ChartModeToggle mode={cmode} onChange={setCmode} />
              <span className="pill amber" title="This is a simulation, not the camera feed">
                SIMULATED
              </span>
            </div>
          }
        />
        <div className="pb-top">
          <button type="button" className="btn primary round" onClick={toggle} aria-label={playing ? 'Pause' : 'Play'}>
            <Icon name={playing ? 'pause' : 'play'} size={16} />
          </button>
          <div className="seg" role="group" aria-label="Speed">
            {SPEEDS.map((s) => (
              <button key={s} type="button" className={speed === s ? 'on' : ''} onClick={() => setSpeed(s)}>
                {s}x
              </button>
            ))}
          </div>
          <span className="mono pb-clock">{clock.slice(0, 8)}</span>
          <span className="spacer" />
          <span className="muted small">Click or drag on the graph to jump in time.</span>
        </div>
      </section>

      <section className="stage mini">
        <div className="stage-head">
          <div className="seg" role="group" aria-label="Floor view">
            {/* before → after: doing nothing on the left, the change on the right */}
            <button type="button" className={mode === 'nothing' ? 'on' : ''} onClick={() => setMode('nothing')}>
              Before
            </button>
            <button type="button" className={mode === 'mine' ? 'on' : ''} onClick={() => setMode('mine')}>
              After
            </button>
            <button type="button" className={mode === 'side' ? 'on' : ''} onClick={() => setMode('side')}>
              Side by side
            </button>
          </div>
          <span className="muted small">Floor at this moment</span>
        </div>
        <div className="stage-view">
          <div className={`panes ${mode === 'side' ? 'two' : ''}`}>
            {mode !== 'mine' && <Pane title="Before · do nothing" run={nothing} space={space} pos={pos} />}
            {mode !== 'nothing' && <Pane title="After · your change" run={mine} space={space} pos={pos} />}
          </div>
        </div>
        <div className="stage-foot">
          <FloorLegend />
        </div>
      </section>
    </div>
  )
}
