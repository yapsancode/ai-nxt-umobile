import { useEffect, useState } from 'react'
import type { CheckoutKind, Space, SpaceCheck } from '../../api/types'
import type { CheckRow, Precheck } from './check'
import { selForMessage } from './check'
import { type Pt, type Rect, dist, polyBBox, r3, setBBox } from './geometry'
import { EIcon } from './icons'
import {
  FIXTURE_KINDS,
  FIXTURE_WORDS,
  ZONE_KINDS,
  ZONE_WORDS,
  type Sel,
  type Tool,
  addOpening,
  allLanes,
  laneKind,
  moveOpening,
  relabelLanes,
  removeOpening,
  resizePlan,
  selPoly,
  setSelPoly,
} from './model'

// ---------------------------------------------------------------------------------------------
// Toolbar
// ---------------------------------------------------------------------------------------------

const TOOLS: { id: Tool; label: string; group: string }[] = [
  { id: 'select', label: 'Select', group: '' },
  { id: 'wall', label: 'Wall', group: 'Build' },
  { id: 'door', label: 'Door', group: '' },
  { id: 'shelf', label: 'Shelf', group: '' },
  { id: 'counter', label: 'Counter', group: '' },
  { id: 'table', label: 'Table', group: '' },
  { id: 'barrier', label: 'Barrier', group: '' },
  { id: 'entry', label: 'Entrance area', group: 'Areas' },
  { id: 'passage', label: 'Walkway', group: '' },
  { id: 'queue', label: 'Queue area', group: '' },
  { id: 'checkout', label: 'Checkout', group: 'Pay' },
  { id: 'self_checkout', label: 'Self-checkout', group: '' },
]

export function Toolbar({ tool, onTool, doorLabel, onDoorLabel }: { tool: Tool; onTool: (t: Tool) => void; doorLabel: string; onDoorLabel: (l: string) => void }) {
  return (
    <nav className="fe-tools" aria-label="Drawing tools">
      {TOOLS.map((t) => (
        <div key={t.id} className="fe-tool-wrap">
          {t.group && <div className="fe-group mono">{t.group}</div>}
          <button type="button" className={`fe-tool ${tool === t.id ? 'on' : ''}`} onClick={() => onTool(t.id)} aria-pressed={tool === t.id} title={t.label}>
            <EIcon name={t.id} />
            <span>{t.label}</span>
          </button>
          {t.id === 'door' && tool === 'door' && (
            <div className="fe-seg" role="group" aria-label="Door is an">
              {['Entry', 'Exit'].map((l) => (
                <button key={l} type="button" className={doorLabel === l ? 'on' : ''} onClick={() => onDoorLabel(l)}>
                  {l}
                </button>
              ))}
            </div>
          )}
        </div>
      ))}
    </nav>
  )
}

// ---------------------------------------------------------------------------------------------
// Small inputs
// ---------------------------------------------------------------------------------------------

/** Number in metres: edit freely, applies on Enter or when you leave the field. */
export function NumField({ label, value, onCommit, min = -1000, max = 1000, step = 0.1, unit = 'm' }: { label: string; value: number; onCommit: (v: number) => void; min?: number; max?: number; step?: number; unit?: string }) {
  const [txt, setTxt] = useState(String(r3(value)))
  useEffect(() => setTxt(String(r3(value))), [value])
  const commit = () => {
    const n = Number(txt)
    if (!Number.isFinite(n) || txt.trim() === '') return setTxt(String(r3(value)))
    const v = Math.min(max, Math.max(min, n))
    setTxt(String(r3(v)))
    if (Math.abs(v - value) > 1e-9) onCommit(r3(v))
  }
  return (
    <label className="fe-num">
      <span>{label}</span>
      <input
        type="number"
        inputMode="decimal"
        value={txt}
        step={step}
        onChange={(e) => setTxt(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur()
          if (e.key === 'Escape') setTxt(String(r3(value)))
          e.stopPropagation()
        }}
      />
      <em>{unit}</em>
    </label>
  )
}

