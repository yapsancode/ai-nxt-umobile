import { useEffect, useMemo, useRef, useState } from 'react'
import type { PlanResult, PlanRun, Space } from '../api/types'
import { Floor3D } from './Floor3D'
import { FloorLegend } from './FloorLegend'
import type { FloorView } from './FloorPlan'
import { Icon } from './Icon'
import { useInterp } from './replay'
import { LEVEL_TONE, LEVEL_WORD, mmss } from '../util'
import { useTheme } from '../theme'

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

function niceMax(v: number, floor: number): number {
  const m = Math.max(v, floor)
  if (m <= 5) return Math.ceil(m)
  if (m <= 10) return 10
  const step = m <= 30 ? 5 : m <= 60 ? 10 : 20
  return Math.ceil(m / step) * step
}

const CH = 86
const L = 34
const R = 38
const T = 17
const B = 14

function Chart({ mine, nothing, pos, n, markS, onSeek }: { mine: PlanRun; nothing: PlanRun; pos: number; n: number; markS: number | null; onSeek: (p: number) => void }) {
  const P = useTheme().palette
  const ref = useRef<HTMLDivElement | null>(null)
  const [w, setW] = useState(600)
  useEffect(() => {
    const el = ref.current
    if (!el) return
    const ro = new ResizeObserver(() => setW(Math.max(200, el.clientWidth)))
    ro.observe(el)
    setW(Math.max(200, el.clientWidth))
    return () => ro.disconnect()
  }, [])

  const pw = w - L - R
  const ph = CH - T - B
  const x = (i: number) => L + (i / Math.max(1, n - 1)) * pw
  const qMax = niceMax(Math.max(...mine.samples.slice(0, n).map((s) => s.queue), ...nothing.samples.slice(0, n).map((s) => s.queue)), 4)
  const dMax = Math.max(1, Math.ceil(Math.max(...mine.samples.slice(0, n).map((s) => s.walkway), ...nothing.samples.slice(0, n).map((s) => s.walkway)) * 2) / 2)
  const yq = (v: number) => T + (1 - v / qMax) * ph
  const yd = (v: number) => T + (1 - v / dMax) * ph
  const path = (run: PlanRun, f: 'queue' | 'walkway', yf: (v: number) => number) => run.samples.slice(0, n).map((s, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)},${yf(s[f]).toFixed(1)}`).join(' ')

  const step = [30, 60, 150].find((k) => n / k <= 9) ?? 300
  const ticks: number[] = []
  for (let i = 0; i < n; i += step) ticks.push(i)
  const clockAt = (i: number) => (mine.samples[Math.min(i, mine.samples.length - 1)]?.clock ?? '').slice(0, 5)
  const markI = markS !== null ? Math.min(n - 1, markS / 2) : null
  const px = x(Math.min(pos, n - 1))

  return (
    <div ref={ref} className="chartbox">
      <div className="scrubrow" style={{ paddingLeft: L - 8, paddingRight: R - 8 }}>
        <input
          type="range"
          className="scrub"
          min={0}
          max={n - 1}
          step={0.05}
          value={pos}
          style={{ ['--pct' as string]: `${(pos / Math.max(1, n - 1)) * 100}%` }}
          aria-label="Time"
          onChange={(e) => onSeek(Number(e.target.value))}
        />
        {markI !== null && <i className="scrub-mark" style={{ left: L + (markI / Math.max(1, n - 1)) * pw }} title="Your change" />}
      </div>
      <svg
        width={w}
        height={CH}
        viewBox={`0 0 ${w} ${CH}`}
        role="img"
        aria-label="Line length and walkway density over time"
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect()
          onSeek(Math.max(0, Math.min(n - 1, ((e.clientX - r.left - L) / pw) * (n - 1))))
        }}
      >
        <text x={0} y={9} className="axis">people</text>
        <text x={w} y={9} textAnchor="end" className="axis">p/m²</text>
        {[0, 1].map((k) => (
          <g key={k}>
            <line x1={L} x2={L + pw} y1={T + ph * k} y2={T + ph * k} stroke={P.grid} />
            <text x={L - 4} y={T + ph * k + 3} textAnchor="end" className="axis">{k === 0 ? qMax : 0}</text>
            <text x={L + pw + 4} y={T + ph * k + 3} className="axis">{k === 0 ? dMax : 0}</text>
          </g>
        ))}
        {ticks.map((i) => (
          <g key={i}>
            <line x1={x(i)} x2={x(i)} y1={T + ph} y2={T + ph + 3} stroke={P.tick} />
            <text x={x(i)} y={CH - 2} textAnchor="middle" className="axis">{clockAt(i)}</text>
          </g>
        ))}
        <path d={path(nothing, 'walkway', yd)} fill="none" stroke={P.ink} strokeOpacity={0.5} strokeWidth={1.2} strokeDasharray="4 3" />
        <path d={path(nothing, 'queue', yq)} fill="none" stroke={P.link} strokeOpacity={0.7} strokeWidth={1.5} strokeDasharray="4 3" />
        <path d={path(mine, 'walkway', yd)} fill="none" stroke={P.ink} strokeWidth={1.4} />
        <path d={path(mine, 'queue', yq)} fill="none" stroke={P.link} strokeWidth={1.8} />
        {markI !== null && <line x1={x(markI)} x2={x(markI)} y1={T - 2} y2={T + ph} stroke={P.ink} strokeOpacity={0.6} strokeDasharray="2 2" />}
        <line x1={px} x2={px} y1={T - 2} y2={T + ph} stroke={P.ink} strokeWidth={1.5} />
      </svg>
    </div>
  )
}

export function SimStage({ res, space }: { res: PlanResult; space: Space }) {
  const mine = res.suggested
  const nothing = res.baseline
  const n = Math.max(2, Math.min(mine.samples.length, nothing.samples.length))
  const [mode, setMode] = useState<Mode>('mine')
  const [pos, setPos] = useState(0)
  const [playing, setPlaying] = useState(true)
  const [speed, setSpeed] = useState(5)
  const posRef = useRef(0)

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
      // one sample is 2 s of floor time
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

  const seek = (v: number) => {
    posRef.current = v
    setPos(v)
  }
  const toggle = () => {
    if (!playing && posRef.current >= n - 1) seek(0)
    setPlaying(!playing)
  }
  const clock = mine.samples[Math.min(n - 1, Math.floor(pos))]?.clock ?? ''
  const marked = mine.action !== 'do_nothing' && mine.action_at_s !== null ? mine.action_at_s : null

  return (
    <div className="simleft">
      <section className="stage">
        <div className="stage-head">
          <div className="seg" role="group" aria-label="Floor view">
            {/* before → after: doing nothing on the left, the change on the right */}
            <button type="button" className={mode === 'nothing' ? 'on' : ''} onClick={() => setMode('nothing')}>Before: do nothing</button>
            <button type="button" className={mode === 'mine' ? 'on' : ''} onClick={() => setMode('mine')}>After: your change</button>
            <button type="button" className={mode === 'side' ? 'on' : ''} onClick={() => setMode('side')}>Side by side</button>
          </div>
          <span className="spacer" />
          <span className="pill amber" title="This is a simulation, not the camera feed">SIMULATED</span>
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

      <section className="playbar">
        <div className="pb-top">
          <button type="button" className="btn primary round" onClick={toggle} aria-label={playing ? 'Pause' : 'Play'}>
            <Icon name={playing ? 'pause' : 'play'} size={16} />
          </button>
          <div className="seg" role="group" aria-label="Speed">
            {SPEEDS.map((s) => (
              <button key={s} type="button" className={speed === s ? 'on' : ''} onClick={() => setSpeed(s)}>{s}x</button>
            ))}
          </div>
          <span className="mono pb-clock">{clock}</span>
          <span className="spacer" />
          <span className="pb-legend">
            <span><i className="ln dash" />Before</span>
            <span><i className="ln" />After</span>
            <span><i className="sw blue" />Line</span>
            <span><i className="sw white" />Walkway</span>
            {marked !== null && <span><i className="mk" />Change time</span>}
          </span>
        </div>
        <Chart mine={mine} nothing={nothing} pos={pos} n={n} markS={marked} onSeek={seek} />
      </section>
    </div>
  )
}
