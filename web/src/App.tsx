import { useEffect, useState } from 'react'
import { api, useStream } from './api/client'
import type { PlanResult, Space } from './api/types'
import { Icon, type IconName } from './components/Icon'
import { Pill } from './components/Widgets'
import { Compare } from './pages/Compare'
import { Evaluation } from './pages/Evaluation'
import { Floor } from './pages/Floor'
import { Now } from './pages/Now'
import { PlanAhead } from './pages/PlanAhead'
import { Practice } from './pages/Practice'
import { Settings } from './pages/Settings'
import { AppCtx } from './util'

const NAV: { path: string; label: string; icon: IconName }[] = [
  { path: '/', label: 'Now', icon: 'pulse' },
  { path: '/plan', label: 'Plan ahead', icon: 'trend' },
  { path: '/compare', label: 'Compare', icon: 'columns' },
  { path: '/lab', label: 'Practice floor', icon: 'sliders' },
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

const on = (route: string, path: string) => (path === '/' ? route === '/' || route === '/live' : route.startsWith(path))

export function App() {
  const { frame, online } = useStream()
  const [space, setSpace] = useState<Space | null>(null)
  const [plan, setPlan] = useState<PlanResult | null>(null)
  const route = useHash()

  useEffect(() => {
    if (space || !online) return
    api.space().then(setSpace).catch(() => undefined)
  }, [online, space])

  let page = <Now />
  if (route.startsWith('/plan')) page = <PlanAhead />
  else if (route.startsWith('/compare')) page = <Compare />
  else if (route.startsWith('/lab')) page = <Practice />
  else if (route.startsWith('/floor')) page = <Floor />
  else if (route.startsWith('/evaluation')) page = <Evaluation />
  else if (route.startsWith('/settings')) page = <Settings />

  const fit = route === '/' || route === '/live' || route.startsWith('/lab')
  return (
    <AppCtx.Provider value={{ frame, online, space, plan, setPlan }}>
      <div className={`shell ${fit ? 'compact' : ''}`}>
        <header className="topbar">
          <div className="wordmark">Flowline</div>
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
        </header>
        {!online && (
          <div className="offline" role="alert">
            Server offline. Retrying every 3 s{frame ? '; showing the last update' : ''}.
          </div>
        )}
        <nav className="nav" aria-label="Main">
          {NAV.map((n) => (
            <a key={n.path} href={`#${n.path}`} className={on(route, n.path) ? 'on' : ''} title={n.label} aria-label={n.label}>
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
