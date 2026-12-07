import { useEffect, useMemo, useRef, useState } from 'react'
import type { PlanRun, PlanSample, Space } from '../api/types'
import { Icon } from '../components/Icon'
import { Floor3D } from '../components/Floor3D'
import { FloorPlan, Legend, dotsFromSample, type Dot, type FloorView } from '../components/FloorPlan'
import { LevelChip } from '../components/Owner'
import { Timeline } from '../components/Timeline'
import { ACTION_DONE, mmss, owner, useApp } from '../util'

interface Match {
  map: Int32Array // index in B for each person in A, or -1
  newB: number[] // people in B with no partner in A
}

function buildMatch(a: PlanSample, b: PlanSample): Match {
  const A = a.people
  const B = b.people
  const map = new Int32Array(A.length).fill(-1)
  const used = new Uint8Array(B.length)
  // same order and nobody jumps: assume stable ordering
  if (A.length === B.length && A.every((p, i) => Math.hypot(p[0] - B[i][0], p[1] - B[i][1]) < 3.2)) {
    for (let i = 0; i < A.length; i++) map[i] = i
    return { map, newB: [] }
  }
  for (let i = 0; i < A.length; i++) {
    let best = -1
    let bd = 3.6
    for (let j = 0; j < B.length; j++) {
      if (used[j]) continue
      const d = Math.hypot(A[i][0] - B[j][0], A[i][1] - B[j][1]) + (A[i][2] === B[j][2] ? 0 : 1.2)
      if (d < bd) {
        bd = d
        best = j
      }
    }
    if (best >= 0) {
      map[i] = best
      used[best] = 1
    }
  }
  const newB: number[] = []
  for (let j = 0; j < B.length; j++) if (!used[j]) newB.push(j)
  return { map, newB }
}

function useInterp(run: PlanRun) {
  const cache = useRef<Map<number, Match>>(new Map())
  useEffect(() => {
    cache.current = new Map()
  }, [run])
  return (pos: number): Dot[] => {
    const s = run.samples
    const i = Math.max(0, Math.min(s.length - 1, Math.floor(pos)))
    const f = Math.max(0, Math.min(1, pos - i))
    if (i >= s.length - 1 || f === 0) return dotsFromSample(s[i])
    let m = cache.current.get(i)
    if (!m) {
      m = buildMatch(s[i], s[i + 1])
      cache.current.set(i, m)
    }
    const da = dotsFromSample(s[i])
    const db = dotsFromSample(s[i + 1])
    const out: Dot[] = []
    da.forEach((d, k) => {
      const j = m.map[k]
      if (j >= 0) out.push({ x: d.x + (db[j].x - d.x) * f, y: d.y + (db[j].y - d.y) * f, k: f < 0.5 ? d.k : db[j].k })
      else if (f < 0.5) out.push(d)
    })
    if (f >= 0.5) for (const j of m.newB) out.push(db[j])
    return out
  }
}

/** Two WebGL canvases are only worth it on a wide window; narrower windows keep the flat SVG plan. */
function useWide() {
  const [w, setW] = useState(() => window.innerWidth >= 1100)
  useEffect(() => {
    const f = () => setW(window.innerWidth >= 1100)
    window.addEventListener('resize', f)
    return () => window.removeEventListener('resize', f)
  }, [])
  return w
}

