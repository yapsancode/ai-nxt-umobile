import { useCallback, useEffect, useState } from 'react'
import { api, isSolo } from '../api/client'
import type { SiteInfo } from '../api/types'
import { Icon, type IconName } from './Icon'
import { useApp } from '../util'

const PAGES: { path: string; label: string; icon: IconName; soloOk: boolean; match: (r: string) => boolean }[] = [
  { path: '/', label: 'Live', icon: 'pulse', soloOk: true, match: (r) => r === '/' || r === '/live' },
  { path: '/simulate', label: 'Simulate', icon: 'play', soloOk: true, match: (r) => r.startsWith('/simulate') || r.startsWith('/plan') || r.startsWith('/compare') },
  { path: '/floor', label: 'Floor team', icon: 'users', soloOk: true, match: (r) => r.startsWith('/floor') && !r.startsWith('/floors') },
  { path: '/evaluation', label: 'Results', icon: 'bars', soloOk: false, match: (r) => r.startsWith('/evaluation') },
  { path: '/settings', label: 'Settings', icon: 'sun', soloOk: false, match: (r) => r.startsWith('/settings') },
]

const countWords = (s: SiteInfo) => {
  const n = s.tills + s.self_checkouts
  return `${n} ${n === 1 ? 'checkout' : 'checkouts'} · ${s.width_m}×${s.depth_m} m`
}

/** Left sidebar: the floor plans (switch, edit, new, delete) above the page links. Collapses to an icon rail on a narrow screen. */
export function Sidebar({ route }: { route: string }) {
  const { frame, space } = useApp()
  const [sites, setSites] = useState<SiteInfo[]>([])
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')

  const load = useCallback(() => {
    void api.sites().then(setSites).catch(() => undefined)
  }, [])

  useEffect(() => {
    load()
    const id = window.setInterval(load, 10000)
    window.addEventListener('flowline:site-changed', load)
    window.addEventListener('flowline:sites-changed', load)
    return () => {
      window.clearInterval(id)
      window.removeEventListener('flowline:site-changed', load)
      window.removeEventListener('flowline:sites-changed', load)
    }
  }, [load])

  // a plan saved in the editor shows up when we come back
  useEffect(() => {
    load()
  }, [route, load])

  const activeId = frame?.site_id ?? space?.id

  const pick = (s: SiteInfo) => {
    if (s.id === activeId || busy) return
    if (!confirm(`Switch to ${s.name}? This resets the floor for everyone in this session.`)) return
    setBusy(true)
    setErr('')
    api
      .setSite(s.id)
      .then(() => {
        window.dispatchEvent(new Event('flowline:site-changed'))
        load()
      })
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(false))
  }

  const remove = (s: SiteInfo) => {
    if (busy || s.id === activeId) return
    if (!confirm(`Delete the floor plan "${s.name}"? This cannot be undone.`)) return
    setBusy(true)
    setErr('')
    api
      .deleteSpace(s.id)
      .then(load)
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(false))
  }

  return (
    <nav className="sidebar" aria-label="Main">
      <div className="sb-sec sb-plans">
        <h4>Floor plans</h4>
        <ul className="sb-list">
          {sites.map((s) => {
            const on = s.id === activeId
            return (
              <li key={s.id} className={`sb-site ${on ? 'on' : ''}`}>
                <button type="button" className="sb-pick" onClick={() => pick(s)} disabled={busy} aria-current={on ? 'true' : undefined} title={on ? `${s.name} (running now)` : `Switch to ${s.name}`}>
                  <span className="sb-dot" aria-hidden="true" />
                  <span className="sb-name">{s.name}</span>
                </button>
                <span className="sb-sub">{countWords(s)}</span>
                <span className="sb-acts">
                  <a href={`#/floors?edit=${encodeURIComponent(s.id)}`} title={s.custom ? 'Edit this floor plan' : 'Open a copy of this floor plan in the editor'}>
                    Edit
                  </a>
                  {s.custom && !on && (
                    <button type="button" className="sb-del" onClick={() => remove(s)} disabled={busy} title="Delete this floor plan" aria-label={`Delete ${s.name}`}>
                      Delete
                    </button>
                  )}
                </span>
              </li>
            )
          })}
          {sites.length === 0 && <li className="muted small sb-empty">Loading floor plans…</li>}
        </ul>
        <a className={`sb-new ${route.startsWith('/floors') ? 'on' : ''}`} href="#/floors" title="Draw a new floor plan">
          <Icon name="plus" size={14} />
          <span>New floor plan</span>
        </a>
        {err && <div className="err-s sb-err">{err}</div>}
      </div>

      <div className="sb-sec sb-pages">
        <h4>Pages</h4>
        {PAGES.filter((p) => !isSolo() || p.soloOk).map((p) => {
          const on = p.match(route)
          return (
            <a key={p.path} href={`#${p.path}`} className={on ? 'on' : ''} aria-current={on ? 'page' : undefined} title={p.label}>
              <Icon name={p.icon} size={16} />
              <span>{p.label}</span>
            </a>
          )
        })}
        <a href="#/floors" className={`sb-rail-only ${route.startsWith('/floors') ? 'on' : ''}`} title="Floor plans">
          <Icon name="columns" size={16} />
          <span>Floor plans</span>
        </a>
      </div>
    </nav>
  )
}
