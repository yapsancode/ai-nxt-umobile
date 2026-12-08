import { useEffect, useState } from 'react'
import { api, useStream } from './api/client'
import type { Space } from './api/types'
import { DemoControls } from './components/DemoControls'
import { Icon, type IconName } from './components/Icon'
import { Pill } from './components/Widgets'
import { Evaluation } from './pages/Evaluation'
import { Floor } from './pages/Floor'
import { Now } from './pages/Now'
import { Settings } from './pages/Settings'
import { Simulate } from './pages/Simulate'
import { AppCtx } from './util'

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

export function App() {
  const { frame, online } = useStream()
  const [space, setSpace] = useState<Space | null>(null)
  const route = useHash()

  useEffect(() => {
    if (space || !online) return
    api.space().then(setSpace).catch(() => undefined)
  }, [online, space])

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
          <div className="wordmark">Flowline</div>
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
          <span className="space-name">{space?.name ?? '–'}</span>
          <span className="mono clock">{frame?.clock.slice(0, 5) ?? '--:--'}</span>
          <span className="spacer" />
          {frame && (
            <>
              <Pill tone="neutral" title="The camera link is simulated in this demo">
                {frame.link.mode === '5g' ? '5G slice' : 'Crowded Wi-Fi'} · {frame.link.latency_ms} ms (simulated)
              </Pill>
              {frame.scenario && <Pill tone="amber">SCENARIO</Pill>}
              {frame.paused && <Pill tone="neutral">Paused</Pill>}
            </>
          )}
          <DemoControls />
        </header>
        {!online && (
          <div className="offline" role="alert">
            Server offline. Retrying every 3 s{frame ? '; showing the last update' : ''}.
          </div>
        )}
        <nav className="nav" aria-label="More">
          {NAV.map((n) => (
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
