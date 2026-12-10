import { useState } from 'react'
import { dotColors } from './FloorPlan'
import { rgbOf } from './floor3d/shared'
import { useTheme, type Palette } from '../theme'
import { setNetOn, useNetOn, type NetScope } from './network/netStore'
import { setLabelsOn, useLabelsOn } from './labelStore'
import { MODE_WORD, useBarrier } from './barrierStore'

const KEY = 'flowline.legend.open'
const read = () => {
  try {
    return localStorage.getItem(KEY) === '1'
  } catch {
    return false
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
    { c: 'transparent', t: 'Waiting in walkway', ring: true },
  ]
}

const tints = (p: Palette): { c: string; a: number; t: string }[] => [
  { c: p.blue, a: 0.3, t: 'Clear' },
  { c: p.amber, a: 0.3, t: 'Busy' },
  { c: p.red, a: 0.2, t: 'Crowded' },
  { c: p.red, a: 0.38, t: 'Blocked' },
]

const rgba = (hex: string, a: number) => `rgba(${parseInt(hex.slice(1, 3), 16)},${parseInt(hex.slice(3, 5), 16)},${parseInt(hex.slice(5, 7), 16)},${a})`

/** Collapsible colour key. Lives in the bar under a floor view (`.stage-foot`), never over the floor.
 * Closed (default): a small "Key" chip. Open: a compact key in the same bar; the floor shrinks to make room. */
export function FloorLegend({ netScope }: { netScope?: NetScope }) {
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
  const net = useNetOn(netScope ?? 'live')
  const netBtn = netScope && (
    <button type="button" className={`fkey net-toggle ${net ? 'on' : ''}`} onClick={() => setNetOn(netScope, !net)} aria-pressed={net} title="Show the cameras, edge box, 5G router, staff phones and the links between them">
      <i className="fk-ico" aria-hidden="true" />
      Network
    </button>
  )
  const labels = useLabelsOn()
  const lblBtn = (
    <button type="button" className={`fkey net-toggle ${labels ? 'on' : ''}`} onClick={() => setLabelsOn(!labels)} aria-pressed={labels} title={labels ? 'Hide the labels on the floor' : 'Show the labels on the floor'}>
      <i className="fk-ico" aria-hidden="true" />
      Labels
    </button>
  )
  // The toggles keep their place; opening the key adds a row under them, it never moves them.
  // the line barrier, when it is switched on: a small status chip that leads to its card on the Team page
  const bar = useBarrier(netScope === 'live')
  const barChip = netScope === 'live' && bar && bar.mode !== 'off' && (
    <a className={`fkey bar-chip ${bar.state}`} href="#/team" title="Open the Customer check-in card on the Team page">
      <i aria-hidden="true" />
      Barrier: {MODE_WORD[bar.mode]} · {bar.state}
    </a>
  )
  const keyBtn = (
    <button type="button" className={`fkey closed ${open ? 'on' : ''}`} onClick={() => set(!open)} aria-expanded={open} title={open ? 'Hide the key' : 'Show what the colours and dots mean'}>
      <i className="fk-ico" aria-hidden="true" />
      Key
    </button>
  )
  if (!open) {
    return (
      <>
        {keyBtn}
        {netBtn}
        {lblBtn}
        {barChip}
      </>
    )
  }
  return (
    <>
    {keyBtn}
    {netBtn}
    {lblBtn}
    {barChip}
    <div className="fkey open" role="group" aria-label="Key">
      <div className="fk-rows">
        <div className="fk-row">
          <span className="fk-lbl">People</span>
          {people(P).map((p) => (
            <span key={p.t} className="fk-item">
              <i className="fl-dot" style={{ background: p.c, border: p.ring ? `2px solid ${P.red}` : '1px solid var(--shadow)' }} />
              {p.t}
            </span>
          ))}
        </div>
        <div className="fk-row">
          <span className="fk-lbl">Areas</span>
          <span className="fk-item"><i className="fl-sq" style={{ border: `1.5px dashed ${P.neutralDash}`, background: 'var(--blue-tint2)' }} />Walkway</span>
          <span className="fk-item"><i className="fl-sq" style={{ border: `1.5px dashed ${P.amber}`, background: `rgba(${rgbOf(P.amber)},0.25)` }} />Line area</span>
          <span className="fk-item"><i className="fl-sq fl-hatch" />Line spilling into walkway</span>
        </div>
        <div className="fk-row">
          <span className="fk-lbl">Walkway</span>
          {tints(P).map((t) => (
            <span key={t.t} className="fk-item">
              <i className="fl-sq" style={{ background: `linear-gradient(${rgba(t.c, t.a)}, ${rgba(t.c, t.a)}), ${P.swatchBase}` }} />
              {t.t}
            </span>
          ))}
        </div>
      </div>
    </div>
    </>
  )
}
