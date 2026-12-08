import { useEffect, useState } from 'react'
import { api } from '../api/client'
import { useApp } from '../util'
import type { SiteInfo } from '../api/types'

/** Pick which built-in floor the demo runs. Manager only; staff just see the name. */
export function SitePicker() {
  const { frame, space } = useApp()
  const [sites, setSites] = useState<SiteInfo[]>([])
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')

  useEffect(() => {
    let dead = false
    const load = () => void api.sites().then((s) => !dead && setSites(s)).catch(() => undefined)
    load()
    const id = window.setInterval(load, 10000)
    return () => {
      dead = true
      window.clearInterval(id)
    }
  }, [])

  const active = sites.find((s) => s.id === (frame?.site_id ?? space?.id))
  const label = active
    ? active.self_checkouts
      ? `${active.name} · ${active.tills} tills + ${active.self_checkouts} self-checkout`
      : `${active.name} · ${active.tills} tills`
    : space?.name ?? '–'

  const pick = (s: SiteInfo) => {
    if (s.active || busy) return
    if (!confirm(`Switch to ${s.name}? This resets the floor for everyone in this session.`)) return
    setBusy(true)
    setErr('')
    api
      .setSite(s.id)
      .then(() => {
        setOpen(false)
        window.dispatchEvent(new Event('flowline:site-changed'))
      })
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(false))
  }

  return (
    <div className="site-picker">
      <button type="button" className="btn small" onClick={() => setOpen((v) => !v)} disabled={busy} title="Switch the floor">
        {label} <span aria-hidden="true">▾</span>
      </button>
      {open && (
        <div className="site-menu">
          {sites.map((s) => (
            <button key={s.id} type="button" className={`site-opt ${s.active ? 'on' : ''}`} onClick={() => pick(s)} disabled={busy}>
              <b>{s.name}</b>
              <span className="muted small">{s.width_m} × {s.depth_m} m · {s.tills} tills{s.self_checkouts ? ` + ${s.self_checkouts} self-checkout` : ''}</span>
              {s.active && <span className="muted small">current</span>}
            </button>
          ))}
          {err && <div className="err-s">{err}</div>}
        </div>
      )}
    </div>
  )
}
