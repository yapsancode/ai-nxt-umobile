import { useEffect, useRef, useState } from 'react'
import { api } from '../../api/client'
import { median } from '../../util'

/** Seconds since the last data arrived, and the median of the last 3 measured GET /api/health round trips (ms). */
export function useLiveLink(data: unknown): { ageS: number; ms: number | null } {
  const rx = useRef(performance.now())
  const [, tick] = useState(0)
  const [rtts, setRtts] = useState<number[]>([])
  useEffect(() => {
    rx.current = performance.now()
  }, [data])
  useEffect(() => {
    const id = window.setInterval(() => tick((n) => n + 1), 1000)
    return () => window.clearInterval(id)
  }, [])
  useEffect(() => {
    let dead = false
    let misses = 0
    const probe = async () => {
      try {
        const dt = await api.ping()
        misses = 0
        if (!dead) setRtts((a) => [...a, dt].slice(-3))
      } catch {
        // one lost packet keeps the last good median; three in a row clear it
        if (++misses >= 3 && !dead) setRtts([])
      }
    }
    void probe()
    const id = window.setInterval(probe, 5000)
    return () => {
      dead = true
      window.clearInterval(id)
    }
  }, [])
  const ms = median(rtts)
  return { ageS: Math.max(0, Math.floor((performance.now() - rx.current) / 1000)), ms }
}

/** Slim status row: ● Live + updated N s ago · M ms; amber when nothing has arrived for over 15 s. */
export function LiveRow({ data }: { data: unknown }) {
  const { ageS, ms } = useLiveLink(data)
  const stale = ageS > 15
  return (
    <div className="live-row" role="status">
      <span className={`zchip ${stale ? 'amber' : 'green'}`}>
        <i />
        {stale ? 'Last update ' + ageS + ' s ago, reconnecting' : 'Live'}
      </span>
      {!stale && (
        <span className="mono muted small">
          updated {ageS} s ago{ms !== null ? ` · ${Math.round(ms)} ms` : ''}
        </span>
      )}
    </div>
  )
}
