// Compare fixes: the same customers, the same seed, one cheap move each. The numbers come from
// /api/plan (never typed here), and the cheapest option that meets the target is highlighted.
import { useEffect, useMemo, useState } from 'react'
import { api } from '../api/client'
import { WAGE_NOTE, staffCostText } from '../money'
import { mmss } from '../util'
import { isSelfService, type CheckoutState, type PlanRequest, type PlanResult, type TimedMove } from '../api/types'

export interface CompareFixesProps {
  /** The current Simulate request; every candidate starts from these same conditions. */
  base: PlanRequest | null
  checkouts: CheckoutState[]
}

interface Candidate {
  id: string
  label: string
  note: string
  moves?: TimedMove[]
  line?: PlanRequest['line']
  checkouts?: PlanRequest['checkouts']
}

interface Row {
  id: string
  label: string
  note: string
  staff: number
  wait_s: number
  blocked_min: number
  peak: number
  gave_up: number
  meets: boolean
  error?: string
}

const TARGET_WAIT_MIN = 3
const TARGET_BLOCKED_MIN = 1

function candidates(checkouts: CheckoutState[]): Candidate[] {
  const openStaffed = checkouts.find((c) => !isSelfService(c.kind) && c.open)
  const closedStaffed = checkouts.find((c) => !isSelfService(c.kind) && !c.open)
  const self = checkouts.some((c) => isSelfService(c.kind))
  const lane = openStaffed?.id ?? checkouts[0]?.id
  const out: Candidate[] = [
    { id: 'nothing', label: 'Do nothing', note: 'No extra staff' },
  ]
  if (lane) {
    out.push(
      { id: 'bagging', label: 'Bagging helper', note: `1 person at ${openStaffed?.label ?? lane} for 10 min`, moves: [{ at_s: 0, move: 'bagging_helper', lane_id: lane, minutes: 10 }] },
      { id: 'buster', label: 'Line-buster', note: '1 person scans ahead in the line for 10 min', moves: [{ at_s: 0, move: 'line_buster', lane_id: lane, minutes: 10 }] },
      { id: 'express', label: 'Express lane', note: `${openStaffed?.label ?? lane} takes small baskets only`, moves: [{ at_s: 0, move: 'express_lane', lane_id: lane, max_items: 8 }] },
    )
  }
  if (self) out.push({ id: 'self', label: 'Send to self-checkout', note: '1 helper guides people for 10 min', moves: [{ at_s: 0, move: 'to_self_checkout', minutes: 10 }] })
  if (closedStaffed) out.push({ id: 'borrow', label: 'Borrow staff', note: `Open ${closedStaffed.label} for 10 min`, moves: [{ at_s: 0, move: 'borrow_staff', lane_id: closedStaffed.id, minutes: 10 }] })
  out.push({ id: 'aisle', label: 'Move line into aisle', note: 'No extra staff', line: 'into_aisle' })
  return out
}

export function CompareFixes({ base, checkouts }: CompareFixesProps) {
  const [open, setOpen] = useState(false)
  const [rows, setRows] = useState<Row[] | null>(null)
  const [busy, setBusy] = useState(false)
  const list = useMemo(() => candidates(checkouts), [checkouts])
  const key = JSON.stringify(base)

  useEffect(() => {
    if (!open || !base) return
    let dead = false
    setBusy(true)
    setRows(null)
    // The server allows one plan per visitor at a time: run them one after another.
    void (async () => {
      const out: Row[] = []
      for (const c of list) {
        if (dead) return
        const req: PlanRequest = {
          ...base,
          // always reuse the same frozen copy; a fresh recopy per candidate would compare different crowds
          recopy: false,
          seed: 42,
          space_use: true,
          moves: c.moves ?? [],
          ...(c.line ? { line: c.line, line_at_s: 0 } : {}),
          ...(c.checkouts ? { checkouts: c.checkouts } : {}),
        }
        try {
          const r: PlanResult = await api.plan(req)
          const s = r.suggested.summary
          const staff = s.staff_cost_min ?? s.extra_staff_min
          const meets = s.avg_wait_s <= TARGET_WAIT_MIN * 60 && s.blocked_min <= TARGET_BLOCKED_MIN
          out.push({ id: c.id, label: c.label, note: c.note, staff, wait_s: s.avg_wait_s, blocked_min: s.blocked_min, peak: s.peak_queue, gave_up: s.gave_up, meets })
        } catch (e) {
          out.push({ id: c.id, label: c.label, note: c.note, staff: 0, wait_s: 0, blocked_min: 0, peak: 0, gave_up: 0, meets: false, error: e instanceof Error ? e.message : String(e) })
        }
        setRows([...out])
      }
      if (!dead) setBusy(false)
    })()
    return () => {
      dead = true
    }
    // key is the stable serialisation of base; list is derived from the checkouts
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, key])

  const cheapest = rows?.filter((r) => r.meets && !r.error).sort((a, b) => a.staff - b.staff)[0]?.id

  return (
    <div className="compare">
      <button type="button" className="btn small" onClick={() => setOpen((v) => !v)} aria-expanded={open}>
        {open ? 'Hide' : 'Compare fixes'} <span className="muted">· same customers, cheapest first</span>
      </button>
      {open && (
        <>
          <p className="muted small">
            Target: nobody waits more than {TARGET_WAIT_MIN} min and the walkway is blocked for at most {TARGET_BLOCKED_MIN} min. Staff cost is in staff-minutes and ringgit ({WAGE_NOTE}). Speed-ups for helpers are labelled assumptions.
          </p>
          {busy && <div className="muted small">Running {list.length} seeded simulations…</div>}
          {rows && (
            <div className="table-wrap">
              <table className="tbl compare-tbl">
                <thead>
                  <tr>
                    <th>Fix</th>
                    <th className="num" title="Staff-minutes used">Staff min</th>
                    <th className="num" title={`Staff-minutes at ${WAGE_NOTE}`}>Staff cost</th>
                    <th className="num">Avg wait</th>
                    <th className="num" title="Minutes the walkway was crowded or blocked">Blocked min</th>
                    <th className="num">Peak line</th>
                    <th className="num">Gave up</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((r) => (
                    <tr key={r.id} className={r.id === cheapest ? 'best' : ''}>
                      <td>
                        <b>{r.label}</b>
                        {r.id === cheapest && <span className="chip ok">Cheapest that meets it</span>}
                        <span className="muted small block">{r.error ?? r.note}</span>
                      </td>
                      <td className="num" data-label="Staff min">{r.error ? '—' : r.staff.toFixed(0)}</td>
                      <td className="num" data-label="Staff cost">{r.error ? '—' : staffCostText(r.staff)}</td>
                      <td className="num" data-label="Avg wait">{r.error ? '—' : mmss(r.wait_s)}</td>
                      <td className="num" data-label="Blocked min">{r.error ? '—' : r.blocked_min.toFixed(1)}</td>
                      <td className="num" data-label="Peak line">{r.error ? '—' : r.peak}</td>
                      <td className="num" data-label="Gave up">{r.error ? '—' : r.gave_up}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}
    </div>
  )
}
