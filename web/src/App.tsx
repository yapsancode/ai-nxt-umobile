import { useEffect, useState } from 'react'
import { api, useStream } from './api/client'
import type { Space } from './api/types'
import { Pill } from './components/Widgets'
import { Evaluation } from './pages/Evaluation'
import { Floor } from './pages/Floor'
import { Live } from './pages/Live'
import { Settings } from './pages/Settings'
import { Simulate } from './pages/Simulate'
import { AppCtx } from './util'

const NAV: { path: string; label: string }[] = [
  { path: '/live', label: 'Live' },
  { path: '/simulate', label: 'Simulate' },
  { path: '/floor', label: 'Floor team' },
  { path: '/evaluation', label: 'Evaluation' },
  { path: '/settings', label: 'Settings' },
]

function useHash(): string {
  const get = () => window.location.hash.replace(/^#/, '') || '/live'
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

  const age = frame?.link.frame_age_s ?? 0
  const ageTone = age > 15 ? 'red' : age > 5 ? 'amber' : 'neutral'

  let page = <Live />
  if (route.startsWith('/simulate')) page = <Simulate />
  else if (route.startsWith('/floor')) page = <Floor />
  else if (route.startsWith('/evaluation')) page = <Evaluation />
  else if (route.startsWith('/settings')) page = <Settings />

  return (
    <AppCtx.Provider value={{ frame, online, space }}>
      <div className="shell">
        <header className="topbar">
          <div className="wordmark">Flowline</div>
          <span className="space-name">{space?.name ?? '–'}</span>
          <span className="mono clock">{frame?.clock ?? '--:--:--'}</span>
          <span className="spacer" />
          {frame && (
            <>
              <Pill tone={frame.link.mode === '5g' ? 'neutral' : 'amber'} title="Link is simulated">
                {frame.link.mode === '5g' ? '5G slice' : 'Crowded Wi-Fi'} · {frame.link.latency_ms} ms
              </Pill>
              <Pill tone={ageTone} title="Age of the newest frame">
                Data {age.toFixed(1)} s old
              </Pill>
              {frame.scenario && <Pill tone="amber">SCENARIO</Pill>}
              {frame.paused && <Pill tone="neutral">Paused</Pill>}
            </>
          )}
        </header>
        {!online && (
          <div className="offline" role="alert">
            Server offline. Retrying every 3 s{frame ? '; showing the last frame' : ''}.
          </div>
        )}
        <nav className="nav" aria-label="Main">
          {NAV.map((n) => (
            <a key={n.path} href={`#${n.path}`} className={route.startsWith(n.path) ? 'on' : ''}>
              <i />
              {n.label}
            </a>
          ))}
        </nav>
        <main className="main">{page}</main>
      </div>
    </AppCtx.Provider>
  )
}
