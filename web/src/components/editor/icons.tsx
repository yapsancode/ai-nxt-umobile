import type { Tool } from './model'

// 24 px stroke icons for the editor tools (drawn here so the shared Icon set stays untouched).
const P: Record<Tool | 'undo' | 'redo' | 'trash' | 'copy' | 'download' | 'upload' | 'plus' | 'minus' | 'fit' | 'grid', string> = {
  select: 'M6 4l12 7-5.2 1.5L11 18z',
  wall: 'M4 18L12 6l8 12 M4 18h0 M12 6h0 M20 18h0',
  door: 'M6 20V5a1 1 0 011-1h8a1 1 0 011 1v15 M4 20h16 M13 12v.1',
  shelf: 'M4 8h16v8H4z M8 8v8 M12 8v8 M16 8v8',
  counter: 'M3 9h18v7H3z M3 12.5h18',
  table: 'M5 9h14v6H5z M7 15v4 M17 15v4',
  barrier: 'M4 12h16 M6 8v8 M18 8v8 M12 9v6',
  entry: 'M4 4h16v16H4z M12 8v8 M8.5 12.5L12 16l3.5-3.5',
  passage: 'M3 8h18 M3 16h18 M7 12h10 M14 9.5L17 12l-3 2.5',
  queue: 'M12 11a2.5 2.5 0 100-5 2.5 2.5 0 000 5z M6 19v-1a3 3 0 013-3h6a3 3 0 013 3v1 M20 5v3 M4 5v3',
  checkout: 'M4 9h16v10H4z M7 9V6h10v3 M8 14h3',
  self_checkout: 'M7 3h10v18H7z M9.5 6.5h5v4h-5z M10 14h4 M10 17h4',
  undo: 'M9 14L4 9l5-5 M4 9h10a6 6 0 010 12h-3',
  redo: 'M15 14l5-5-5-5 M20 9H10a6 6 0 000 12h3',
  trash: 'M5 7h14 M9 7V4h6v3 M7 7l1 13h8l1-13 M10 11v6 M14 11v6',
  copy: 'M8 8h11v12H8z M5 16V4h11',
  download: 'M12 4v12 M7 11l5 5 5-5 M5 20h14',
  upload: 'M12 16V4 M7 9l5-5 5 5 M5 20h14',
  plus: 'M12 5v14 M5 12h14',
  minus: 'M5 12h14',
  fit: 'M4 9V4h5 M20 9V4h-5 M4 15v5h5 M20 15v5h-5',
  grid: 'M4 4h16v16H4z M4 12h16 M12 4v16',
}

export type EditorIcon = keyof typeof P

export function EIcon({ name, size = 20 }: { name: EditorIcon; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={P[name]} />
    </svg>
  )
}
