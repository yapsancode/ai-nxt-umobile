import type { CSSProperties } from 'react'

const P: Record<string, string> = {
  check: 'M5 12.5l4.5 4.5L19 7.5',
  alert: 'M12 4l9 16H3z M12 10v4 M12 17.2v.1',
  ban: 'M12 3a9 9 0 100 18 9 9 0 000-18z M6 6l12 12',
  clock: 'M12 3a9 9 0 100 18 9 9 0 000-18z M12 7v5l3 2',
  users: 'M9 11a3 3 0 100-6 3 3 0 000 6z M3 20v-1a4 4 0 014-4h4a4 4 0 014 4v1 M16 5.2a3 3 0 010 5.6 M18 15.3a4 4 0 013 3.7v1',
  arrows: 'M4 12h16 M14 6l6 6-6 6',
  door: 'M6 20V5a1 1 0 011-1h8a1 1 0 011 1v15 M4 20h16 M13 12v.1',
  till: 'M4 9h16v10H4z M7 9V6h10v3 M8 14h3',
  bolt: 'M13 3L5 14h6l-1 7 8-11h-6z',
  calendar: 'M5 6h14v14H5z M5 10h14 M9 3v4 M15 3v4',
  tag: 'M4 12l8-8h8v8l-8 8z M16 8v.1',
  cup: 'M5 9h11v6a4 4 0 01-4 4H9a4 4 0 01-4-4z M16 10h2a2 2 0 010 4h-2 M8 4v2 M12 4v2',
  sun: 'M12 8a4 4 0 100 8 4 4 0 000-8z M12 2v3 M12 19v3 M2 12h3 M19 12h3 M5 5l2 2 M17 17l2 2 M19 5l-2 2 M7 17l-2 2',
  moon: 'M20 14.5A8 8 0 019.5 4a8 8 0 1010.5 10.5z',
  pulse: 'M3 12h4l3-7 4 14 3-7h4',
  trend: 'M3 17l6-6 4 4 8-8 M15 7h6v6',
  columns: 'M4 5h7v14H4z M13 5h7v14h-7z',
  sliders: 'M4 7h10 M18 7h2 M4 17h2 M10 17h10 M14 4v6 M6 14v6',
  bars: 'M5 20V10 M12 20V4 M19 20v-7',
  play: 'M8 5l11 7-11 7z',
  pause: 'M8 5v14 M16 5v14',
  send: 'M4 12l16-8-6 16-3-7z',
  bus: 'M5 5h14v12H5z M5 11h14 M8 20v-3 M16 20v-3 M8 14v.1 M16 14v.1',
  chevron: 'M6 9l6 6 6-6',
  spark: 'M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z M18 16l.8 2.2L21 19l-2.2.8L18 22l-.8-2.2L15 19l2.2-.8z',
  close: 'M6 6l12 12 M18 6L6 18',
  plus: 'M12 5v14 M5 12h14',
  external: 'M14 4h6v6 M20 4l-9 9 M18 14v5H5V6h5',
}

export type IconName = keyof typeof P

export function Icon({ name, size = 18, style }: { name: IconName; size?: number; style?: CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <path d={P[name]} />
    </svg>
  )
}