function TextField({ label, value, onCommit }: { label: string; value: string; onCommit: (v: string) => void }) {
  const [txt, setTxt] = useState(value)
  useEffect(() => setTxt(value), [value])
  return (
    <label className="fe-field">
      <span>{label}</span>
      <input
        type="text"
        value={txt}
        onChange={(e) => setTxt(e.target.value)}
        onBlur={() => txt !== value && onCommit(txt)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur()
          e.stopPropagation()
        }}
      />
    </label>
  )
}

// ---------------------------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------------------------

export interface PropsPanel {
  space: Space
  sel: Sel | null
  onChange: (next: Space, sel?: Sel | null) => void
  onDelete: () => void
  onDuplicate: () => void
}

export function Properties({ space, sel, onChange, onDelete, onDuplicate }: PropsPanel) {
  if (!sel) return <PlanProps space={space} onChange={onChange} />
  const idx = Number(sel.key)

  const head = (title: string, canCopy = true) => (
    <div className="fe-phead">
      <h3>{title}</h3>
      <div className="fe-pact">
        {canCopy && (
          <button type="button" className="fe-ib" title="Duplicate (Ctrl+D)" aria-label="Duplicate" onClick={onDuplicate}>
            <EIcon name="copy" size={17} />
          </button>
        )}
        <button type="button" className="fe-ib danger" title="Delete (Del)" aria-label="Delete" onClick={onDelete}>
          <EIcon name="trash" size={17} />
        </button>
      </div>
    </div>
  )

  const rectFields = (rect: Rect, apply: (r: Rect) => void) => (
    <div className="fe-grid2">
      <NumField label="x" value={rect.x} onCommit={(v) => apply({ ...rect, x: v })} />
      <NumField label="y" value={rect.y} onCommit={(v) => apply({ ...rect, y: v })} />
      <NumField label="width" value={rect.w} min={0.1} onCommit={(v) => apply({ ...rect, w: v })} />
      <NumField label="depth" value={rect.h} min={0.1} onCommit={(v) => apply({ ...rect, h: v })} />
    </div>
  )

  if (sel.kind === 'wall') {
    const w = space.walls[idx]
    if (!w) return null
    const set = (patch: Partial<typeof w>) => onChange({ ...space, walls: space.walls.map((x, i) => (i === idx ? { ...x, ...patch } : x)) }, sel)
    const len = dist(w.a, w.b)
    return (
      <div className="fe-props">
        {head('Wall')}
        <p className="fe-sub mono">Length {r3(len)} m</p>
        <div className="fe-grid2">
          <NumField label="from x" value={w.a[0]} onCommit={(v) => set({ a: [v, w.a[1]] })} />
          <NumField label="from y" value={w.a[1]} onCommit={(v) => set({ a: [w.a[0], v] })} />
          <NumField label="to x" value={w.b[0]} onCommit={(v) => set({ b: [v, w.b[1]] })} />
          <NumField label="to y" value={w.b[1]} onCommit={(v) => set({ b: [w.b[0], v] })} />
          <NumField label="thickness" value={w.thickness_m} min={0.05} max={2} onCommit={(v) => set({ thickness_m: v })} />
        </div>
      </div>
    )
  }

  if (sel.kind === 'opening') {
    const o = space.openings[idx]
    if (!o) return null
    const width = dist(o.a, o.b)
    const label = o.label ?? ''
    const preset = label === 'Entry' || label === 'Exit' ? label : 'other'
    const setLabel = (l: string) => onChange({ ...space, openings: space.openings.map((x, i) => (i === idx ? { ...x, label: l || undefined } : x)) }, sel)
    return (
      <div className="fe-props">
        {head(o.kind === 'door' ? 'Door' : 'Window', false)}
        <label className="fe-field">
          <span>Kind</span>
          <select
            value={o.kind}
            onChange={(e) => {
              const res = addOpening(removeOpening(space, idx), { ...o, kind: e.target.value as 'door' | 'window' })
              onChange(res.space, res.sel)
            }}
          >
            <option value="door">Door</option>
            <option value="window">Window</option>
          </select>
        </label>
        {o.kind === 'door' && (
          <>
            <label className="fe-field">
              <span>Door is the</span>
              <select value={preset} onChange={(e) => setLabel(e.target.value === 'other' ? 'Side door' : e.target.value)}>
                <option value="Entry">Entry</option>
                <option value="Exit">Exit</option>
                <option value="other">Other (name it)</option>
              </select>
            </label>
            {preset === 'other' && <TextField label="Name" value={label} onCommit={setLabel} />}
          </>
        )}
        <NumField label="width" value={width} min={0.4} max={6} onCommit={(v) => onChange(moveOpening(space, idx, [(o.a[0] + o.b[0]) / 2, (o.a[1] + o.b[1]) / 2], 0, v), sel)} />
        <p className="fe-sub">Drag the door along its wall to move it.</p>
      </div>
    )
  }

  if (sel.kind === 'fixture' || sel.kind === 'zone') {
    const poly = selPoly(space, sel)
    const item = sel.kind === 'fixture' ? space.fixtures.find((f) => f.id === sel.key) : space.zones.find((z) => z.id === sel.key)
    if (!poly || !item) return null
    const b = polyBBox(poly)
    const patch = (p: Record<string, unknown>) =>
      onChange(sel.kind === 'fixture' ? { ...space, fixtures: space.fixtures.map((f) => (f.id === sel.key ? { ...f, ...p } : f)) } : { ...space, zones: space.zones.map((z) => (z.id === sel.key ? { ...z, ...p } : z)) }, sel)
    return (
      <div className="fe-props">
        {head(sel.kind === 'fixture' ? 'Furniture' : 'Area')}
        <TextField label="Name" value={item.label} onCommit={(v) => patch({ label: v || item.label })} />
        <label className="fe-field">
          <span>Kind</span>
          {sel.kind === 'fixture' ? (
            <select value={item.kind} onChange={(e) => patch({ kind: e.target.value })}>
              {FIXTURE_KINDS.map((k) => (
                <option key={k} value={k}>
                  {FIXTURE_WORDS[k]}
                </option>
              ))}
            </select>
          ) : (
            <select value={item.kind} onChange={(e) => patch({ kind: e.target.value })}>
              {ZONE_KINDS.map((k) => (
                <option key={k} value={k}>
                  {ZONE_WORDS[k]}
                </option>
              ))}
            </select>
          )}
        </label>
        {rectFields(b, (r) => onChange(setSelPoly(space, sel, setBBox(poly, r)), sel))}
        {poly.length !== 4 && <p className="fe-sub">Drag the corner dots to reshape.</p>}
      </div>
    )
  }

  // lane
  const lane = allLanes(space).find((l) => l.id === sel.key)
  if (!lane) return null
  const patchLane = (p: Partial<typeof lane>) =>
    onChange(relabelLanes({ ...space, service_points: space.service_points.map((sp) => ({ ...sp, lanes: sp.lanes.map((l) => (l.id === lane.id ? { ...l, ...p } : l)) })) }), sel)
  const kind = laneKind(lane)
  return (
    <div className="fe-props">
      {head(kind === 'staffed' ? 'Checkout' : 'Self-checkout')}
      <TextField label="Name" value={lane.label ?? lane.id} onCommit={(v) => patchLane({ label: v || undefined })} />
      <label className="fe-field">
        <span>Kind</span>
        <select
          value={kind}
          onChange={(e) => {
            const k = e.target.value as CheckoutKind
            // default names follow the kind (Checkout 2 -> Self-checkout 1); custom names stay
            patchLane({ kind: k, label: /^(Checkout|Self-checkout) \d+$/.test(lane.label ?? '') ? undefined : lane.label })
          }}
        >
          <option value="staffed">Staffed checkout</option>
          <option value="self_checkout">Self-checkout</option>
        </select>
      </label>
      <div className="fe-grid2">
        <NumField label="x" value={lane.pos[0]} onCommit={(v) => patchLane({ pos: [v, lane.pos[1]] as Pt })} />
        <NumField label="y" value={lane.pos[1]} onCommit={(v) => patchLane({ pos: [lane.pos[0], v] as Pt })} />
      </div>
      <p className="fe-sub">The point is where the customer stands to pay.</p>
    </div>
  )
}

