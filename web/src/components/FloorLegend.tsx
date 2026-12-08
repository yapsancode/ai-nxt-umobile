import { useState } from 'react'
import { DOT_COLOR } from './FloorPlan'

const KEY = 'flowline.legend.open'
const read = () => {
  try {
    return localStorage.getItem(KEY) !== '0'
  } catch {
    return true
  }
}

// Colours below are the ones the floor draws: people from DOT_COLOR (staff is darkened in 3D), zone outlines and tints from floor3d/shared.ts.
const PEOPLE: { c: string; t: string; ring?: boolean }[] = [
  { c: DOT_COLOR.shopper, t: 'Shopper' },
  { c: DOT_COLOR.waiting, t: 'Waiting in line' },
  { c: DOT_COLOR.passer, t: 'Walking past' },
  { c: '#4F4F4B', t: 'Staff' },
  { c: DOT_COLOR.group, t: 'Tour group' },
  { c: 'transparent', t: 'Waiting in the walkway (blocking)', ring: true },
]

const TINTS: { c: string; a: number; t: string }[] = [
  { c: '#0000F2', a: 0.3, t: 'Clear' },
  { c: '#EDB045', a: 0.3, t: 'Busy' },
  { c: '#FF6B5E', a: 0.2, t: 'Crowded' },
  { c: '#FF6B5E', a: 0.38, t: 'Blocked' },
]

const rgba = (hex: string, a: number) => `rgba(${parseInt(hex.slice(1, 3), 16)},${parseInt(hex.slice(3, 5), 16)},${parseInt(hex.slice(5, 7), 16)},${a})`

/** Compact, collapsible colour key overlaid on a floor view. Remembers open/closed. */
export function FloorLegend() {
  const [open, setOpen] = useState(read)
  const set = (v: boolean) => {
    setOpen(v)
    try {
      localStorage.setItem(KEY, v ? '1' : '0')
    } catch {
      /* private mode */
    }
  }
  if (!open) {
    return (
      <button type="button" className="legend-chip" onClick={() => set(true)} aria-expanded={false}>
        Legend
      </button>
    )
  }
  return (
    <div className="flegend" role="group" aria-label="Legend">
      <button type="button" className="fl-head" onClick={() => set(false)} aria-expanded={true} title="Collapse legend">
        <span>Legend</span>
        <span aria-hidden="true">–</span>
      </button>
      <div className="fl-sub">People</div>
      {PEOPLE.map((p) => (
        <div key={p.t} className="fl-row">
          <i className="fl-dot" style={{ background: p.c, border: p.ring ? '2px solid #FF6B5E' : '1px solid rgba(0,0,0,0.35)' }} />
          {p.t}
        </div>
      ))}
      <div className="fl-sub">Areas</div>
      <div className="fl-row"><i className="fl-sq" style={{ border: '1.5px dashed #5B78FF', background: 'rgba(0,0,242,0.15)' }} />Walkway (blue outline)</div>
      <div className="fl-row"><i className="fl-sq" style={{ border: '1.5px dashed #EDB045', background: 'rgba(237,176,69,0.25)' }} />Line area (amber)</div>
      <div className="fl-row fl-tints">
        <span className="fl-lbl">Walkway tint</span>
        {TINTS.map((t) => (
          <span key={t.t} className="fl-tint">
            <i className="fl-sq" style={{ background: `linear-gradient(${rgba(t.c, t.a)}, ${rgba(t.c, t.a)}), #A3A39D` }} />
            {t.t}
          </span>
        ))}
      </div>
      <div className="fl-row"><i className="fl-sq fl-hatch" />Line spilling into walkway</div>
    </div>
  )
}
