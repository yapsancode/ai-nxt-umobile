import { useState } from 'react'
import { dotColors } from './FloorPlan'
import { rgbOf } from './floor3d/shared'
import { useTheme, type Palette } from '../theme'

const KEY = 'flowline.legend.open'
const read = () => {
  try {
    return localStorage.getItem(KEY) !== '0'
  } catch {
    return true
  }
}

// Colours below are the ones the floor draws, taken from the theme palette.
const people = (p: Palette): { c: string; t: string; ring?: boolean }[] => {
  const d = dotColors(p)
  return [
    { c: d.shopper, t: 'Shopper' },
    { c: d.waiting, t: 'Waiting in line' },
    { c: d.passer, t: 'Walking past' },
    { c: p.staff3d, t: 'Staff' },
    { c: d.group, t: 'Tour group' },
    { c: 'transparent', t: 'Waiting in the walkway (blocking)', ring: true },
  ]
}

const tints = (p: Palette): { c: string; a: number; t: string }[] => [
  { c: p.blue, a: 0.3, t: 'Clear' },
  { c: p.amber, a: 0.3, t: 'Busy' },
  { c: p.red, a: 0.2, t: 'Crowded' },
  { c: p.red, a: 0.38, t: 'Blocked' },
]

const rgba = (hex: string, a: number) => `rgba(${parseInt(hex.slice(1, 3), 16)},${parseInt(hex.slice(3, 5), 16)},${parseInt(hex.slice(5, 7), 16)},${a})`

/** Compact, collapsible colour key overlaid on a floor view. Remembers open/closed. */
export function FloorLegend() {
  const { palette: P } = useTheme()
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
      {people(P).map((p) => (
        <div key={p.t} className="fl-row">
          <i className="fl-dot" style={{ background: p.c, border: p.ring ? `2px solid ${P.red}` : '1px solid var(--shadow)' }} />
          {p.t}
        </div>
      ))}
      <div className="fl-sub">Areas</div>
      <div className="fl-row"><i className="fl-sq" style={{ border: `1.5px dashed ${P.neutralDash}`, background: 'var(--blue-tint2)' }} />Walkway (blue outline)</div>
      <div className="fl-row"><i className="fl-sq" style={{ border: `1.5px dashed ${P.amber}`, background: `rgba(${rgbOf(P.amber)},0.25)` }} />Line area (amber)</div>
      <div className="fl-row fl-tints">
        <span className="fl-lbl">Walkway tint</span>
        {tints(P).map((t) => (
          <span key={t.t} className="fl-tint">
            <i className="fl-sq" style={{ background: `linear-gradient(${rgba(t.c, t.a)}, ${rgba(t.c, t.a)}), ${P.swatchBase}` }} />
            {t.t}
          </span>
        ))}
      </div>
      <div className="fl-row"><i className="fl-sq fl-hatch" />Line spilling into walkway</div>
    </div>
  )
}
