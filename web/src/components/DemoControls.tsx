import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type ScenarioPatch } from '../api/client'
import type { Preset, ScenarioControls, ScenarioEvent } from '../api/types'
import { Icon } from './Icon'

const PRESETS: { v: Preset; t: string }[] = [
  { v: 'observe', t: 'Normal day' },
  { v: 'spot', t: 'Line starts to grow' },
  { v: 'respond', t: 'Busy line, then another till' },
]

const EVENTS: { e: ScenarioEvent; t: string }[] = [
  { e: 'rush', t: 'Rush of customers' },
  { e: 'stationary_group', t: 'Group stops in walkway' },
  { e: 'camera_drop', t: 'Camera drops out' },
  { e: 'staff_break', t: 'Cashier takes a break' },
]

/** Top-bar button and popover that steer the simulated camera feed (the demo's stand-in for a real camera). */
export function DemoControls() {
  const [open, setOpen] = useState(false)
  const [c, setC] = useState<ScenarioControls | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [flash, setFlash] = useState<string | null>(null)
  const [preset, setPreset] = useState<Preset | null>(null)
  const box = useRef<HTMLDivElement | null>(null)

  const load = useCallback(() => {
    api.scenario().then((v) => { setC(v); setErr(null) }).catch((e: Error) => setErr(e.message))
  }, [])

  useEffect(() => {
    if (open) load()
  }, [open, load])

  useEffect(() => {
    if (!open) return
    const down = (e: PointerEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(false)
    }
    const key = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false)
    document.addEventListener('pointerdown', down)
    document.addEventListener('keydown', key)
    return () => {
      document.removeEventListener('pointerdown', down)
      document.removeEventListener('keydown', key)
    }
  }, [open])

  const send = (body: ScenarioPatch, msg?: string) => {
    api
      .setScenario(body)
      .then((v) => {
        setC(v)
        setErr(null)
        if (msg) {
          setFlash(msg)
          window.setTimeout(() => setFlash(null), 2500)
        }
      })
      .catch((e: Error) => setErr(e.message))
  }

  return (
    <div className="demo" ref={box}>
      <button type="button" className={`btn small ${open ? 'on' : ''}`} onClick={() => setOpen(!open)} aria-expanded={open} aria-haspopup="dialog">
        <Icon name="sliders" size={14} />
        Demo controls
      </button>
      {open && (
        <div className="demo-pop" role="dialog" aria-label="Demo controls">
          <div className="demo-note">These steer the <b>simulated camera feed</b> in this demo. A real camera would not need them.</div>

          <div className="demo-sec">
            <div className="lab-title">Scenario</div>
            <div className="demo-list">
              {PRESETS.map((p) => (
                <button key={p.v} type="button" className={`btn small ${preset === p.v ? 'primary' : ''}`} onClick={() => { setPreset(p.v); send({ preset: p.v }) }}>
                  {p.t}
                </button>
              ))}
            </div>
          </div>

          <div className="demo-sec">
            <div className="lab-title">Make something happen</div>
            <div className="demo-grid">
              {EVENTS.map((ev) => (
                <button key={ev.e} type="button" className="btn small" onClick={() => send({ event: ev.e }, ev.t)}>
                  {ev.t}
                </button>
              ))}
            </div>
            {flash && <div className="flash">Started: {flash}</div>}
          </div>

          <div className="demo-sec">
            <div className="demo-row">
              <span>Staffed tills open</span>
              <div className="step">
                <button type="button" aria-label="Close a till" disabled={!c || c.tills <= 1} onClick={() => c && send({ tills: c.tills - 1 })}>−</button>
                <output>{c?.tills ?? '–'}</output>
                <button type="button" aria-label="Open a till" disabled={!c} onClick={() => c && send({ tills: c.tills + 1 })}>+</button>
              </div>
            </div>
            <div className="demo-row">
              <span>Speed</span>
              <div className="seg" role="group" aria-label="Playback">
                <button type="button" disabled={!c} className={c?.paused ? 'on' : ''} onClick={() => c && send({ paused: !c.paused })}>{c?.paused ? 'Paused' : 'Pause'}</button>
                {[1, 2, 3, 5].map((s) => (
                  <button key={s} type="button" disabled={!c} className={c && !c.paused && c.speed === s ? 'on' : ''} onClick={() => send({ speed: s, paused: false })}>{s}x</button>
                ))}
              </div>
            </div>
            <div className="demo-row">
              <span>Camera link (simulated)</span>
              <div className="seg" role="group" aria-label="Link">
                <button type="button" disabled={!c} className={c?.link === '5g' ? 'on' : ''} onClick={() => send({ link: '5g' })}>5G</button>
                <button type="button" disabled={!c} className={c?.link === 'wifi' ? 'on' : ''} onClick={() => send({ link: 'wifi' })}>Wi-Fi</button>
              </div>
            </div>
            <div className="demo-row">
              <span className="muted small">Back to 12:00 with the same seed</span>
              <button type="button" className="btn small" onClick={() => { setPreset(null); send({ reset: true }, 'Back to the start') }}>Start over</button>
            </div>
          </div>
          {err && <div className="err">{err}</div>}
        </div>
      )}
    </div>
  )
}
