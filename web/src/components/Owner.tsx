import type { Frame, Level } from '../api/types'
import { LEVEL_TONE, LEVEL_WORD, dur, pointInPoly } from '../util'
import type { Space } from '../api/types'
import { Icon, type IconName } from './Icon'

export const LEVEL_ICON: Record<Level, IconName> = { clear: 'check', busy: 'clock', crowded: 'alert', blocked: 'ban' }

export function LevelChip({ level }: { level: Level }) {
  return (
    <span className={`lvl ${LEVEL_TONE[level]}`}>
      <Icon name={LEVEL_ICON[level]} size={16} />
      {LEVEL_WORD[level]}
    </span>
  )
}

export const PLAN_STARTING = 'Planner is starting up, try again in a moment.'

export function planErrorText(e: unknown): string {
  const m = e instanceof Error ? e.message : ''
  if (/\b(404|502|503|504)\b/.test(m) || /Failed to fetch|NetworkError/i.test(m)) return PLAN_STARTING
  return `The planner could not run: ${m || 'unknown error'}`
}

export interface Banner {
  tone: 'green' | 'amber' | 'red'
  text: string
  note?: string
}

export function bannerOf(frame: Frame, space: Space | null): Banner {
  const a = frame.alert
  const pass = space ? frame.records.find((r) => r.zone === 'passage' || r.zone === space.zones.find((z) => z.kind === 'passage')?.id) : undefined
  const passage = space?.zones.find((z) => z.kind === 'passage')
  const inWalkway = passage ? frame.people.filter((p) => p.state === 'queuing' && pointInPoly([p.x, p.y], passage.poly)).length : 0
  const standing = pass && pass.waiting_est !== null ? Math.round(pass.waiting_est) : inWalkway
  const stale = frame.records.some((r) => r.status !== 'ok')
  const note = stale ? 'Some camera counts are out of date, so these figures may be off.' : undefined
  if (a.level === 'ok') {
    return { tone: 'green', text: 'All clear: the line fits in its area and the walkway is free.', note }
  }
  if (a.level === 'alert' || a.level === 'critical') {
    const who = standing === 1 ? '1 person' : `${standing} people`
    return {
      tone: 'red',
      text: standing > 0 ? `The line is blocking the walkway: ${who} standing in it for ${dur(a.overlap_s)}.` : `The walkway is blocked${a.overlap_s > 0 ? ` for ${dur(a.overlap_s)}` : ''}.`,
      note,
    }
  }
  if (a.level === 'review') {
    return { tone: 'amber', text: `Please take a look: people have been standing in the walkway${a.overlap_s > 0 ? ` for ${dur(a.overlap_s)}` : ''}.`, note }
  }
  const s = frame.forecast.spill_in_s
  return {
    tone: 'amber',
    text: s !== null ? `Getting busy: the line will reach the walkway in about ${dur(s)}.` : 'Getting busy: customers are arriving faster than the till can serve.',
    note,
  }
}
