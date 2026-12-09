import { useVenue } from '../../util'
import { venueText } from '../../venueWords'
import { STEPS, setGuided, useGuided } from './guidedStore'

/** Slim strip under the top bar: 1 Watch · 2 Spot · 3 Test · 4 Send · 5 Verify, current step lit, one plain sentence. */
export function GuidedStrip() {
  const g = useGuided()
  const vw = useVenue()
  if (!g.running && !g.finished) return null
  const cur = Math.max(0, g.step)
  return (
    <div className="guided-strip" role="status" aria-live="polite">
      <ol className="gs-steps">
        {STEPS.map((s, i) => (
          <li key={s.name} className={i === cur ? 'on' : i < cur || g.finished ? 'past' : ''} aria-current={i === cur ? 'step' : undefined}>
            <span className="gs-n mono">{i + 1}</span>
            {s.name}
          </li>
        ))}
      </ol>
      <span className="gs-line">{g.error ?? (g.finished ? 'That was the guided run. The floor keeps running; the numbers came from the simulator.' : venueText(STEPS[cur].line, vw))}</span>
      <span className="gs-note mono">Guided run · scripted demo · SCENARIO</span>
      {g.finished && !g.running && (
        <button type="button" className="btn small" onClick={() => setGuided({ finished: false, step: -1, error: null })}>
          Close
        </button>
      )}
    </div>
  )
}
