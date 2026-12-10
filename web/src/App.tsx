import { useEffect, useState } from 'react'
import { ApiError, UNAUTH_EVENT, api, findLiveSession, isSolo, useStream } from './api/client'
import type { Me, Space } from './api/types'
import { DemoFeed } from './components/DemoFeed'
import { GuidedRun } from './components/guided/GuidedRun'
import { GuidedStrip } from './components/guided/GuidedStrip'
import { useGuided } from './components/guided/guidedStore'
import { LinkChip } from './components/LinkPanel'
import { ConfirmHost } from './components/ConfirmDialog'
import { ThemeToggle } from './components/ThemeToggle'
import { Join } from './components/Join'
import { Logo } from './components/Logo'
import { Sidebar } from './components/Sidebar'
import { PresenceBar } from './components/Presence'
import { Pill } from './components/Widgets'
import { CheckinApp } from './pages/Checkin'
import { Evaluation } from './pages/Evaluation'
import { Team } from './pages/Team'
import { TeamPhone } from './pages/TeamPhone'
import { FloorEditor } from './pages/FloorEditor'
import { FloorPlans } from './pages/FloorPlans'
import { Now } from './pages/Now'
import { Settings } from './pages/Settings'
import { Simulate } from './pages/Simulate'
import { AppCtx, SessionCtx } from './util'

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

/** Phone-first view for the team: where I am, my tasks and a Leave link. */
function StaffApp({ me, leave }: { me: Me; leave: () => void }) {
  const { frame, online } = useStream()
  useEffect(() => {
    if (window.location.hash !== '#/team') window.location.replace('#/team')
  }, [])
  return (
    <AppCtx.Provider value={{ frame, online, space: null }}>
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
          <TeamPhone />
        </main>
      </div>
    </AppCtx.Provider>
  )
}

/** The customer's check-in page (#/checkin) is decided here, before the join gate: it loads no shell, no top bar and no live stream. */
export function App() {
  const route = useHash()
  if (route === '/checkin' || route.startsWith('/checkin?')) return <CheckinApp />
  return <Dashboard />
}

/** Asks the server who we are; shows Join when a room code is needed. */
function Dashboard() {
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
    <SessionCtx.Provider value={{ me, leave }}>
      {me.role === 'staff' ? <StaffApp me={me} leave={leave} /> : <ManagerApp me={me} leave={leave} />}
      <ConfirmHost />
    </SessionCtx.Provider>
  )
}

function ManagerApp({ me, leave }: { me: Me; leave: () => void }) {
  const { frame, online } = useStream()
  const [space, setSpace] = useState<Space | null>(null)
  const route = useHash()
  const guided = useGuided()

  useEffect(() => {
    if (space || !online) return
    api.space().then(setSpace).catch(() => undefined)
  }, [online, space])

  // a site switch resets the floor: re-read the space when this device switches or saves a plan
  useEffect(() => {
    const f = () => void api.space().then(setSpace).catch(() => undefined)
    window.addEventListener('flowline:site-changed', f)
    return () => window.removeEventListener('flowline:site-changed', f)
  }, [])

  // ...and when the live floor runs a different plan than the one drawn (another manager switched,
  // or the switch came from the floor-plan editor): never draw people on the wrong floor plan
  const liveSite = frame?.site_id
  useEffect(() => {
    if (!liveSite || !space || liveSite === space.id) return
    api.space().then(setSpace).catch(() => undefined)
  }, [liveSite, space])

  // retired pages: plan ahead and compare now live inside Simulate; the practice floor became Demo controls
  useEffect(() => {
    if (route.startsWith('/plan') || route.startsWith('/compare')) window.location.replace('#/simulate')
    else if (route.startsWith('/lab')) window.location.replace('#/')
    // old editor links (#/floors?edit=<id>) now open the editor page
    else if (/^\/floors\?edit=/.test(route)) window.location.replace(`#/floors/edit?id=${route.split('edit=')[1]}`)
  }, [route])

  const isLive = route === '/' || route === '/live'
  const isSim = route.startsWith('/simulate') || route.startsWith('/plan') || route.startsWith('/compare')

  let page = <Now />
  if (isSim) page = <Simulate />
  else if (route.startsWith('/floors/new') || route.startsWith('/floors/edit')) page = <FloorEditor key={route} />
  else if (route.startsWith('/floors')) page = <FloorPlans />
  else if (route.startsWith('/team') || route.startsWith('/floor')) page = <Team /> // '#/floor' is the old address of Team
  else if (route.startsWith('/evaluation')) page = <Evaluation />
  else if (route.startsWith('/settings')) page = <Settings />

  const fit = isLive || isSim || route.startsWith('/floor') || route.startsWith('/team')
  return (
    <AppCtx.Provider value={{ frame, online, space }}>
      <div className={`shell compact${guided.running || guided.finished ? ' guided-on' : ''}`}>
        <header className="topbar">
          <Logo />
          <span className="mono clock">{frame?.clock.slice(0, 5) ?? '--:--'}</span>
          <span className="spacer" />
          {frame && (
            <>
              <LinkChip frame={frame} />
              {frame.scenario && <Pill tone="amber">SCENARIO</Pill>}
              {frame.paused && <Pill tone="neutral">Paused</Pill>}
            </>
          )}
          {isSolo() ? <SoloBar /> : <PresenceBar me={me} devices={frame?.devices ?? []} onLeave={leave} />}
          <ThemeToggle />
          <GuidedRun />
          <DemoFeed />
        </header>
        <Offline shown={!online} />
        <GuidedStrip />
        <Sidebar route={route} />
        <main className={`main ${fit ? 'fit' : ''}`}>{page}</main>
      </div>
    </AppCtx.Provider>
  )
}
