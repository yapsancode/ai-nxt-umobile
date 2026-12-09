import type { PlanRun } from '../../api/types'
import { lineWord } from '../../barriers'
import { EVENT_WORD, type PanelEdits, type PanelStart } from '../panelState'
import type { ChartMarker } from './chartData'

/** Things the owner changed or added, as marks on the time axis. */
export function markersFromEdits(edits: PanelEdits, start: PanelStart | null, mine: PlanRun, barriers: boolean): ChartMarker[] {
  const out: ChartMarker[] = []
  for (const ev of edits.events) out.push({ at_s: ev.at_s, label: EVENT_WORD[ev.kind] })
  if (start) {
    for (const c of start.checkouts) {
      const e = edits.checkouts[c.id]
      if (e && e.open !== undefined) out.push({ at_s: e.at_s, label: `${e.open ? 'Open' : 'Close'} ${c.label}` })
    }
    if (edits.line !== null && edits.line !== start.line) out.push({ at_s: edits.lineAt, label: `Line: ${lineWord(edits.line, barriers).toLowerCase()}` })
  }
  if (out.length === 0 && mine.action !== 'do_nothing' && mine.action_at_s !== null) out.push({ at_s: mine.action_at_s, label: 'Your change' })
  return out.sort((a, b) => a.at_s - b.at_s)
}
