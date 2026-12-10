import { useEffect, useState, type ReactNode } from 'react'
import { isSelfService, type LineMode, type PlanEventKind } from '../api/types'
import { hasBarriers, lineHint, lineWord } from '../barriers'
import { useApp } from '../util'
import { venueText, venueWords } from '../venueWords'
import { AT_CHOICES, EVENT_AT_CHOICES, EVENT_HINT, EVENT_WORD, effectiveCheckout, type PanelEdits, type PanelStart } from './panelState'

const EVENT_ORDER: PlanEventKind[] = ['tour_group', 'lunch_rush', 'cashier_break', 'group_in_walkway']
const LINES: LineMode[] = ['normal', 'folded', 'into_aisle', 'shared']


/** Your own look-ahead, 5 to 30 minutes (what the simulator runs). Applied on Enter or when you leave the box. */
function MinutesBox({ value, onChange }: { value: number; onChange: (m: number) => void }) {
  const [text, setText] = useState(String(value))
  useEffect(() => setText(String(value)), [value])
  const commit = () => {
    const n = Math.round(Number(text))
    if (!Number.isFinite(n) || text.trim() === '') return setText(String(value))
    const m = Math.min(30, Math.max(5, n))
    setText(String(m))
    if (m !== value) onChange(m)
  }
  return (
    <label className="cp-mins" title="Type your own number of minutes, 5 to 30">
      <input
        className="cp-num"
        type="number"
        inputMode="numeric"
        min={5}
        max={30}
        step={1}
        value={text}
        aria-label="Show the next: minutes, 5 to 30"
        onFocus={(e) => e.target.select()}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === 'Enter' && commit()}
      />
      min
    </label>
  )
}

/** The most a typed number may be (people a minute); the simulator accepts up to this. */
const TYPED_MAX = 500

function Slider({ id, label, unit, value, now, min, max, onChange, showNow }: { id: string; label: string; unit: string; value: number; now: number; min: number; max: number; onChange: (v: number) => void; showNow: boolean }) {
  return (
    <div className="cp-slider">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        type="range"
        min={min}
        max={max}
        step={1}
        value={value}
        style={{ ['--pct' as string]: `${Math.min(100, ((value - min) / (max - min)) * 100)}%` }}
        onChange={(e) => onChange(Number(e.target.value))}
        aria-valuetext={`${value} ${unit}`}
      />
      <output>
        {/* the slider covers the usual range; type a number to go beyond it */}
        <input
          className="cp-num"
          type="number"
          inputMode="numeric"
          min={min}
          max={TYPED_MAX}
          step={1}
          value={value}
          aria-label={`${label}, ${unit}: type a number`}
          title={`Slide up to ${max}, or type any number up to ${TYPED_MAX}`}
          onFocus={(e) => e.target.select()}
          onChange={(e) => {
            const n = Math.round(Number(e.target.value))
            if (Number.isFinite(n)) onChange(Math.min(TYPED_MAX, Math.max(min, n)))
          }}
        />{' '}
        {unit}
        {showNow && <span className="cp-now">now {now}</span>}
      </output>
    </div>
  )
}

function AtSelect({ value, onChange, label, choices = AT_CHOICES }: { value: number; onChange: (v: number) => void; label: string; choices?: { v: number; t: string }[] }) {
  return (
    <select className="cp-at" aria-label={label} value={value} onChange={(e) => onChange(Number(e.target.value))}>
      {choices.map((c) => (
        <option key={c.v} value={c.v}>
          {c.t}
        </option>
      ))}
    </select>
  )
}

export interface ControlPanelProps {
  /** 'live' applies every change at once (no "at" choosers); 'plan' collects changes for a simulated run. */
  mode: 'plan' | 'live'
  start: PanelStart
  edits: PanelEdits
  onCustomers: (n: number) => void
  onPassers: (n: number) => void
  onCheckout: (id: string, patch: { open?: boolean; service_s?: number }) => void
  onCheckoutAt?: (id: string, at_s: number) => void
  onLine: (m: LineMode) => void
  /** Hover/focus a Line option: draw its path on the floor (null = stop). */
  onPreview?: (m: LineMode | null) => void
  onLineAt?: (at_s: number) => void
  /** plan: add/remove an event; live: start it now */
  onEvent: (k: PlanEventKind) => void
  onEventAt?: (k: PlanEventKind, at_s: number) => void
  /** Show the next N min (plan mode only) */
  minutes?: number
  onMinutes?: (m: number) => void
  /** the Starting point block (plan mode) */
  header?: ReactNode
  /** plan: a named behaviour bundle from the engine (weekday_lunch ...). */
  behaviourPreset?: string | null
  onBehaviourPreset?: (v: string | null) => void
  /** Events that exist in this mode (live has no "lunch rush" button of its own) */
  events?: PlanEventKind[]
  flash?: string | null
}

