import type { Frame, Level } from '../api/types'
import { pointInPoly } from '../geometry'
import { LEVEL_TONE, LEVEL_WORD } from '../util'
import type { Space } from '../api/types'
import { Icon, type IconName } from './Icon'

const LEVEL_ICON: Record<Level, IconName> = { clear: 'check', busy: 'clock', crowded: 'alert', blocked: 'ban' }

export function LevelChip({ level }: { level: Level }) {
  return (
    <span className={`lvl ${LEVEL_TONE[level]}`}>
      <Icon name={LEVEL_ICON[level]} size={16} />
      {LEVEL_WORD[level]}
    </span>
  )
}

const PLAN_STARTING = 'Planner is starting up, try again in a moment.'

export function planErrorText(e: unknown): string {
  const m = e instanceof Error ? e.message : ''
  if (/\b(404|502|503|504)\b/.test(m) || /Failed to fetch|NetworkError/i.test(m)) return PLAN_STARTING
  return `The planner could not run: ${m || 'unknown error'}`
}

export function standingInWalkway(frame: Frame, space: Space | null): number {
  const passage = space?.zones.find((z) => z.kind === 'passage')
  const rec = frame.records.find((r) => r.zone === 'passage' || (passage && (r.zone === passage.id || r.zone === passage.label)))
  if (rec && rec.waiting_est !== null && rec.status === 'ok') return Math.round(rec.waiting_est)
  if (!passage) return 0
  return frame.people.filter((p) => p.state === 'queuing' && pointInPoly([p.x, p.y], passage.poly)).length
}