function Side({ title, run, space, pos, toast, tone }: { title: string; run: PlanRun; space: Space; pos: number; toast: string | null; tone: 'grey' | 'blue' }) {
  const interp = useInterp(run)
  const wide = useWide()
  const i = Math.max(0, Math.min(run.samples.length - 1, Math.floor(pos)))
  const s = run.samples[i]
  const view: FloorView = useMemo(
    () => ({ dots: interp(pos), lanesOpen: s.lanes_open, walkway: s.walkway_level, entrance: s.entrance_level }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [pos, run],
  )
  return (
    <section className={`card side ${tone}`}>
      <h2>{title}</h2>
      <div className="plan-wrap">
        {wide ? <Floor3D space={space} view={view} density={s.walkway} smooth={false} /> : <FloorPlan space={space} view={view} />}
        {toast && <div className="toast" role="status"><Icon name="check" size={16} />{toast}</div>}
      </div>
      <div className="counters">
        <div><span>Waiting</span><b>{s.queue} <small>{s.queue === 1 ? 'person' : 'people'}</small></b></div>
        <div><span>Wait</span><b>{mmss(s.wait_s)} <small>min</small></b></div>
        <div><span>Walkway</span><LevelChip level={s.walkway_level} /></div>
        <div><span>Entrance</span><LevelChip level={s.entrance_level} /></div>
      </div>
    </section>
  )
}

export function Compare() {
  const { plan, space } = useApp()
  const [pos, setPos] = useState(0)
  const [playing, setPlaying] = useState(true)
  const [speed, setSpeed] = useState(10)
  const posRef = useRef(0)
  const n = plan ? Math.min(plan.baseline.samples.length, plan.suggested.samples.length) : 0

  useEffect(() => {
    posRef.current = 0
    setPos(0)
    setPlaying(true)
  }, [plan])

  useEffect(() => {
    if (!playing || n < 2) return
    let raf = 0
    let last = performance.now()
    let lastDraw = 0
    const tick = (now: number) => {
      const dt = (now - last) / 1000
      last = now
      // one sample is 2 s of floor time; at 10x that is one sample per 200 ms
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

  if (!plan || !space) {
    return (
      <div className="page">
        <div className="page-head"><div><h1>Compare</h1></div></div>
        <div className="card empty cta">
          <p>{!plan ? 'Nothing to compare yet. Run a plan first, then watch it play out here.' : 'Loading floor plan'}</p>
          {!plan && <a className="btn primary xl" href="#/plan">Go to Plan ahead</a>}
        </div>
      </div>
    )
  }
  const sug = plan.suggested
  const sample = plan.baseline.samples[Math.min(n - 1, Math.floor(pos))]
  const t = Math.floor(pos) * 2
  const acted = sug.action_at_s !== null && sug.action !== 'do_nothing'
  const toast = acted && t >= (sug.action_at_s ?? 0) && t < (sug.action_at_s ?? 0) + 10 ? ACTION_DONE[sug.action] ?? 'Action taken' : null

  return (
    <div className="page compare">
      <div className="page-head">
        <div>
          <h1>Will the suggestion help?</h1>
          <p className="verdict-line">{owner(plan.verdict)}</p>
        </div>
      </div>

      <div className="player card">
        <button type="button" className="btn primary round" onClick={() => {
          if (posRef.current >= n - 1) {
            posRef.current = 0
            setPos(0)
          }
          setPlaying(!playing)
        }} aria-label={playing ? 'Pause' : 'Play'}>
          <Icon name={playing ? 'pause' : 'play'} size={20} />
        </button>
        <div className="seg" role="group" aria-label="Speed">
          {[5, 10, 20].map((s) => (
            <button key={s} type="button" className={speed === s ? 'on' : ''} onClick={() => setSpeed(s)}>{s}x</button>
          ))}
        </div>
        <input type="range" className="scrub" min={0} max={n - 1} step={0.05} value={pos} style={{ ['--pct' as string]: `${(pos / (n - 1)) * 100}%` }} aria-label="Time" onChange={(e) => {
          const v = Number(e.target.value)
          posRef.current = v
          setPos(v)
        }} />
        <div className="mono clock-big">{sample?.clock ?? ''}</div>
      </div>

      <div className="sides">
        <Side title="If you do nothing" run={plan.baseline} space={space} pos={pos} toast={null} tone="grey" />
        <Side title={`With the suggestion: ${owner(sug.label)}`} run={sug} space={space} pos={pos} toast={toast} tone="blue" />
      </div>
      <Legend />

      <section className="card">
        <h2>The whole timeline</h2>
        <Timeline result={plan} cursor={pos} />
      </section>
      <p className="footer-note">{owner(plan.situation_label)}. Simulated, not live data.</p>
    </div>
  )
}