/** Behaviour bundles come from `sim::engine::behaviour::behaviour_presets()`; keep the ids in step. */
const BEHAVIOUR_PRESETS: { id: string; label: string; hint: string }[] = [
  { id: '', label: 'Normal day', hint: 'Today’s behaviour: no groups, no express lane, steady arrivals' },
  { id: 'weekday_lunch', label: 'Weekday lunch', hint: 'Quick baskets, a sharp 12:30 peak, people in a hurry' },
  { id: 'family_weekend', label: 'Family weekend', hint: 'Groups arrive together, fuller baskets, slower walking' },
  { id: 'elderly_morning', label: 'Quiet morning', hint: 'Fewer people, slower walking, more time at the counter' },
  { id: 'event_burst', label: 'Event burst', hint: 'A short, heavy rush when the doors open' },
]

/** One control panel for both uses: the Simulate page (plan a change, look at the next minutes) and the
 * Demo feed on Live (steer the simulated camera feed). Same sections, same words. */
export function ControlPanel(p: ControlPanelProps) {
  const { mode, start, edits } = p
  const plan = mode === 'plan'
  const customers = edits.customers ?? start.customers
  const passers = edits.passers ?? start.passers
  const rows = start.checkouts.map((c) => effectiveCheckout(edits, c))
  const line = edits.line ?? start.line
  const lineChanged = line !== start.line
  const events = p.events ?? EVENT_ORDER
  const staffedAll = start.checkouts.length
  const space = useApp().space
  const barriers = hasBarriers(space)
  const vw = venueWords(space)
  // a shared line needs posts: hide it when the floor has none (unless it is somehow already on)
  const showShared = (barriers && staffedAll >= 3) || line === 'shared' || start.line === 'shared'

  return (
    <div className="cp">
      {p.header}

      <section className="cp-sec">
        <h4>Customers</h4>
        <Slider id={`cp-${mode}-cust`} label={vw.lane === 'checkout' ? 'Customers to checkout' : `Customers to ${vw.lanes}`} unit="/min" value={customers} now={start.customers} min={0} max={30} onChange={p.onCustomers} showNow={plan} />
        <Slider id={`cp-${mode}-pass`} label="People walking past" unit="/min" value={passers} now={start.passers} min={0} max={40} onChange={p.onPassers} showNow={plan} />
        {plan && p.onBehaviourPreset && (
          <label className="cp-preset">
            <span>How people behave</span>
            <select value={p.behaviourPreset ?? ''} onChange={(e) => p.onBehaviourPreset?.(e.target.value || null)} title={BEHAVIOUR_PRESETS.find((b) => b.id === (p.behaviourPreset ?? ''))?.hint}>
              {BEHAVIOUR_PRESETS.map((b) => (
                <option key={b.id} value={b.id}>
                  {b.label}
                </option>
              ))}
            </select>
            <small className="muted">{BEHAVIOUR_PRESETS.find((b) => b.id === (p.behaviourPreset ?? ''))?.hint}</small>
          </label>
        )}
        <div className="cp-events" role="group" aria-label={plan ? 'Things that happen' : 'Make something happen now'}>
          {events.map((k) => {
            const ev = edits.events.find((e) => e.kind === k)
            return (
              <div key={k} className={`cp-ev ${ev ? 'on' : ''}`}>
                <button type="button" onClick={() => p.onEvent(k)} aria-pressed={plan ? !!ev : undefined} title={venueText(EVENT_HINT[k], vw)}>
                  {EVENT_WORD[k]}
                </button>
                {plan && ev && <AtSelect value={ev.at_s} label={`${EVENT_WORD[k]}: when`} choices={EVENT_AT_CHOICES} onChange={(v) => p.onEventAt?.(k, v)} />}
              </div>
            )
          })}
        </div>
        {p.flash && <div className="cp-flash">{p.flash}</div>}
      </section>

      <section className="cp-sec">
        <h4>
          {vw.Lanes} <span className="h4-sub">{plan ? 'open or close · seconds per customer' : 'open or close now · seconds per customer'}</span>
        </h4>
        <div className="cp-list" role="list">
          {rows.length === 0 && <div className="muted small">Waiting for the {vw.lanes}…</div>}
          {rows.map((c) => {
            const self = isSelfService(c.kind)
            return (
              <div key={c.id} role="listitem" className={`cp-row ${c.open ? '' : 'off'}`}>
                <span className="cp-name" title={c.label}>
                  {c.label}
                </span>
                {self ? (
                  <span className="cp-always">always open</span>
                ) : (
                  <button type="button" role="switch" aria-checked={c.open} aria-label={`${c.label}: ${c.open ? 'open' : 'closed'}`} className={`cp-sw ${c.open ? 'on' : ''}`} onClick={() => p.onCheckout(c.id, { open: !c.open })}>
                    {c.open ? 'Open' : 'Closed'}
                  </button>
                )}
                <span className="step cp-step">
                  <button type="button" aria-label={`${c.label}: fewer seconds per customer`} disabled={c.service_s <= 5} onClick={() => p.onCheckout(c.id, { service_s: Math.max(5, c.service_s - 5) })}>
                    −
                  </button>
                  <output title="Seconds per customer">{Math.round(c.service_s)} s</output>
                  <button type="button" aria-label={`${c.label}: more seconds per customer`} disabled={c.service_s >= 60} onClick={() => p.onCheckout(c.id, { service_s: Math.min(60, c.service_s + 5) })}>
                    +
                  </button>
                </span>
                {plan && c.changed ? <AtSelect value={c.at_s} label={`${c.label}: when`} onChange={(v) => p.onCheckoutAt?.(c.id, v)} /> : <span />}
              </div>
            )
          })}
        </div>
      </section>

      <section className="cp-sec">
        <h4>Line</h4>
        <div className="cp-line">
          <div className="seg fill" role="group" aria-label="Line layout">
            {LINES.filter((m) => m !== 'shared' || showShared).map((m) => (
              <button key={m} type="button" className={line === m ? 'on' : ''} onClick={() => p.onLine(m)} onMouseEnter={() => p.onPreview?.(m)} onFocus={() => p.onPreview?.(m)} onMouseLeave={() => p.onPreview?.(null)} onBlur={() => p.onPreview?.(null)} title={lineHint(m, barriers, vw.lane)}>
                {lineWord(m, barriers)}
              </button>
            ))}
          </div>
          {plan && lineChanged && <AtSelect value={edits.lineAt} label="Line change: when" onChange={(v) => p.onLineAt?.(v)} />}
        </div>
        {plan && edits.lineHold != null && (
          <div className="cp-limit" role="status" title="A customer who sees a longer line than this does not join and is asked to come back later">
            <span>Line held at</span>
            <b>about {edits.lineHold} people</b>
            <small className="muted">From the AI's plan: enforced in the After run. People who see a longer line are asked to come back.</small>
          </div>
        )}
        {plan && edits.cutoffUntil != null && (
          <div className="cp-limit" role="status" title="Nobody joins the line until it is down to this size, then it opens again">
            <span>Line closed until</span>
            <b>the line is down to about {edits.cutoffUntil}</b>
            <small className="muted">From the AI's plan: shown in Simulate only. The After run turns people away until then.</small>
          </div>
        )}
        {plan && edits.lineLimit != null && edits.lineHold == null && (
          <div className="cp-limit" role="status" title="How many people fit in one line before it reaches the walkway">
            <span>Line limit</span>
            <b>about {edits.lineLimit} people per line</b>
            <small className="muted">From the AI's plan: advice for the floor team. The simulation does not enforce it.</small>
          </div>
        )}
      </section>

      {plan && p.minutes !== undefined && (
        <section className="cp-sec">
          <div className="cp-next">
            <span className="fl">Show the next</span>
            <div className="seg fill" role="group" aria-label="Show the next">
              {[10, 15, 20].map((m) => (
                <button key={m} type="button" className={p.minutes === m ? 'on' : ''} onClick={() => p.onMinutes?.(m)}>
                  {m} min
                </button>
              ))}
            </div>
            <MinutesBox value={p.minutes} onChange={(m) => p.onMinutes?.(m)} />
          </div>
        </section>
      )}
    </div>
  )
}
