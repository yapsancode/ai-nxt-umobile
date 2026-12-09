import type { LineMode, Space } from './api/types'

/**
 * Does this floor have barrier posts to guide a line?
 * - the server says so (`has_barriers`): believe it;
 * - missing on a built-in demo site: yes (those sites keep today's wording);
 * - missing on a custom plan: only when it has drawn barriers (a NEW custom plan has none).
 */
export function hasBarriers(space: Space | null | undefined): boolean {
  if (!space) return true
  if (typeof space.has_barriers === 'boolean') return space.has_barriers
  if (space.id.startsWith('custom-')) return (space.fixtures ?? []).some((f) => f.kind === 'barrier')
  return true
}

/** Line layouts in owner words. Without posts nobody can "fold" a line: staff guide it. */
export const lineWord = (m: LineMode, barriers: boolean): string =>
  ({ normal: 'Normal', folded: barriers ? 'Folded' : 'Staff guide', into_aisle: 'Into aisle', shared: 'Shared' })[m]

export const lineHint = (m: LineMode, barriers: boolean, lane = 'checkout'): string =>
  ({
    normal: 'Straight line, nothing special',
    folded: barriers ? 'Fold the line inside the barriers' : 'Staff guide the line',
    into_aisle: 'Send the line into the shop aisle',
    shared: `One shared line for every open ${lane}`,
  })[m]

/** Long and short names of a stock move, without "barriers" when there are none. */
export function moveLabel(id: string, barriers: boolean, long: string | undefined, fallback: string): string {
  if (id === 'fold_line' && !barriers) return 'Staff guide the line'
  return long ?? fallback
}

export function moveShort(id: string, barriers: boolean, short: string | undefined, fallback: string): string {
  if (id === 'fold_line' && !barriers) return 'Staff guide the line'
  return short ?? fallback
}
