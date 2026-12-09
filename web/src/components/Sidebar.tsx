import { isSolo } from '../api/client'
import { Icon, type IconName } from './Icon'
import { useApp } from '../util'

const PAGES: { path: string; label: string; icon: IconName; soloOk: boolean; match: (r: string) => boolean }[] = [
  { path: '/', label: 'Live', icon: 'pulse', soloOk: true, match: (r) => r === '/' || r === '/live' },
  { path: '/simulate', label: 'Simulate', icon: 'play', soloOk: true, match: (r) => r.startsWith('/simulate') || r.startsWith('/plan') || r.startsWith('/compare') },
  { path: '/floors', label: 'Floor plans', icon: 'columns', soloOk: true, match: (r) => r.startsWith('/floors') },
  { path: '/team', label: 'Team', icon: 'users', soloOk: true, match: (r) => r.startsWith('/team') || (r.startsWith('/floor') && !r.startsWith('/floors')) },
  { path: '/evaluation', label: 'Results', icon: 'bars', soloOk: false, match: (r) => r.startsWith('/evaluation') },
  { path: '/settings', label: 'Settings', icon: 'sun', soloOk: false, match: (r) => r.startsWith('/settings') },
]

/** Left sidebar: the pages, and which floor plan is running. Collapses to an icon rail on a narrow screen. */
export function Sidebar({ route }: { route: string }) {
  const { space } = useApp()
  return (
    <nav className="sidebar" aria-label="Main">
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
      </div>
      {space && (
        <a className="sb-running" href="#/floors" title="Change or edit the floor plan">
          <span className="sb-running-k">Running on</span>
          <span className="sb-running-v">
            <i className="sb-dot" aria-hidden="true" />
            {space.name}
          </span>
        </a>
      )}
    </nav>
  )
}
