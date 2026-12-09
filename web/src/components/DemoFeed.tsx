import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type ScenarioPatch } from '../api/client'
import type { LineMode, PlanEventKind, Preset, ScenarioControls, ScenarioEvent } from '../api/types'
import { useApp } from '../util'
import { venueText, venueWords } from '../venueWords'
import { ControlPanel } from './ControlPanel'
import { Icon } from './Icon'
import { EVENT_WORD, NO_EDITS, checkoutRows, legacyLine, lineOf, liveCheckoutPatch, type PanelStart } from './panelState'

const PRESETS: { v: Preset; t: string }[] = [
  { v: 'observe', t: 'Normal day' },
  { v: 'spot', t: 'Line starts to grow' },
  { v: 'respond', t: 'Busy, then another checkout' },
]

const LIVE_EVENT: Record<Exclude<PlanEventKind, 'lunch_rush'>, ScenarioEvent> = {
  tour_group: 'rush',
  cashier_break: 'staff_break',
  group_in_walkway: 'stationary_group',
}

/** Top-bar button and popover that steer the simulated camera feed (the demo's stand-in for a real camera).
 * The same panel as Simulate, applied to the live floor straight away, plus a few demo-only controls. */
export function DemoFeed() {
  const { frame, space } = useApp()
  const vw = venueWords(space)
  const [open, setOpen] = useState(false)
  const [c, setC] = useState<ScenarioControls | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [flash, setFlash] = useState<string | null>(null)
  const [preset, setPreset] = useState<Preset | null>(null)
  // slider values while the finger is down, before the server has them
  const [pend, setPend] = useState<{ customers?: number; passers?: number }>({})
  const box = useRef<HTMLDivElement | null>(null)
  const timers = useRef<Record<string, number>>({})

  const load = useCallback(() => {
    api.scenario().then((v) => { setC(v); setErr(null) }).catch((e: Error) => setErr(e.message))
  }, [])

  useEffect(() => {
    if (!open) return
    load()
    const id = window.setInterval(load, 2500)
    return () => window.clearInterval(id)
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
      .catch((e: Error) => { setErr(e.message); load() })
  }

  /** Slider: show the value at once, send it ~250 ms after the last move. */
  const slide = (key: 'customers' | 'passers', n: number) => {
    setPend((p) => ({ ...p, [key]: n }))
    window.clearTimeout(timers.current[key])
    timers.current[key] = window.setTimeout(() => {
      send(key === 'customers' ? { checkout_per_min: n } : { passers_per_min: n })
      setPend((p) => {
        const q = { ...p }
        delete q[key]
        return q
      })
    }, 250)
  }

  const rows = checkoutRows(c, frame, vw)
  const start: PanelStart = {
    clock: (frame?.clock ?? '').slice(0, 5),
    customers: pend.customers ?? Math.round(c?.checkout_per_min ?? 6),
    passers: pend.passers ?? Math.round(c?.passers_per_min ?? 12),
    checkouts: rows,
    line: lineOf(c),
  }
  // "now" is the value itself in the live feed
  const events = Object.keys(EVENT_WORD) as PlanEventKind[]

  const setLine = (m: LineMode) => {
    if (!c) return
    send({ line: m, ...(c.checkouts ? {} : legacyLine(m)) })
  }
  const fire = (k: PlanEventKind) => {
    if (k === 'lunch_rush') send({ checkout_per_min: Math.min(30, Math.round((c?.checkout_per_min ?? 6) * 2)) }, 'Lunch rush: customers per minute doubled')
    else send({ event: LIVE_EVENT[k] }, EVENT_WORD[k])
  }

  return (
    <div className="demo" ref={box}>
      <button type="button" className={`btn small ${open ? 'on' : ''}`} onClick={() => setOpen(!open)} aria-expanded={open} aria-haspopup="dialog" title="Steer the simulated camera feed">
        <Icon name="sliders" size={14} />
        <span className="btn-txt">Demo feed</span>
      </button>
      {open && (
        <div className="demo-pop" role="dialog" aria-label="Demo feed">
          <div className="demo-note">
            These steer the <b>simulated camera feed</b> in this demo, live. A real camera would not need them.
          </div>
          {c ? (
            <ControlPanel
              mode="live"
              start={start}
              edits={NO_EDITS}
              events={events}
              flash={flash ? `Started: ${flash}` : null}
              onCustomers={(n) => slide('customers', n)}
              onPassers={(n) => slide('passers', n)}
              onCheckout={(id, patch) => send(liveCheckoutPatch(c, rows, id, patch))}
              onLine={setLine}
              onEvent={fire}
            />
          ) : (
            <div className="muted small">{err ?? 'Loading…'}</div>
          )}

          <div className="cp-sec demo-only">
            <h4>Demo only</h4>
            <div className="demo-presets">
              {PRESETS.map((p) => (
                <button key={p.v} type="button" className={`chipbtn ${preset === p.v ? 'on' : ''}`} onClick={() => { setPreset(p.v); send({ preset: p.v }) }}>
                  {venueText(p.t, vw)}
                </button>
              ))}
            </div>
            <div className="demo-row">
              <span>Speed</span>
              <div className="seg" role="group" aria-label="Playback">
                <button type="button" disabled={!c} className={c?.paused ? 'on' : ''} onClick={() => c && send({ paused: !c.paused })}>{c?.paused ? 'Paused' : 'Pause'}</button>
                {[1, 2, 5].map((s) => (
                  <button key={s} type="button" disabled={!c} className={c && !c.paused && c.speed === s ? 'on' : ''} onClick={() => send({ speed: s, paused: false })}>{s}×</button>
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
              <button type="button" className="btn small" onClick={() => send({ event: 'camera_drop' }, 'Camera drops out')}>Camera drops out</button>
              <button type="button" className="btn small" title="Back to 12:00 with the same seed" onClick={() => { setPreset(null); send({ reset: true }, 'Back to the start') }}>Start over</button>
            </div>
          </div>
          {err && <div className="err">{err}</div>}
        </div>
      )}
    </div>
  )
}