function PlanProps({ space, onChange }: { space: Space; onChange: (next: Space) => void }) {
  const lanes = allLanes(space)
  return (
    <div className="fe-props">
      <div className="fe-phead">
        <h3>Floor plan</h3>
      </div>
      <div className="fe-grid2">
        <NumField label="width" value={space.width_m} min={4} max={200} onCommit={(v) => onChange(resizePlan(space, v, space.depth_m))} />
        <NumField label="depth" value={space.depth_m} min={4} max={200} onCommit={(v) => onChange(resizePlan(space, space.width_m, v))} />
      </div>
      <label className="fe-check">
        <input type="checkbox" checked={space.assumed_dimensions} onChange={(e) => onChange({ ...space, assumed_dimensions: e.target.checked })} />
        <span>Sizes are estimates (shown as “assumed”)</span>
      </label>
      <p className="fe-sub mono">
        {space.walls.length} walls · {space.openings.length} doors/windows · {space.fixtures.length} furniture · {space.zones.length} areas · {lanes.length} checkouts
      </p>
      <p className="fe-sub">Pick a tool on the left, or tap something on the plan to edit it. Changing the size moves the outer walls with it.</p>
    </div>
  )
}

// ---------------------------------------------------------------------------------------------
// Checklist
// ---------------------------------------------------------------------------------------------

