import { useEffect, useMemo, useRef, useState } from 'react'
import type { Frame } from '../api/types'
import { Pill } from './Widgets'
import { useLiveLink } from './team/useLiveLink'

const HOPS: { name: string; real: boolean }[] = [
  { name: 'Camera / sensor', real: false },
  { name: 'Edge box', real: false },
  { name: 'U Mobile 5G', real: false },
  { name: 'Flowline server', real: true },
  { name: 'Team phones', real: true },
]

/** Top-bar chip: '5G · N ms (simulated)'. Opens the data path (5 hops, each REAL or SIMULATED), live numbers and a plain 'Why 5G'. */
export function LinkChip({ frame }: { frame: Frame }) {
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement | null>(null)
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
  const wifi = frame.link.mode !== '5g'
  return (
    <div className="link-wrap" ref={box}>
      <Pill tone="neutral" title="The camera link is simulated in this demo. Click for the data path." className="link-pill">
        <button type="button" className="link-pill-btn" onClick={() => setOpen(!open)} aria-expanded={open} aria-haspopup="dialog">
          {wifi ? 'Crowded Wi-Fi' : '5G'} · {frame.link.latency_ms} ms (simulated)
        </button>
      </Pill>
      {open && <LinkPanel frame={frame} />}
    </div>
  )
}

export function LinkPanel({ frame }: { frame: Frame }) {
  const { ageS, ms } = useLiveLink(frame)
  // only measured while the panel is open; JSON byte length of the frame this browser last received
  const bytes = useMemo(() => new TextEncoder().encode(JSON.stringify(frame)).length, [frame])
  const l = frame.link
  return (
    <div className="link-pop" role="dialog" aria-label="5G link">
      <h4>Data path</h4>
      <ol className="hops">
        {HOPS.map((h, i) => (
          <li key={h.name}>
            <span>
              {i + 1}. {h.name}
            </span>
            <span className={`tag ${h.real ? 'real' : 'sim'}`}>{h.real ? 'REAL' : 'SIMULATED'}</span>
          </li>
        ))}
      </ol>
      <dl className="link-nums">
        <dt>Round trip, this browser to the server (median of 3)</dt>
        <dd className="mono">{ms === null ? 'measuring…' : `${Math.round(ms)} ms`}</dd>
        <dd><span className="tag real">REAL</span></dd>
        <dt>Last update from the server</dt>
        <dd className="mono">{ageS} s ago</dd>
        <dd><span className="tag real">REAL</span></dd>
        <dt>Size of the last frame</dt>
        <dd className="mono">{(bytes / 1024).toFixed(1)} KB</dd>
        <dd><span className="tag real">REAL</span></dd>
        <dt>Camera link latency</dt>
        <dd className="mono">{l.latency_ms} ms</dd>
        <dd><span className="tag sim">SIMULATED</span></dd>
        <dt>Camera link dropped</dt>
        <dd className="mono">{l.dropped_pct.toFixed(1)} %</dd>
        <dd><span className="tag sim">SIMULATED</span></dd>
        <dt>Camera frame age</dt>
        <dd className="mono">{l.frame_age_s.toFixed(1)} s</dd>
        <dd><span className="tag sim">SIMULATED</span></dd>
      </dl>
      <h4>Why 5G</h4>
      <p className="why5g">
        A mall&rsquo;s Wi-Fi is crowded when the mall is busy, which is exactly when Flowline matters; 5G goes around it. It is also the only option where there is no wired network, such as pop-ups and events. A U Mobile ULTRA5G Reserve plan gives best-effort priority, not a guarantee. If the link drops, Flowline marks the data stale instead of guessing.
      </p>
    </div>
  )
}
