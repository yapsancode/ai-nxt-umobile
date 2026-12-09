import { useRef, useState } from 'react'
import type { SiteInfo } from '../../api/types'
import { EIcon } from './icons'

export interface StartProps {
  sites: SiteInfo[] | null
  sitesError: string
  loading: string
  onBlank: (name: string, w: number, d: number) => void
  /** copy = start from this plan as a new one; otherwise edit it in place (custom plans only) */
  onSite: (site: SiteInfo, copy: boolean) => void
  onImport: (file: File) => void
}

const sizeWords = (s: SiteInfo) => `${s.width_m} × ${s.depth_m} m`
const checkoutWords = (s: SiteInfo) => {
  const n = s.tills + s.self_checkouts
  return `${n} checkout${n === 1 ? '' : 's'}`
}

export function StartScreen({ sites, sitesError, loading, onBlank, onSite, onImport }: StartProps) {
  const [name, setName] = useState('My shop')
  const [w, setW] = useState('12')
  const [d, setD] = useState('8')
  const file = useRef<HTMLInputElement>(null)
  const wn = Number(w)
  const dn = Number(d)
  const sizeOk = Number.isFinite(wn) && Number.isFinite(dn) && wn >= 4 && wn <= 200 && dn >= 4 && dn <= 200

  return (
    <div className="fe-start">
      <section className="card fe-start-blank">
        <h2>Draw a new floor plan</h2>
        <p className="muted">Start with an empty room. Add walls, doors, shelves, a walkway, a queue area and checkouts.</p>
        <label className="fe-field">
          <span>Name</span>
          <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        <div className="fe-grid2">
          <label className="fe-num">
            <span>width</span>
            <input type="number" inputMode="decimal" min={4} max={200} step={0.5} value={w} onChange={(e) => setW(e.target.value)} />
            <em>m</em>
          </label>
          <label className="fe-num">
            <span>depth</span>
            <input type="number" inputMode="decimal" min={4} max={200} step={0.5} value={d} onChange={(e) => setD(e.target.value)} />
            <em>m</em>
          </label>
        </div>
        {!sizeOk && <p className="fe-sub bad">Each side must be between 4 and 200 m.</p>}
        <div className="fe-start-actions">
          <button type="button" className="btn primary" disabled={!sizeOk || !name.trim()} onClick={() => onBlank(name.trim(), wn, dn)}>
            Start blank
          </button>
          <button type="button" className="btn" onClick={() => file.current?.click()}>
            <EIcon name="upload" size={16} /> Import JSON
          </button>
          <input
            ref={file}
            type="file"
            accept="application/json,.json"
            hidden
            onChange={(e) => {
              const f = e.target.files?.[0]
              e.target.value = ''
              if (f) onImport(f)
            }}
          />
        </div>
      </section>

      <section className="card fe-start-tpl">
        <h2>Or start from a floor plan</h2>
        <p className="muted">A template opens as a copy, so the original stays as it is.</p>
        {loading && <p className="fe-sub mono">{loading}</p>}
        {sitesError && <p className="fe-sub bad">Could not load floor plans: {sitesError}</p>}
        {!sites && !sitesError && <p className="fe-sub mono">Loading…</p>}
        <ul className="fe-tpl">
          {sites?.map((s) => (
            <li key={s.id} className="fe-tpl-row">
              <div>
                <b>{s.name}</b>
                <span className="mono">
                  {checkoutWords(s)} · {sizeWords(s)} · {s.custom ? 'yours' : 'built-in'}
                  {s.active ? ' · live now' : ''}
                </span>
              </div>
              <div className="fe-tpl-act">
                {s.custom && (
                  <button type="button" className="btn small" disabled={!!loading} onClick={() => onSite(s, false)}>
                    Edit
                  </button>
                )}
                <button type="button" className="btn small" disabled={!!loading} onClick={() => onSite(s, true)}>
                  Use as template
                </button>
              </div>
            </li>
          ))}
        </ul>
      </section>
    </div>
  )
}
