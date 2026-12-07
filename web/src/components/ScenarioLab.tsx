import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type ScenarioPatch } from '../api/client'
import type { Frame, Preset, ScenarioControls, ScenarioEvent } from '../api/types'
import { f1 } from '../util'

interface SliderProps {
  label: string
  hint: string
  unit: string
  value: number
  min: number
  max: number
  step: number
  digits?: number
  onChange: (v: number) => void
}

function Slider({ label, hint, unit, value, min, max, step, digits = 0, onChange }: SliderProps) {
  const pct = ((value - min) / (max - min)) * 100
  return (
    <div className="slider">
      <div className="slider-head">
        <label>{label}</label>
        <output>
          <b>{value.toFixed(digits)}</b> {unit}
        </output>
      </div>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        style={{ ['--pct' as string]: `${pct}%` }}
        onChange={(e) => onChange(Number(e.target.value))}
        aria-label={label}
      />
      <div className="hint">{hint}</div>
    </div>
  )
}

function Seg<T extends string | number>({
  value,
  options,
  onChange,
  label,
}: {
  value: T | null
  options: { v: T; t: string }[]
  onChange: (v: T) => void
  label: string
}) {
  return (
    <div className="seg" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={String(o.v)} className={o.v === value ? 'on' : ''} onClick={() => onChange(o.v)} type="button">
          {o.t}
        </button>
      ))}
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
      <button type="button" role="switch" aria-checked={on} className={`switch ${on ? 'on' : ''}`} onClick={() => onChange(!on)}>
        <span />
      </button>
    </div>
  )
}

