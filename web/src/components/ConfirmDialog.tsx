import { useEffect, useRef, useState } from 'react'

/** What the dialog asks. `danger` marks an action that loses or deletes something. */
export interface ConfirmOpts {
  title: string
  body?: string
  confirm: string
  cancel?: string
  danger?: boolean
}

type Pending = ConfirmOpts & { resolve: (yes: boolean) => void }

let show: ((p: Pending) => void) | null = null

/**
 * Ask the person to confirm, in the app's own dialog (not the browser's pop-up box).
 * Resolves true on confirm, false on cancel, Esc or a tap outside.
 */
export function askConfirm(opts: ConfirmOpts): Promise<boolean> {
  return new Promise((resolve) => {
    // No host mounted (should not happen in the app): do not act on something nobody confirmed.
    if (!show) return resolve(false)
    show({ ...opts, resolve })
  })
}

/** Mounted once at the app root; draws the dialog for whichever `askConfirm` is waiting. */
export function ConfirmHost() {
  const [ask, setAsk] = useState<Pending | null>(null)
  const safe = useRef<HTMLButtonElement>(null)
  const go = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    show = (p) =>
      setAsk((prev) => {
        prev?.resolve(false) // a second question replaces the first, which counts as cancelled
        return p
      })
    return () => {
      show = null
    }
  }, [])

  useEffect(() => {
    if (!ask) return
    // Focus the safe choice for a destructive action, the action itself otherwise.
    ;(ask.danger ? safe : go).current?.focus()
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        ask.resolve(false)
        setAsk(null)
      }
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [ask])

  if (!ask) return null
  const answer = (yes: boolean) => {
    ask.resolve(yes)
    setAsk(null)
  }
  return (
    <div className="confirm-scrim" onMouseDown={(e) => e.target === e.currentTarget && answer(false)}>
      <div className="confirm card" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" aria-describedby={ask.body ? 'confirm-body' : undefined}>
        <h3 id="confirm-title">{ask.title}</h3>
        {ask.body && <p id="confirm-body">{ask.body}</p>}
        <div className="confirm-btns">
          <button ref={safe} type="button" className="btn" onClick={() => answer(false)}>
            {ask.cancel ?? 'Cancel'}
          </button>
          <button ref={go} type="button" className={`btn ${ask.danger ? 'danger' : 'primary'}`} onClick={() => answer(true)}>
            {ask.confirm}
          </button>
        </div>
      </div>
    </div>
  )
}
