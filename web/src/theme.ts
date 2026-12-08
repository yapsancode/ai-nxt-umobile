import { useSyncExternalStore } from 'react'

export type Theme = 'dark' | 'light'

/** Everything drawn in SVG / canvas / three.js. DOM text and boxes use the CSS variables in styles.css (kept in step by hand). */
export interface Palette {
  ink: string
  sub: string
  dim: string
  grid: string
  tick: string
  link: string
  blue: string
  red: string
  amber: string
  green: string
  neutralDash: string
  /** 2D plan */
  planBg: string
  halo: string
  wall: string
  fix: string
  fixL: string
  counterOn: string
  counterOff: string
  /** people */
  shopper: string
  passer: string
  staff: string
  staff3d: string
  group: string
  /** evaluation bars */
  barNone: string
  /** 3D model */
  scene: { bg: string; wall: string; wallTop: string; floor: string; rim: string; slabSide: string; shadowOpacity: number; hemiSky: string; hemiGround: string; sun: number; hemi: number }
  /** soft swatch under the legend tints */
  swatchBase: string
}

const DARK: Palette = {
  ink: '#F3F3EE',
  sub: '#A6A69E',
  dim: '#6E6E67',
  grid: '#2F2F2C',
  tick: '#6E6E67',
  link: '#7FA2FF',
  blue: '#0000F2',
  red: '#FF6B5E',
  amber: '#EDB045',
  green: '#7ED79B',
  neutralDash: '#5B78FF',
  planBg: '#171715',
  halo: '#141412',
  wall: '#C9C9C2',
  fix: '#262624',
  fixL: '#4A4A46',
  counterOn: '#1E2A6E',
  counterOff: '#2E2E2B',
  shopper: '#F3F3EE',
  passer: '#7FA2FF',
  staff: '#B9B9B0',
  staff3d: '#4F4F4B',
  group: '#8E8E87',
  barNone: '#6E6E67',
  scene: { bg: '#141412', wall: '#C9C9C2', wallTop: '#DADAD3', floor: '#A3A39D', rim: '#6C6C67', slabSide: '#55554F', shadowOpacity: 0.9, hemiSky: '#ffffff', hemiGround: '#8a8a84', sun: 1.9, hemi: 1.25 },
  swatchBase: '#A3A39D',
}

const LIGHT: Palette = {
  ink: '#141412',
  sub: '#5E5E57',
  dim: '#6B6B64',
  grid: '#DCDCD5',
  tick: '#8A8A82',
  link: '#2B4FD8',
  blue: '#0000F2',
  red: '#C93224',
  amber: '#966000',
  green: '#1A7A43',
  neutralDash: '#2B4FD8',
  planBg: '#EDEDE8',
  halo: '#EDEDE8',
  wall: '#8F8F88',
  fix: '#DAD9D2',
  fixL: '#A9A9A1',
  counterOn: '#C9D3F7',
  counterOff: '#E3E3DD',
  shopper: '#1B1B19',
  passer: '#2B4FD8',
  staff: '#5A5A54',
  staff3d: '#5A5A54',
  group: '#9C9C95',
  barNone: '#8A8A82',
  scene: { bg: '#EDEDE8', wall: '#FAFAF7', wallTop: '#FFFFFF', floor: '#E4E4DE', rim: '#D2D2CB', slabSide: '#B9B9B2', shadowOpacity: 0.5, hemiSky: '#ffffff', hemiGround: '#b4b4ae', sun: 1.5, hemi: 1.45 },
  swatchBase: '#E4E4DE',
}

export const PALETTES: Record<Theme, Palette> = { dark: DARK, light: LIGHT }

// ------------------------------------------------------------------ store

const KEY = 'flowline.theme'
const subs = new Set<() => void>()

function initial(): Theme {
  const attr = typeof document !== 'undefined' ? document.documentElement.dataset.theme : undefined
  if (attr === 'light' || attr === 'dark') return attr
  try {
    const v = localStorage.getItem(KEY)
    if (v === 'light' || v === 'dark') return v
  } catch {
    /* private mode */
  }
  return typeof matchMedia !== 'undefined' && matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark'
}

let current: Theme = initial()

const subscribe = (f: () => void) => {
  subs.add(f)
  return () => void subs.delete(f)
}

function apply(t: Theme) {
  current = t
  document.documentElement.dataset.theme = t
  try {
    localStorage.setItem(KEY, t)
  } catch {
    /* private mode */
  }
  subs.forEach((f) => f())
}

export const getTheme = () => current
export const getPalette = () => PALETTES[current]

/** Current theme and its palette; re-renders on change. */
export function useTheme(): { theme: Theme; palette: Palette } {
  const theme = useSyncExternalStore(subscribe, getTheme, getTheme)
  return { theme, palette: PALETTES[theme] }
}

type VT = { ready: Promise<void>; finished: Promise<void> }
type DocVT = Document & { startViewTransition?: (cb: () => void | Promise<void>) => VT }

/** Switch theme. With a click point, reveal the new theme as a circle growing from it (View Transitions API). */
export function toggleTheme(origin?: { x: number; y: number }) {
  const next: Theme = current === 'dark' ? 'light' : 'dark'
  const doc = document as DocVT
  const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches
  if (!doc.startViewTransition || reduce || !origin) {
    apply(next)
    return
  }
  const { x, y } = origin
  const r = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y))
  const vt = doc.startViewTransition(() => {
    apply(next)
    // Let React commit the new palette first. Not rAF: rendering is paused until this promise settles, so rAF would deadlock.
    // The "new" side of the transition is live, so the 3D canvas repaints in the new theme as soon as frames resume.
    return new Promise<void>((res) => setTimeout(res, 40))
  })
  vt.ready
    .then(() => {
      document.documentElement.animate(
        { clipPath: [`circle(0px at ${x}px ${y}px)`, `circle(${r}px at ${x}px ${y}px)`] },
        { duration: 550, easing: 'ease-in-out', pseudoElement: '::view-transition-new(root)', fill: 'both' },
      )
    })
    .catch(() => {})
}