export function ScenarioLab({ frame, online }: { frame: Frame | null; online: boolean }) {
  const [c, setC] = useState<ScenarioControls | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [preset, setPreset] = useState<Preset | null>(null)
  const [flash, setFlash] = useState<string | null>(null)
  const pending = useRef<ScenarioPatch>({})
  const timer = useRef<number | undefined>(undefined)
  const inflight = useRef(0)
  const [seedText, setSeedText] = useState('')

  useEffect(() => {
    if (c || !online) return
    api
      .scenario()
      .then((v) => {
        setC(v)
        setSeedText(String(v.seed))
        setErr(null)
      })
      .catch((e: Error) => setErr(e.message))
  }, [online, c])

  const apply = useCallback((v: ScenarioControls) => {
    setC(v)
    setSeedText(String(v.seed))
  }, [])

  const flush = useCallback(() => {
    const body = pending.current
    pending.current = {}
    inflight.current++
    api
      .setScenario(body)
      .then((v) => {
        inflight.current--
        // ignore stale responses while the user is still dragging
        if (inflight.current === 0 && Object.keys(pending.current).length === 0) apply(v)
        setErr(null)
      })
      .catch((e: Error) => {
        inflight.current--
        setErr(e.message)
      })
  }, [apply])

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
  }

  const f = frame?.forecast
  const delta = f ? f.arrivals_per_min - f.capacity_per_min : 0

  if (!c) {
    return (
      <aside className="lab card">
        <h2>Scenario Lab</h2>
        <p className="muted">{err ?? (online ? 'Loading controls' : 'Waiting for server')}</p>
      </aside>
    )
  }

  const events: { e: ScenarioEvent; t: string; d: string }[] = [
    { e: 'rush', t: 'Rush', d: '25 arrivals in 30 s' },
    { e: 'stationary_group', t: 'Stationary group', d: '4 people stop for 40 s' },
    { e: 'camera_drop', t: 'Camera drop', d: 'zone goes uncertain' },
    { e: 'staff_break', t: 'Staff break', d: 'a checkout closes' },
  ]

  return (
    <aside className="lab card">
      <div className="lab-head">
        <h2>Scenario Lab</h2>
        <span className="pill amber">SIMULATED FLOOR</span>
      </div>

      <div className="readout" aria-live="polite">
        <div>
          <span>Capacity</span>
          <b>{f ? f1(f.capacity_per_min) : '–'}</b>
          <small>/min</small>
        </div>
        <div>
          <span>Demand</span>
          <b>{f ? f1(f.arrivals_per_min) : '–'}</b>
          <small>/min</small>
        </div>
        <div className={delta > 0.05 ? 'bad' : 'ok'}>
          <span>Queue</span>
          <b>{f ? `${delta >= 0 ? '+' : ''}${f1(delta)}` : '–'}</b>
          <small>/min</small>
        </div>
      </div>
      <div className="readout-line">
        Capacity {f ? f1(f.capacity_per_min) : '–'}/min · Demand {f ? f1(f.arrivals_per_min) : '–'}/min · Queue {f ? `${delta >= 0 ? '+' : ''}${f1(delta)}` : '–'}/min
      </div>

      <div className="lab-sec">
        <div className="lab-title">Presets</div>
        <Seg<Preset>
          label="Presets"
          value={preset}
          onChange={(p) => {
            setPreset(p)
            direct({ preset: p })
          }}
          options={[
            { v: 'observe', t: '1 Observe flow' },
            { v: 'spot', t: '2 Spot a queue' },
            { v: 'respond', t: '3 Respond' },
          ]}
        />
      </div>

      <div className="lab-sec">
        <div className="lab-title">Demand</div>
        <Slider label="Checkout arrivals" hint="people joining the checkout queue" unit="/min" value={c.checkout_per_min} min={0} max={30} step={1} onChange={(v) => set({ checkout_per_min: v })} />
        <Slider label="Passers-by" hint="people walking through the passage" unit="/min" value={c.passers_per_min} min={0} max={40} step={1} onChange={(v) => set({ passers_per_min: v })} />
        <Slider label="Service time" hint="seconds per customer at a lane" unit="s" value={c.service_s} min={5} max={60} step={1} onChange={(v) => set({ service_s: v })} />
        <Slider label="Walking speed" hint="crowd model free speed" unit="m/s" value={c.walk_speed} min={0.8} max={1.4} step={0.05} digits={2} onChange={(v) => set({ walk_speed: v })} />
      </div>

      <div className="lab-sec">
        <div className="lab-title">Response</div>
        <Switch label="Lane 2" sub={`${frame?.lanes_open ?? '–'} lane(s) open now`} on={c.lane2} onChange={(v) => set({ lane2: v }, true)} />
        <Switch label="Reroute passers" sub="send through-traffic another way" on={c.reroute} onChange={(v) => set({ reroute: v }, true)} />
        <div className="row-split">
          <span className="sw-label">Barrier</span>
          <Seg<'straight' | 'folded'>
            label="Barrier layout"
            value={c.barrier}
            onChange={(v) => set({ barrier: v }, true)}
            options={[
              { v: 'straight', t: 'Straight' },
              { v: 'folded', t: 'Folded' },
            ]}
          />
        </div>
      </div>

      <div className="lab-sec">
        <div className="lab-title">Events</div>
        <div className="events">
          {events.map((ev) => (
            <button key={ev.e} type="button" className="btn" title={ev.d} onClick={() => direct({ event: ev.e }, `${ev.t} triggered`)}>
              {ev.t}
            </button>
          ))}
        </div>
        <div className="row-split">
          <span className="sw-label">Network link</span>
          <Seg<'5g' | 'wifi'>
            label="Link"
            value={c.link}
            onChange={(v) => set({ link: v }, true)}
            options={[
              { v: '5g', t: '5G slice' },
              { v: 'wifi', t: 'Crowded Wi-Fi' },
            ]}
          />
        </div>
        <div className="hint">Link is simulated.</div>
      </div>

      <div className="lab-sec">
        <div className="lab-title">Playback</div>
        <div className="row-split">
          <div className="seg" role="group" aria-label="Playback">
            <button type="button" className={c.paused ? 'on' : ''} onClick={() => set({ paused: !c.paused }, true)} aria-label={c.paused ? 'Resume' : 'Pause'}>
              {c.paused ? 'Paused' : 'Pause'}
            </button>
            {[1, 2, 5].map((s) => (
              <button key={s} type="button" className={!c.paused && c.speed === s ? 'on' : ''} onClick={() => set({ speed: s, paused: false }, true)}>
                {s}x
              </button>
            ))}
          </div>
        </div>
        <div className="row-split">
          <label className="sw-label" htmlFor="seed">
            Seed
          </label>
          <input
            id="seed"
            className="input seed"
            inputMode="numeric"
            value={seedText}
            onChange={(e) => setSeedText(e.target.value.replace(/[^0-9]/g, ''))}
            onBlur={() => seedText !== '' && Number(seedText) !== c.seed && set({ seed: Number(seedText) }, true)}
            onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
          />
          <button type="button" className="btn" onClick={() => direct({ reset: true }, 'Scenario reset')}>
            Reset
          </button>
        </div>
        <div className="hint mono">Sim {frame?.clock ?? '--:--:--'} · same seed replays the same run</div>
      </div>

      {flash && <div className="flash">{flash}</div>}
      {err && <div className="err">{err}</div>}
    </aside>
  )
}
