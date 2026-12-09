// Floor plans page (#/floors): every plan as a card with a small drawing; use one on the live floor,
// edit it (built-in plans open as a copy), delete custom ones, or start a new one in the editor.
import { useCallback, useEffect, useState } from 'react'
import { api, isSolo } from '../api/client'
import type { SiteInfo, Space } from '../api/types'
import { FloorPlan, type FloorView } from '../components/FloorPlan'
import { Icon, type IconName } from '../components/Icon'
import { VideoUpload } from '../components/VideoUpload'
import { askConfirm } from '../components/ConfirmDialog'
import { useApp } from '../util'

/** One line per built-in venue type: what it is and what its queue spills into. Sizes are assumed. */
/** `noun` = what the plan's staffed lanes are called (the same word venueWords() reads from a loaded plan: the majority of all its lanes). */
const VENUES: Record<string, { icon: IconName; line: string; noun?: string }> = {
  'demo-concourse': { icon: 'door', line: 'Pop-up shop on a mall concourse: one checkout near the entrance, a 2 m passage in front.' },
  'mall-supermarket': { icon: 'till', line: 'Mall grocer with 6 checkouts and 4 self-checkouts; the line can spill onto the mall walkway.' },
  'restaurant-qsr': { noun: 'till', icon: 'cup', line: 'Quick-service restaurant: 3 tills, 2 self-order kiosks and a pickup counter on the mall walkway.' },
  'clinic-outpatient': { noun: 'counter', icon: 'pulse', line: 'Outpatient clinic: 3 registration counters, pharmacy pickup and seated waiting beside a corridor.' },
  'kiosk-hall': { noun: 'kiosk', icon: 'bus', line: 'Ticket hall: 7 self-service kiosks and 2 help counters off a concourse.' },
  'event-entry': { noun: 'gate', icon: 'calendar', line: 'Outdoor event entry: 6 gates with bag check and a holding pen; the public footpath must stay clear.' },
}

const EMPTY: FloorView = { dots: [], lanesOpen: 1, walkway: 'clear', entrance: 'clear' }

const editHref = (id: string) => `#/floors/edit?id=${encodeURIComponent(id)}`

function Preview({ id }: { id: string }) {
  const [space, setSpace] = useState<Space | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    let dead = false
    api
      .siteSpace(id)
      .then((s) => !dead && setSpace(s))
      .catch(() => !dead && setFailed(true))
    return () => {
      dead = true
    }
  }, [id])
  return (
    <div className="fp-thumb">
      {space ? <FloorPlan space={space} view={EMPTY} /> : <span className="muted small">{failed ? 'No preview' : 'Loading…'}</span>}
    </div>
  )
}

export function FloorPlans() {
  const { frame, space } = useApp()
  const [sites, setSites] = useState<SiteInfo[] | null>(null)
  const [busy, setBusy] = useState('')
  const [err, setErr] = useState('')
  const [uploading, setUploading] = useState(false)
  const activeId = frame?.site_id ?? space?.id

  const load = useCallback(() => {
    api
      .sites()
      .then(setSites)
      .catch((e: Error) => setErr(e.message))
  }, [])
  useEffect(() => {
    load()
    window.addEventListener('flowline:sites-changed', load)
    return () => window.removeEventListener('flowline:sites-changed', load)
  }, [load])

  const use = async (s: SiteInfo) => {
    const yes = await askConfirm({
      title: `Use “${s.name}” on the live floor?`,
      body: 'The floor restarts on this plan for everyone in this session.',
      confirm: 'Use on live floor',
    })
    if (!yes) return
    setBusy(s.id)
    setErr('')
    api
      .setSite(s.id)
      .then(() => {
        window.location.hash = '#/'
      })
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(''))
  }

  const remove = async (s: SiteInfo) => {
    const yes = await askConfirm({
      title: `Delete “${s.name}”?`,
      body: 'This floor plan is removed for everyone. This cannot be undone.',
      confirm: 'Delete',
      danger: true,
    })
    if (!yes) return
    setBusy(s.id)
    setErr('')
    api
      .deleteSpace(s.id)
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(''))
  }

  const builtIn = (sites ?? []).filter((s) => !s.custom)
  const mine = (sites ?? []).filter((s) => s.custom)

  const card = (s: SiteInfo) => {
    const on = s.id === activeId
    const n = s.tills + s.self_checkouts
    const venue = s.custom ? undefined : VENUES[s.id]
    return (
      <li key={s.id} className={`fp-card ${on ? 'on' : ''}`}>
        <Preview id={s.id} />
        <div className="fp-meta">
          <div className="fp-name">
            {venue && <Icon name={venue.icon} size={14} />}
            <b>{s.name}</b>
            {on && (
              <span className="chip ok">
                <i className="fp-dot" /> Running now
              </span>
            )}
          </div>
          {venue && <div className="muted small">{venue.line}</div>}
          <div className="muted small">
            {venue?.noun
              ? `${s.tills} staffed ${venue.noun}${s.tills === 1 ? '' : 's'}${s.self_checkouts > 0 ? ` + ${s.self_checkouts} self-service` : ''}`
              : `${s.tills} staffed${s.self_checkouts > 0 ? ` + ${s.self_checkouts} self-checkouts` : ''} · ${n} ${n === 1 ? 'checkout' : 'checkouts'}`}{' '}
            · {s.width_m} × {s.depth_m} m
            {!s.custom && ' · template'}
          </div>
        </div>
        <div className="fp-acts">
          {!on && (
            <button type="button" className="btn small primary" disabled={!!busy} onClick={() => use(s)}>
              {busy === s.id ? 'Switching…' : 'Use on live floor'}
            </button>
          )}
          <a className="btn small" href={editHref(s.id)} title={s.custom ? 'Edit this floor plan' : 'Templates open as a copy, so the original stays as it is'}>
            {s.custom ? 'Edit' : 'Edit a copy'}
          </a>
          {s.custom && !on && (
            <button type="button" className="btn small fp-del" disabled={!!busy} onClick={() => remove(s)}>
              Delete
            </button>
          )}
        </div>
      </li>
    )
  }

  return (
    <div className="fp-page">
      <header className="fp-head">
        <div>
          <h2>Floor plans</h2>
          <p className="muted small">The spaces Flowline can watch and simulate. Draw your own shop, hall or event space, or start from a template.</p>
        </div>
        <span className="spacer" />
        <button
          type="button"
          className="btn"
          disabled={isSolo()}
          title={isSolo() ? 'Needs the Flowline server (runs on your laptop)' : 'Draft a floor plan from a short video of the space'}
          onClick={() => setUploading(true)}
        >
          New from video
        </button>
        <a className="btn primary" href="#/floors/new">
          <Icon name="plus" size={14} /> New floor plan
        </a>
      </header>
      {uploading && <VideoUpload onClose={() => setUploading(false)} />}
      {err && <div className="err">{err}</div>}
      {!sites && !err && <div className="muted">Loading floor plans…</div>}
      {sites && (
        <div className="fp-scroll">
          <h4 className="fp-sec">Your floor plans</h4>
          {mine.length > 0 ? (
            <ul className="fp-grid">{mine.map(card)}</ul>
          ) : (
            <div className="fp-empty muted small">
              None yet. <a href="#/floors/new">Draw one</a>, or open a template below with “Edit a copy”.
            </div>
          )}
          <h4 className="fp-sec">Templates</h4>
          <ul className="fp-grid">{builtIn.map(card)}</ul>
        </div>
      )}
    </div>
  )
}
