import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type ScenarioPatch } from '../api/client'
import type { Preset, ScenarioControls, ScenarioEvent } from '../api/types'
import { Legend, viewFromFrame } from '../components/FloorPlan'
import { Floor3D } from '../components/Floor3D'
import { LevelChip } from '../components/Owner'
import { levelOf, useApp } from '../util'

const DEFAULT_ARRIVALS = 6

function Slider({ label, sub, readout, value, min, max, step, onChange }: { label: string; sub?: string; readout: React.ReactNode; value: number; min: number; max: number; step: number; onChange: (v: number) => void }) {
  const pct = ((value - min) / (max - min)) * 100
  return (
    <div className="slider">
      <div className="slider-head">
        <label>{label}</label>
        <output>{readout}</output>
      </div>
      <input type="range" min={min} max={max} step={step} value={value} style={{ ['--pct' as string]: `${pct}%` }} onChange={(e) => onChange(Number(e.target.value))} aria-label={label} />
      {sub && <div className="hint">{sub}</div>}
    </div>
  )
}

function Switch({ on, onChange, label, sub }: { on: boolean; onChange: (v: boolean) => void; label: string; sub?: string }) {
  return (
    <div className="switch-row">
      <div>
        <div className="sw-label">{label}</div>
        {sub && <div className="hint">{sub}</div>}
      </div>
      <button type="button" role="switch" aria-checked={on} aria-label={label} className={`switch ${on ? 'on' : ''}`} onClick={() => onChange(!on)}>
        <span />
      </button>
    </div>
  )
}

const PRESETS: { v: Preset; n: string; t: string; d: string }[] = [
  { v: 'observe', n: '1', t: 'Normal day', d: 'Steady customers, one till, the line stays in its area.' },
  { v: 'spot', n: '2', t: 'Line starts to grow', d: 'Customers arrive faster than the till can serve, so the line creeps into the walkway.' },
  { v: 'respond', n: '3', t: 'Respond', d: 'A busy line, then till 2 opens and you see the walkway clear.' },
]

const EVENTS: { e: ScenarioEvent; t: string; d: string }[] = [
  { e: 'rush', t: 'Rush of customers', d: '25 customers arrive within 30 seconds' },
  { e: 'stationary_group', t: 'Group stops in the walkway', d: '4 people stand still for 40 seconds' },
  { e: 'camera_drop', t: 'Camera drops out', d: 'The counts become uncertain' },
  { e: 'staff_break', t: 'Cashier takes a break', d: 'A till closes for a while' },
]

