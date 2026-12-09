import { useEffect, useRef, useState } from 'react'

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
    const probe = async () => {
      const t0 = performance.now()
      try {
        const r = await fetch('/api/health', { cache: 'no-store' })
        if (!r.ok) throw new Error(String(r.status))
        const dt = performance.now() - t0
        if (!dead) setRtts((a) => [...a, dt].slice(-3))
      } catch {
        if (!dead) setRtts([])
      }
    }
    void probe()
    const id = window.setInterval(probe, 5000)
    return () => {
      dead = true
      window.clearInterval(id)
    }
  }, [])
  const ms = rtts.length === 0 ? null : [...rtts].sort((a, b) => a - b)[Math.floor(rtts.length / 2)]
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
