// "Drafted from video" card in the editor's side panel: what was seen, what is assumed, what was measured.
import { useState } from 'react'
import type { VideoDraft } from '../../api/types/video'

const SRC = { seen: 'seen', assumed: 'assumed', hy4: 'AI' } as const

/** 'HY4 (WorkBuddy CLI)' for the CLI, 'HY4' for the TokenHub preset's models, otherwise 'AI (model)'. */
const tag = (f: { source: keyof typeof SRC; model?: string }) =>
  f.source !== 'hy4'
    ? SRC[f.source]
    : f.model?.includes('(WorkBuddy CLI)')
      ? 'HY4 (WorkBuddy CLI)'
      : !f.model || f.model.startsWith('hy4')
        ? 'HY4'
        : `AI (${f.model})`

export function VideoDraftCard({ draft, onDismiss }: { draft: VideoDraft; onDismiss: () => void }) {
  const [open, setOpen] = useState(true)
  const m = draft.measured
  const rows: [string, string, boolean][] = [
    ['People waiting', `${m.observed.people_waiting_mean} avg · ${m.observed.people_waiting_max} max`, true],
    ['Checkout busy', `${m.observed.checkout_busy_pct}%`, true],
    ['Cashiers on duty', String(m.observed.cashiers_on_duty), true],
    ['Time per customer', m.service_time.value_s !== null ? `${m.service_time.value_s} s` : '–', m.service_time.value_s !== null],
    ['Customers a minute', m.arrivals.value_per_min !== null ? String(Math.round(m.arrivals.value_per_min)) : '–', m.arrivals.value_per_min !== null],
    ['Walking speed', m.walk_speed.value_m_s !== null ? `${m.walk_speed.value_m_s} m/s` : '–', m.walk_speed.value_m_s !== null],
  ]
  const errors = draft.check?.errors ?? []
  return (
    <div className="fe-panel vd-card">
      <div className="vd-head">
        <b>Drafted from video</b>
        <span className="spacer" />
        <button type="button" className="linkbtn small" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
          {open ? 'Hide' : 'Show'}
        </button>
        <button type="button" className="fe-x" aria-label="Dismiss" onClick={onDismiss}>
          ×
        </button>
      </div>
      <p className="vd-warn">Sizes are estimated from people's height. Check them before saving.</p>
      {open && (
        <div className="vd-body">
          {errors.length > 0 && (
            <ul className="vd-list bad">
              {errors.map((e) => (
                <li key={e}>✗ {e}</li>
              ))}
            </ul>
          )}
          <h5>Found</h5>
          <ul className="vd-list">
            {draft.found.map((f, i) => (
              <li key={i}>
                <span className={`vd-tag vd-${f.source}`}>{tag(f)}</span> {f.what}
                {f.detail && <span className="vd-detail">{f.detail}</span>}
              </li>
            ))}
          </ul>
          {draft.assumptions.length > 0 && (
            <>
              <h5>Assumed</h5>
              <ul className="vd-list">
                {draft.assumptions.map((a) => (
                  <li key={a}>
                    <span className="vd-tag vd-assumed">assumed</span> {a}
                  </li>
                ))}
              </ul>
            </>
          )}
          <h5>Measured in the clip</h5>
          <table className="vd-tbl">
            <tbody>
              {rows.map(([k, v, ok]) => (
                <tr key={k}>
                  <td>{k}</td>
                  <td className="num">{v}</td>
                  <td className={`vd-m ${ok ? 'ok' : ''}`}>{ok ? 'measured' : 'not in clip'}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="fe-sub">{draft.privacy}</p>
        </div>
      )}
    </div>
  )
}
