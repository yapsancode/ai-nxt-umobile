import type { MouseEvent } from 'react'
import { Icon } from './Icon'
import { toggleTheme, useTheme } from '../theme'

/** Sun/moon switch. Shows the icon of the theme you would switch to. */
export function ThemeToggle({ className = '' }: { className?: string }) {
  const { theme } = useTheme()
  const label = theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'
  const click = (e: MouseEvent<HTMLButtonElement>) => {
    // keyboard activation has clientX/Y = 0: use the button centre instead
    const r = e.currentTarget.getBoundingClientRect()
    toggleTheme(e.detail === 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : { x: e.clientX, y: e.clientY })
  }
  return (
    <button type="button" className={`theme-btn ${className}`} onClick={click} aria-label={label} title={label}>
      <Icon name={theme === 'dark' ? 'sun' : 'moon'} size={16} />
    </button>
  )
}