export type ServerCheck = { state: 'idle' | 'checking' } | { state: 'ok'; res: SpaceCheck } | { state: 'unavailable' } | { state: 'error'; message: string }

export function Checklist({ space, pre, server, onSelect }: { space: Space; pre: Precheck; server: ServerCheck; onSelect: (s: Sel | null) => void }) {
  const serverErrors = server.state === 'ok' ? server.res.errors : []
  const serverWarnings = server.state === 'ok' ? server.res.warnings : []
  const row = (r: CheckRow) => (
    <li key={r.id}>
      <button type="button" className={`fe-row ${r.ok ? 'ok' : 'bad'}`} disabled={!r.sel} onClick={() => r.sel && onSelect(r.sel)}>
        <b aria-hidden="true">{r.ok ? '✓' : '✗'}</b>
        <span>{r.text}</span>
      </button>
    </li>
  )
  const msg = (t: string, kind: 'bad' | 'warn', i: number) => {
    const sel = selForMessage(space, t)
    return (
      <li key={`${kind}${i}`}>
        <button type="button" className={`fe-row ${kind}`} disabled={!sel} onClick={() => sel && onSelect(sel)}>
          <b aria-hidden="true">{kind === 'bad' ? '✗' : '!'}</b>
          <span>{t}</span>
        </button>
      </li>
    )
  }
  const dupe = (t: string) => pre.rows.some((r) => !r.ok && r.text === t)
  return (
    <div className="fe-check-panel">
      <div className="fe-phead">
        <h3>Check</h3>
        <span className="fe-status mono">
          {server.state === 'checking' && 'checking…'}
          {server.state === 'ok' && (server.res.ok ? `ready · ${server.res.lines} line${server.res.lines === 1 ? '' : 's'}` : 'needs fixes')}
          {server.state === 'idle' && ''}
        </span>
      </div>
      <ul className="fe-rows">
        {pre.rows.map(row)}
        {serverErrors.filter((t) => !dupe(t)).map((t, i) => msg(t, 'bad', i))}
        {/* the server's warnings are authoritative; the on-device ones only fill in when it can't check */}
        {(server.state === 'ok' ? serverWarnings : pre.warnings.map((w) => w.text))
          .filter((t, i, a) => a.indexOf(t) === i)
          .map((t, i) => msg(t, 'warn', i))}
      </ul>
      {server.state === 'unavailable' && <p className="fe-sub">Check unavailable · server update needed. The list above is a basic check on this device.</p>}
      {server.state === 'error' && <p className="fe-sub bad">Server check failed: {server.message}</p>}
    </div>
  )
}

