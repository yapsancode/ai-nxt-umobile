// Must be first: it installs an rAF fallback before React Three Fiber captures rAF at import time.
import './raf'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { initBackend } from './api/client'
import { App } from './App'
import './styles.css'

const root = createRoot(document.getElementById('root')!)
root.render(<div className="join-wrap"><div className="muted">Loading</div></div>)

// a Flowline server if this page is served by one, else the in-browser engine (solo)
initBackend()
  .catch(() => 'failed' as const)
  .then((mode) =>
    root.render(
      mode === 'failed' ? (
        <div className="join-wrap">
          <div className="notice">Could not start the simulator in this browser. Try a recent Chrome, Edge or Safari.</div>
        </div>
      ) : (
        <StrictMode>
          <App />
        </StrictMode>
      ),
    ),
  )
