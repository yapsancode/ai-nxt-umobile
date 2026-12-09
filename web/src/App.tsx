import { useEffect, useState } from 'react'
import { ApiError, UNAUTH_EVENT, adminPin, api, findLiveSession, isSolo, useStream } from './api/client'
import type { Me, Space } from './api/types'
import { DemoControls } from './components/DemoControls'
import { ThemeToggle } from './components/ThemeToggle'
import { Icon, type IconName } from './components/Icon'
import { Join } from './components/Join'
import { Logo } from './components/Logo'
import { SitePicker } from './components/SitePicker'
import { PresenceBar } from './components/Presence'
import { Pill } from './components/Widgets'
import { Evaluation } from './pages/Evaluation'
import { Floor } from './pages/Floor'
import { Now } from './pages/Now'
import { Settings } from './pages/Settings'
import { Simulate } from './pages/Simulate'
import { AppCtx, SessionCtx } from './util'

const NAV: { path: string; label: string; icon: IconName }[] = [
  { path: '/floor', label: 'Floor team', icon: 'users' },
  { path: '/evaluation', label: 'Results', icon: 'bars' },
  { path: '/settings', label: 'Settings', icon: 'sun' },
]

function useHash(): string {
  const get = () => window.location.hash.replace(/^#/, '') || '/'
  const [h, setH] = useState(get)
  useEffect(() => {
    const f = () => setH(get())
    window.addEventListener('hashchange', f)
    return () => window.removeEventListener('hashchange', f)
  }, [])
  return h
}

/** Solo mode: the floor runs in this browser. Offers the host's live session when one is running. */
function SoloBar() {
  const [live, setLive] = useState<string | null>(null)
  useEffect(() => {
    let dead = false
    const check = () => void findLiveSession().then((u) => !dead && setLive(u))
    check()
    const id = window.setInterval(check, 15000)
    return () => {
      dead = true
      window.clearInterval(id)
    }
  }, [])
  return (
    <>
      <Pill tone="neutral" title="No server: the simulation runs on this device. Nothing is shared or saved.">Solo · on this device</Pill>
      {live && (
        <a className="btn small primary" href={live} title="Join the shared session (manager tablet + staff phones)">
          Live session running · Join
        </a>
      )}
    </>
  )
}

const OFFLINE = 'Demo offline · the host has stopped the session. Trying again every 5 s'

function Offline({ shown }: { shown: boolean }) {
  return shown ? (
    <div className="offline" role="alert">
      {OFFLINE}.
    </div>
  ) : null
}

/** Phone-first view for floor staff: just their tasks and a Leave link. */
function StaffApp({ me, leave }: { me: Me; leave: () => void }) {
  const { frame, online } = useStream()
  const [space, setSpace] = useState<Space | null>(null)
  const site = frame?.site_id
  useEffect(() => {
    if (!online || !site) return
    let active = true
    let retry: number
    const load = () => api.space()
      .then((floor) => { if (active) setSpace(floor) })
      .catch(() => { if (active) retry = window.setTimeout(load, 5000) })
    void load()
    return () => {
      active = false
      window.clearTimeout(retry)
    }
  }, [online, site])
  useEffect(() => {
    if (window.location.hash !== '#/floor') window.location.replace('#/floor')
  }, [])
  return (
    <AppCtx.Provider value={{ frame, online, space: space?.id === site ? space : null }}>
      <div className="staff-shell">
        <header className="staff-top">
          <Logo />
          <span className="muted small staff-name">{me.name}</span>
          <span className="spacer" />
          <ThemeToggle />
          <button type="button" className="linkbtn small" onClick={leave}>
            Leave
          </button>
        </header>
        <Offline shown={!online} />
        <main className="staff-main">
          <Floor staff />
        </main>
      </div>
    </AppCtx.Provider>
  )
}

/** Asks the server who we are; shows Join when a room code is needed. */
export function App() {
  const [me, setMe] = useState<Me | null>(null)
  const [phase, setPhase] = useState<'loading' | 'join' | 'ready'>('loading')
  const [notice, setNotice] = useState<string | undefined>()
  const [down, setDown] = useState(false)

  useEffect(() => {
    if (phase !== 'loading') return
    let dead = false
    let t: number | undefined
    const ask = () => {
      api
        .me()
        .then((m) => {
          if (dead) return
          setMe(m)
          setPhase('ready')
          setDown(false)
        })
        .catch((e: unknown) => {
          if (dead) return
          if (e instanceof ApiError && e.status === 401) setPhase('join')
          else {
            setDown(true)
            t = window.setTimeout(ask, 5000)
          }
        })
    }
    ask()
    return () => {
      dead = true
      window.clearTimeout(t)
    }
  }, [phase])

  useEffect(() => {
    const f = () => {
      adminPin.set('')
      setMe(null)
      setNotice('Your session ended (the host may have restarted). Join again.')
      setPhase('join')
    }
    window.addEventListener(UNAUTH_EVENT, f)
    return () => window.removeEventListener(UNAUTH_EVENT, f)
  }, [])

  const leave = () => {
    void api.leave().finally(() => {
      setMe(null)
      setNotice(undefined)
      setPhase('join')
    })
  }

  if (phase === 'loading') return <div className="join-wrap">{down ? <div className="notice">{OFFLINE}.</div> : <div className="muted">Loading</div>}</div>
  if (phase === 'join' || !me)
    return (
      <Join
        notice={notice}
        onJoined={(m) => {
          setMe(m)
          setNotice(undefined)
          setPhase('ready')
        }}
      />
    )
  return (
    <SessionCtx.Provider value={{ me, leave }}>{me.role === 'staff' ? <StaffApp me={me} leave={leave} /> : <ManagerApp me={me} leave={leave} />}</SessionCtx.Provider>
  )
}

function ManagerApp({ me, leave }: { me: Me; leave: () => void }) {
  const { frame, online } = useStream()
  const [space, setSpace] = useState<Space | null>(null)
  const route = useHash()

  useEffect(() => {
    if (space || !online) return
    api.space().then(setSpace).catch(() => undefined)
  }, [online, space])

  // a site switch resets the floor: re-read the space when the picker says so
  useEffect(() => {
    const f = () => void api.space().then(setSpace).catch(() => undefined)
    window.addEventListener('flowline:site-changed', f)
    return () => window.removeEventListener('flowline:site-changed', f)
  }, [])

  // retired pages: plan ahead and compare now live inside Simulate; the practice floor became Demo controls
  useEffect(() => {
    if (route.startsWith('/plan') || route.startsWith('/compare')) window.location.replace('#/simulate')
    else if (route.startsWith('/lab')) window.location.replace('#/')
  }, [route])

  const isLive = route === '/' || route === '/live'
  const isSim = route.startsWith('/simulate') || route.startsWith('/plan') || route.startsWith('/compare')

  let page = <Now />
  if (isSim) page = <Simulate />
  else if (route.startsWith('/floor')) page = <Floor />
  else if (route.startsWith('/evaluation')) page = <Evaluation />
  else if (route.startsWith('/settings')) page = <Settings />

  const fit = isLive || isSim
  return (
    <AppCtx.Provider value={{ frame, online, space }}>
      <div className="shell compact">
        <header className="topbar">
          <Logo />
          <nav className="views" aria-label="Views">
            <a href="#/" className={isLive ? 'on' : ''} aria-current={isLive ? 'page' : undefined}>
              <span className="vdot" />
              Live
            </a>
            <a href="#/simulate" className={isSim ? 'on' : ''} aria-current={isSim ? 'page' : undefined}>
              <Icon name="play" size={12} />
              Simulate
            </a>
          </nav>
          <SitePicker />
          <span className="mono clock">{frame?.clock.slice(0, 5) ?? '--:--'}</span>
          <span className="spacer" />
          {frame && (
            <>
              <Pill tone="neutral" title="The camera link is simulated in this demo" className="link-pill">
                {frame.link.mode === '5g' ? '5G slice' : 'Crowded Wi-Fi'} · {frame.link.latency_ms} ms (simulated)
              </Pill>
              {frame.scenario && <Pill tone="amber">SCENARIO</Pill>}
              {frame.paused && <Pill tone="neutral">Paused</Pill>}
            </>
          )}
          {isSolo() ? <SoloBar /> : <PresenceBar me={me} devices={frame?.devices ?? []} onLeave={leave} />}
          <ThemeToggle />
          <DemoControls />
        </header>
        <Offline shown={!online} />
        <nav className="nav" aria-label="More">
          {NAV.filter((n) => !isSolo() || n.path === '/floor').map((n) => (
            <a key={n.path} href={`#${n.path}`} className={route.startsWith(n.path) ? 'on' : ''} title={n.label} aria-label={n.label}>
              <Icon name={n.icon} size={18} />
              <span>{n.label}</span>
            </a>
          ))}
        </nav>
        <main className={`main ${fit ? 'fit' : ''}`}>{page}</main>
      </div>
    </AppCtx.Provider>
  )
}