export function Practice() {
  const { frame, space, online } = useApp()
  const [c, setC] = useState<ScenarioControls | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [preset, setPreset] = useState<Preset | null>(null)
  const [flash, setFlash] = useState<string | null>(null)
  const [more, setMore] = useState(false)
  const [seedText, setSeedText] = useState('')
  const pending = useRef<ScenarioPatch>({})
  const timer = useRef<number | undefined>(undefined)
  const inflight = useRef(0)

  const apply = useCallback((v: ScenarioControls) => {
    setC(v)
    setSeedText(String(v.seed))
  }, [])

  // always re-read the server's controls so sliders never go stale
  const reload = useCallback(() => {
    if (inflight.current > 0 || Object.keys(pending.current).length > 0) return
    api.scenario().then((v) => {
      if (inflight.current === 0 && Object.keys(pending.current).length === 0) apply(v)
      setErr(null)
    }).catch((e: Error) => setErr(e.message))
  }, [apply])

  useEffect(() => {
    if (online) reload()
  }, [online, reload])
  useEffect(() => {
    const onFocus = () => reload()
    const onVis = () => document.visibilityState === 'visible' && reload()
    window.addEventListener('focus', onFocus)
    document.addEventListener('visibilitychange', onVis)
    return () => {
      window.removeEventListener('focus', onFocus)
      document.removeEventListener('visibilitychange', onVis)
    }
  }, [reload])

  const flush = useCallback(() => {
    const body = pending.current
    pending.current = {}
    inflight.current++
    api
      .setScenario(body)
      .then(() => setErr(null))
      .catch((e: Error) => setErr(e.message))
      .finally(() => {
        inflight.current--
        reload()
      })
  }, [reload])

  const set = useCallback(
    (patch: Partial<ScenarioControls>, immediate = false) => {
      setC((p) => (p ? { ...p, ...patch } : p))
      pending.current = { ...pending.current, ...patch }
      window.clearTimeout(timer.current)
      timer.current = window.setTimeout(flush, immediate ? 0 : 140)
    },
    [flush],
  )

  const direct = (body: ScenarioPatch, msg?: string) => {
    inflight.current++
    api
      .setScenario(body)
      .then((v) => {
        apply(v)
        setErr(null)
        if (msg) {
          setFlash(msg)
          window.setTimeout(() => setFlash(null), 2500)
        }
      })
      .catch((e: Error) => setErr(e.message))
      .finally(() => {
        inflight.current--
        reload()
      })
  }

  const f = frame?.forecast
  const demand = f?.arrivals_per_min ?? 0
  const cap = f?.capacity_per_min ?? 0
  const growth = demand - cap
  const tills = frame?.lanes_open ?? 1
  let consequence = '…'
  let bad = false
  if (f) {
    if (growth > 0.5) {
      bad = true
      consequence = `Customers arrive faster than the ${tills > 1 ? 'tills' : 'till'} can serve (${Math.round(demand)} vs ${Math.round(cap)} per min): the line grows by about ${Math.round(growth)} ${Math.round(growth) === 1 ? 'person' : 'people'} every minute.`
    } else consequence = `The ${tills > 1 ? 'tills keep' : 'till keeps'} up: the line stays short.`
  }

  if (!c) {
    return (
      <div className="page">
        <h1>Practice floor</h1>
        <div className="card empty">{err ?? (online ? 'Loading controls' : 'Waiting for server')}</div>
      </div>
    )
  }
  const arrPct = Math.round(((c.checkout_per_min - DEFAULT_ARRIVALS) / DEFAULT_ARRIVALS) * 100)

  return (
    <div className="page practice">
      <div className="page-head">
        <div>
          <h1>Practice floor</h1>
          <p className="muted lead">A simulated shop for hands-on play. Change things and watch what the line does.</p>
        </div>
        <span className="pill amber">SIMULATED FLOOR</span>
      </div>

      <div className="practice-grid">
        <div className="practice-left">
          <section className="card plan-card">
            <div className="plan-wrap">
              {space && frame ? <Floor3D space={space} view={viewFromFrame(frame)} density={frame.passage.density} /> : <div className="empty">{online ? 'Loading floor plan' : 'Waiting for server'}</div>}
              {frame?.scenario && <span className="plan-badge pill amber">SCENARIO</span>}
            </div>
            <Legend />
          </section>
          <section className={`consequence ${bad ? 'bad' : 'good'}`} aria-live="polite">
            {consequence}
            {frame && (
              <div className="cons-chips">
                <span>Walkway <LevelChip level={levelOf(frame.passage.los)} /></span>
                <span>Entrance <LevelChip level={levelOf(frame.entrance.los)} /></span>
                <span className="muted">{frame.queue.length} waiting in line</span>
              </div>
            )}
          </section>
        </div>

        <aside className="card lab">
          <div className="lab-sec first">
            <div className="lab-title">Quick starts</div>
            <div className="presets">
              {PRESETS.map((p) => (
                <button key={p.v} type="button" className={`preset ${preset === p.v ? 'on' : ''}`} onClick={() => { setPreset(p.v); direct({ preset: p.v }) }}>
                  <b>{p.n}. {p.t}</b>
                  <span>{p.d}</span>
                </button>
              ))}
            </div>
          </div>

          <div className="lab-sec">
            <div className="lab-title">How busy is the shop?</div>
            <Slider
              label="Customers heading to the till"
              sub="per minute"
              readout={<><b>{c.checkout_per_min}</b> per minute · <span className={arrPct > 0 ? 'amber' : ''}>{arrPct === 0 ? 'usual' : `${arrPct > 0 ? '+' : ''}${arrPct}% vs usual (${DEFAULT_ARRIVALS})`}</span></>}
              value={c.checkout_per_min} min={0} max={30} step={1} onChange={(v) => set({ checkout_per_min: v })}
            />
            <Slider label="People walking past" sub="per minute, through the walkway" readout={<><b>{c.passers_per_min}</b> per minute</>} value={c.passers_per_min} min={0} max={40} step={1} onChange={(v) => set({ passers_per_min: v })} />
            <Slider label="Time per customer at the till" readout={<><b>{c.service_s}</b> seconds</>} value={c.service_s} min={5} max={60} step={1} onChange={(v) => set({ service_s: v })} />
            <Slider label="Walking speed" readout={<><b>{c.walk_speed.toFixed(2)}</b> m/s</>} value={c.walk_speed} min={0.8} max={1.4} step={0.05} onChange={(v) => set({ walk_speed: v })} />
          </div>

          <div className="lab-sec">
            <div className="lab-title">What you can do about it</div>
            <Switch label="Open till 2" sub={`${frame?.lanes_open ?? '–'} ${frame?.lanes_open === 1 ? 'till' : 'tills'} open now`} on={c.lane2} onChange={(v) => set({ lane2: v }, true)} />
            <Switch label="Send the line into the shop aisle" sub="Moves the waiting line into the store, away from the walkway" on={c.reroute} onChange={(v) => set({ reroute: v }, true)} />
            <Switch label="Fold the line inside the barriers" sub="A tighter zig-zag line that takes less room" on={c.barrier === 'folded'} onChange={(v) => set({ barrier: v ? 'folded' : 'straight' }, true)} />
          </div>

          <div className="lab-sec">
            <div className="lab-title">Make something happen</div>
            <div className="events">
              {EVENTS.map((ev) => (
                <button key={ev.e} type="button" className="event" onClick={() => direct({ event: ev.e }, `${ev.t}`)}>
                  <b>{ev.t}</b>
                  <span>{ev.d}</span>
                </button>
              ))}
            </div>
            {flash && <div className="flash">Started: {flash}</div>}
          </div>

          <div className="lab-sec">
            <button type="button" className="linkbtn" onClick={() => setMore(!more)} aria-expanded={more}>{more ? 'Hide simulator settings' : 'Simulator settings'}</button>
            {more && (
              <>
                <div className="row-split">
                  <span className="sw-label">Speed</span>
                  <div className="seg" role="group" aria-label="Playback">
                    <button type="button" className={c.paused ? 'on' : ''} onClick={() => set({ paused: !c.paused }, true)}>{c.paused ? 'Paused' : 'Pause'}</button>
                    {[1, 2, 5].map((s) => (
                      <button key={s} type="button" className={!c.paused && c.speed === s ? 'on' : ''} onClick={() => set({ speed: s, paused: false }, true)}>{s}x</button>
                    ))}
                  </div>
                </div>
                <div className="row-split">
                  <span className="sw-label">Network link (simulated)</span>
                  <div className="seg" role="group" aria-label="Link">
                    <button type="button" className={c.link === '5g' ? 'on' : ''} onClick={() => set({ link: '5g' }, true)}>5G slice</button>
                    <button type="button" className={c.link === 'wifi' ? 'on' : ''} onClick={() => set({ link: 'wifi' }, true)}>Crowded Wi-Fi</button>
                  </div>
                </div>
                <div className="row-split">
                  <label className="sw-label" htmlFor="seed">Random seed</label>
                  <input id="seed" className="input seed" inputMode="numeric" value={seedText} onChange={(e) => setSeedText(e.target.value.replace(/[^0-9]/g, ''))}
                    onBlur={() => seedText !== '' && Number(seedText) !== c.seed && set({ seed: Number(seedText) }, true)} onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()} />
                  <button type="button" className="btn" onClick={() => direct({ reset: true }, 'Back to the start')}>Start over</button>
                </div>
                <div className="hint mono">Simulated time {frame?.clock ?? '--:--:--'} · the same seed replays the same run</div>
              </>
            )}
            {!more && (
              <button type="button" className="btn" onClick={() => direct({ reset: true }, 'Back to the start')}>Start over</button>
            )}
          </div>
          {err && <div className="err">{err}</div>}
        </aside>
      </div>
    </div>
  )
}
