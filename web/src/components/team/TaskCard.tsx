import { useState } from 'react'
import type { Frame, Place, Space, Task, WhatIfId } from '../../api/types'
import { LevelChip } from '../Owner'
import { levelOf, owner, taskLine } from '../../util'
import { venueText, venueWords } from '../../venueWords'
import { MiniMap } from './MiniMap'
import { cardState, taskPin } from './places'

const STEPS: { key: 'sent' | 'accepted' | 'done'; t: string }[] = [
  { key: 'sent', t: 'Sent' },
  { key: 'accepted', t: 'Accepted' },
  { key: 'done', t: 'Done' },
]

const CANT_REASONS = ['Too far away', 'Busy with a customer', 'Nobody to cover my spot', 'Something else']

/** One plain hint per action, shown before the person acts (adapted from team PR #9). */
const BEFORE_YOU_ACT: Partial<Record<WhatIfId, string>> = {
  open_lane_2: 'Open the checkout, then wave the back of the line over. Keep the entrance clear while people move.',
  fold_line: 'Fold the line back and forth inside the barriers. Leave the shared walkway clear.',
  reroute: 'Guide the back of the line into the store aisle. Keep the entrance and walkway clear.',
  single_line: 'Make one line for all open checkouts and send the next customer to whichever is free.',
  close_checkout: 'Serve the last customers in this line first, then close. Point new customers to an open checkout.',
}

/** After Done: where to look next if the walkway or entrance is still not clear (adapted from team PR #9). */
function nextCheck(frame: Frame): string | null {
  const w = levelOf(frame.passage.los)
  const e = levelOf(frame.entrance.los)
  const bad = (l: string) => l === 'crowded' || l === 'blocked'
  if (bad(w) && bad(e)) return 'Both still crowded: check the walkway first, then the entrance.'
  if (bad(w)) return 'Walkway still crowded: check where the line ends.'
  if (bad(e)) return 'Entrance still crowded: check the doorway is not blocked.'
  return null
}

export type TaskAct = (id: number, act: 'ack' | 'done' | 'decline', reason?: string) => void

function Steps({ state }: { state: ReturnType<typeof cardState> }) {
  const idx = state === 'cant' ? 0 : state === 'sent' ? 0 : state === 'done' ? 2 : 1
  return (
    <ol className="steps">
      {STEPS.map((s, i) => (
        <li key={s.key} className={i <= idx && state !== 'cant' ? 'on' : ''}>
          <span />
          {s.key === 'accepted' && state === 'on_way' ? 'On the way' : s.t}
        </li>
      ))}
    </ol>
  )
}

/** One task as the person sees it: what to do, a small map with a pin, and Accept → Done / Can't (with a reason). */
export function TaskCard({ t, space, me, frame, busy, onAct }: { t: Task; space: Space | null; me?: Place | null; frame: Frame | null; busy: boolean; onAct: TaskAct }) {
  const [cant, setCant] = useState(false)
  const st = cardState(t)
  const pin = taskPin(t)
  const open = st === 'sent' || st === 'accepted' || st === 'on_way'
  const forWho = t.assignee_name ? `For ${t.assignee_name}` : t.assignee !== undefined && t.assignee !== null ? 'For you' : 'For everyone · the first to accept takes it'

  return (
    <div className={`card task ${t.status} st-${st}`}>
      <div className="task-top">
        <span className="muted">Task {t.id}</span>
        <span className="muted small">{forWho}</span>
      </div>
      <h2>{owner(t.title, venueWords(space))}</h2>
      {pin?.label && <div className="goto">Go to: <b>{pin.label}</b></div>}
      {space && pin && open && <MiniMap space={space} pin={pin} me={me} />}
      <div className="mono muted small who">{taskLine(t)}</div>
      <Steps state={st} />
      {open && BEFORE_YOU_ACT[t.action] && <p className="before-act">{venueText(BEFORE_YOU_ACT[t.action] ?? '', venueWords(space))}</p>}

      {!cant && st === 'sent' && (
        <div className="task-actions">
          <button type="button" className="btn primary big" disabled={busy} onClick={() => onAct(t.id, 'ack')}>
            Accept
          </button>
          <button type="button" className="btn big" disabled={busy} onClick={() => setCant(true)}>
            Can't
          </button>
        </div>
      )}
      {!cant && (st === 'accepted' || st === 'on_way') && (
        <div className="task-actions">
          <button type="button" className="btn primary big" disabled={busy} onClick={() => onAct(t.id, 'done')}>
            Done
          </button>
          <button type="button" className="btn big" disabled={busy} onClick={() => setCant(true)}>
            Can't
          </button>
        </div>
      )}
      {cant && open && (
        <div className="cant" role="group" aria-label="Why can't you?">
          <div className="muted small">Can't, because…</div>
          <div className="cant-reasons">
            {CANT_REASONS.map((r) => (
              <button
                key={r}
                type="button"
                className="btn"
                disabled={busy}
                onClick={() => {
                  onAct(t.id, 'decline', r)
                  setCant(false)
                }}
              >
                {r}
              </button>
            ))}
          </div>
          <button type="button" className="linkbtn small" onClick={() => setCant(false)}>
            Back
          </button>
        </div>
      )}
      {st === 'done' && (
        <div className="check ok">
          Checked at {(t.done ?? '–').slice(0, 5)}:
          {frame && (
            <span className="check-levels">
              walkway <LevelChip level={levelOf(frame.passage.los)} /> entrance <LevelChip level={levelOf(frame.entrance.los)} />
            </span>
          )}
        </div>
      )}
      {st === 'done' && frame && nextCheck(frame) && <div className="check amber">{nextCheck(frame)}</div>}
      {st === 'cant' && <div className="check amber">Can't{t.cant_reason ? `: ${t.cant_reason}` : ''}. The supervisor has been told.</div>}
    </div>
  )
}
