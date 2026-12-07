import { useCallback, useEffect, useState } from 'react'
import { api } from '../api/client'
import type { Recommendation, Task, WhatIf, WhatIfId } from '../api/types'
import { Pill } from '../components/Widgets'
import { ACTION_LABEL, TONE_COLOR, losTone, mmss } from '../util'

const SOURCE: Record<Recommendation['source'], string> = {
  hy4: 'HY4',
  codebuddy: 'CodeBuddy',
  fallback: 'Fallback: simulator ranking',
}

export function Simulate() {
  const [w, setW] = useState<WhatIf | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)
  const [rec, setRec] = useState<Recommendation | null>(null)
  const [recErr, setRecErr] = useState<string | null>(null)
  const [recLoading, setRecLoading] = useState(false)
  const [sent, setSent] = useState<Task | null>(null)
  const [busy, setBusy] = useState<WhatIfId | null>(null)

  const load = useCallback(() => {
    setLoading(true)
    setErr(null)
    api
      .whatif()
      .then(setW)
      .catch((e: Error) => setErr(e.message))
      .finally(() => setLoading(false))
  }, [])
  useEffect(load, [load])

  const dispatch = (a: WhatIfId) => {
    setBusy(a)
    api
      .dispatch(a)
      .then((t) => {
        setSent(t)
        setErr(null)
      })
      .catch((e: Error) => setErr(e.message))
      .finally(() => setBusy(null))
  }

  const recommend = () => {
    setRecLoading(true)
    setRecErr(null)
    api
      .recommend()
      .then(setRec)
      .catch((e: Error) => setRecErr(e.message))
      .finally(() => setRecLoading(false))
  }

  return (
    <div className="page sim">
      <div className="page-head">
        <div>
          <div className="kicker">What if</div>
          <h1>Simulate responses</h1>
          <p className="muted">
            {w ? `Forked from the live floor and run ${Math.round(w.horizon_s / 60)} min ahead · computed in ${Math.round(w.computed_ms)} ms` : 'Forks the live floor and runs it ahead'}
          </p>
        </div>
        <button type="button" className="btn" onClick={load} disabled={loading}>
          {loading ? 'Running' : 'Refresh'}
        </button>
      </div>

      {sent && (
        <div className="flash block">
          Dispatched to floor team: {sent.title} (task #{sent.id}). <a href="#/floor">Open floor team view</a>
        </div>
      )}
      {err && <div className="err">{err}</div>}

      <div className="sim-grid">
        <div className="options">
          {!w && loading && Array.from({ length: 4 }).map((_, i) => <div key={i} className="card option skeleton" />)}
          {w?.options.map((o) => (
            <div key={o.id} className={`card option ${o.recommended ? 'rec' : ''} ${loading ? 'dim' : ''}`}>
              <div className="opt-head">
                <h3>{o.label}</h3>
                {o.recommended && <Pill tone="green">Recommended</Pill>}
              </div>
              <div className="opt-metrics">
                <div>
                  <span>Passage blocked</span>
                  <b>{mmss(o.blocked_s)}</b>
                  <small>m:ss at LOS D+</small>
                </div>
                <div>
                  <span>Avg wait</span>
                  <b>{mmss(o.avg_wait_s)}</b>
                  <small>m:ss</small>
                </div>
                <div>
                  <span>Peak queue</span>
                  <b>{o.peak_queue}</b>
                  <small>people</small>
                </div>
                <div>
                  <span>Passage LOS</span>
                  <b style={{ color: TONE_COLOR[losTone(o.passage_los)] }}>{o.passage_los}</b>
                  <small>worst</small>
                </div>
                <div>
                  <span>Entrance LOS</span>
                  <b style={{ color: TONE_COLOR[losTone(o.entrance_los)] }}>{o.entrance_los}</b>
                  <small>worst</small>
                </div>
                <div>
                  <span>Staff</span>
                  <b>{o.staff_delta > 0 ? `+${o.staff_delta}` : o.staff_delta}</b>
                  <small>people</small>
                </div>
              </div>
              <p className="note">{o.note}</p>
              <button type="button" className={`btn ${o.recommended ? 'primary' : ''}`} disabled={busy !== null || o.id === 'do_nothing'} onClick={() => dispatch(o.id)}>
                {busy === o.id ? 'Sending' : o.id === 'do_nothing' ? 'No action' : 'Dispatch'}
              </button>
            </div>
          ))}
        </div>

        <aside className="card rec-panel">
          <div className="kicker">AI recommendation</div>
          <h2>Get recommendation</h2>
          <p className="muted">HY4 recommends. The supervisor decides.</p>
          <button type="button" className="btn primary" onClick={recommend} disabled={recLoading}>
            {recLoading ? 'Asking' : 'Get recommendation'}
          </button>
          {recErr && <div className="err">{recErr}</div>}
          {rec && (
            <div className="rec-body">
              <div className="chips">
                <Pill tone={rec.source === 'fallback' ? 'amber' : 'neutral'}>{SOURCE[rec.source]}</Pill>
                {rec.model && <span className="chip mono">{rec.model}</span>}
                <span className="chip mono">{rec.latency_ms} ms</span>
                <span className="chip mono">confidence {Math.round(rec.confidence * 100)}%</span>
              </div>
              <h3>{rec.title}</h3>
              <p>{rec.reason}</p>
              <h4>Evidence</h4>
              <ul>{rec.evidence.map((e, i) => <li key={i}>{e}</li>)}</ul>
              {rec.caveats.length > 0 && (
                <>
                  <h4>Caveats</h4>
                  <ul className="amber-list">{rec.caveats.map((e, i) => <li key={i}>{e}</li>)}</ul>
                </>
              )}
              {rec.error && <div className="err">{rec.error}</div>}
              <button type="button" className="btn primary" disabled={busy !== null || rec.move === 'do_nothing'} onClick={() => dispatch(rec.move)}>
                Dispatch to floor team: {ACTION_LABEL[rec.move] ?? rec.move}
              </button>
            </div>
          )}
        </aside>
      </div>
      <p className="footer-note">Simulated from live counts. Supervisor decides.</p>
    </div>
  )
}
