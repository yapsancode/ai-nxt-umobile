import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useTheme } from '../../theme'
import { mmss } from '../../util'
import { LEVEL_WORD } from '../../util'
import {
  LOS_BANDS,
  blockedRanges,
  isBlocked,
  minuteTicks,
  nearest,
  niceAxis,
  type ChartMarker,
  type ChartRun,
  type ClearInfo,
} from './chartData'

export type ChartMode = 'simple' | 'detailed'
const KEY = 'flowline.chart.mode'

/** Simple or detailed, remembered on this device. */
export function useChartMode(): [ChartMode, (m: ChartMode) => void] {
  const [mode, setMode] = useState<ChartMode>(() => {
    try {
      return window.localStorage.getItem(KEY) === 'detailed' ? 'detailed' : 'simple'
    } catch {
      return 'simple'
    }
  })
  const set = useCallback((m: ChartMode) => {
    setMode(m)
    try {
      window.localStorage.setItem(KEY, m)
    } catch {
      /* private mode: keep going */
    }
  }, [])
  return [mode, set]
}

export function ChartModeToggle({ mode, onChange }: { mode: ChartMode; onChange: (m: ChartMode) => void }) {
  return (
    <div className="seg" role="group" aria-label="Graph detail">
      <button type="button" className={mode === 'simple' ? 'on' : ''} aria-pressed={mode === 'simple'} onClick={() => onChange('simple')}>
        Simple
      </button>
      <button type="button" className={mode === 'detailed' ? 'on' : ''} aria-pressed={mode === 'detailed'} onClick={() => onChange('detailed')}>
        Detailed
      </button>
    </div>
  )
}

export interface FlowChartProps {
  /** The run drawn solid (After / live). */
  after: ChartRun
  /** The run drawn dashed (Before). */
  before?: ChartRun | null
  /** When the walkway stops being crowded in `after`. */
  clear?: ClearInfo | null
  markers?: ChartMarker[]
  mode: ChartMode
  /** Playhead, seconds from the start; omit for none. */
  pos?: number
  onSeek?: (t: number) => void
  /** 'elapsed': minutes from the start. 'ago': minutes before now (live trend). */
  xKind?: 'elapsed' | 'ago' | 'clock'
  /** xKind 'clock': seconds of the day at t = 0, so the axis reads as clock time. */
  clockBase?: number
  /** Live graph: seconds where "now" is. Left of it is drawn solid (measured), right of it dashed and lighter (forecast). */
  nowAt?: number
  /** Live graph: a thin line in the walkway panel (people/m²), e.g. the alert grade. */
  densityRef?: { value: number; label: string }
  /** extra legend entries after the standard ones */
  legendExtra?: ReactNode
  startClock?: string
  /** names shown in the tooltip */
  afterName?: string
  beforeName?: string
  /** header content left of the toggle */
  title?: ReactNode
  toggle?: ReactNode
  minHeight?: number
}

/** Split a run at "now": the part up to it, and the part from it on. Both include the point at now. */
function splitRun(run: ChartRun, nowAt: number | undefined): [ChartRun, ChartRun | null] {
  if (nowAt === undefined) return [run, null]
  return [{ ...run, points: run.points.filter((p) => p.t <= nowAt) }, { ...run, points: run.points.filter((p) => p.t >= nowAt) }]
}

function linePath(run: ChartRun, x: (t: number) => number, y: (p: ChartRun['points'][number]) => number): string {
  return run.points.map((p, i) => `${i ? 'L' : 'M'}${x(p.t).toFixed(1)},${y(p).toFixed(1)}`).join(' ')
}

export function FlowChart(props: FlowChartProps) {
  const { after, before = null, clear = null, markers = [], mode, pos, onSeek, xKind = 'elapsed', startClock, afterName = 'After', beforeName = 'Before', nowAt, clockBase = 0, densityRef } = props
  const P = useTheme().palette
  const wrap = useRef<HTMLDivElement | null>(null)
  const [size, setSize] = useState({ w: 640, h: 300 })
  const [hover, setHover] = useState<number | null>(null)
  const dragging = useRef(false)

  useEffect(() => {
    const el = wrap.current
    if (!el) return
    const read = () => setSize({ w: Math.max(260, Math.floor(el.clientWidth)), h: Math.max(props.minHeight ?? 150, Math.floor(el.clientHeight)) })
    const ro = new ResizeObserver(read)
    ro.observe(el)
    read()
    return () => ro.disconnect()
  }, [props.minHeight])

  const det = mode === 'detailed'
  const { w, h } = size
  const narrow = w < 420
  const L = narrow ? 46 : 56
  const R = det ? (narrow ? 40 : 60) : 16
  const hasMarks = markers.length > 0
  const T = 12 + (hasMarks ? 26 : 0)
  const B = 40
  const GAP = 34
  const pw = w - L - R
  const inner = Math.max(60, h - T - B)
  const hTop = det ? Math.round((inner - GAP) * 0.62) : inner
  const hBot = det ? inner - GAP - hTop : 0
  const botY0 = T + hTop + GAP
  const plotBottom = T + inner

  const tMax = Math.max(1, after.points.length > 0 ? after.points[after.points.length - 1].t : 1)
  const x = useCallback((t: number) => L + (t / tMax) * pw, [tMax, pw])

  const all = before ? [after, before] : [after]
  const maxQ = Math.max(1, ...all.flatMap((r) => r.points.map((p) => p.queue)))
  const qAxis = niceAxis(maxQ * 1.08, 4, 4)
  const hasWait = after.points.some((p) => p.wait_s !== null)
  const maxWaitMin = Math.max(0.5, ...all.flatMap((r) => r.points.map((p) => (p.wait_s ?? 0) / 60)))
  const wAxis = niceAxis(maxWaitMin * 1.08, 1, 4)
  const maxD = Math.max(0.5, ...all.flatMap((r) => r.points.map((p) => p.density)))
  const dAxis = niceAxis(maxD * 1.1, 1.2, 4)
  const yq = (v: number) => T + (1 - v / qAxis.max) * hTop
  const yw = (v: number) => T + (1 - v / wAxis.max) * hTop
  const yd = (v: number) => botY0 + (1 - v / dAxis.max) * hBot

  // ticks as {minute from the start, label}; 'ago' counts back from the right edge
  const ticks = useMemo(() => {
    if (xKind === 'clock') {
      const step = [5, 10, 15, 30].find((k) => tMax / 60 / k <= 9) ?? 60
      const first = Math.ceil(clockBase / 60 / step) * step
      const out: { m: number; label: string }[] = []
      for (let c = first; c * 60 <= clockBase + tMax + 1e-6; c += step) out.push({ m: c - clockBase / 60, label: `${String(Math.floor(c / 60) % 24).padStart(2, '0')}:${String(c % 60).padStart(2, '0')}` })
      return out
    }
    const k = minuteTicks(tMax)
    return xKind === 'ago' ? k.map((a) => ({ m: tMax / 60 - a, label: a === 0 ? 'now' : `−${a}` })) : k.map((m) => ({ m, label: String(m) }))
  }, [tMax, xKind, clockBase])

  const blocked = useMemo(() => blockedRanges(after), [after])
  const blockedBefore = useMemo(() => (before ? blockedRanges(before) : []), [before])

  // peak of the line (detailed)
  let peakI = 0
  after.points.forEach((p, i) => {
    if (p.queue > after.points[peakI].queue) peakI = i
  })
  const peak = after.points[peakI]
  const peakW = peak ? `Peak ${peak.queue} people · ${peak.clock}`.length * 6.6 : 0
  const peakFlip = peak ? x(peak.t) + 9 + peakW > w - 4 : false

  const seekFromEvent = (e: React.PointerEvent<SVGSVGElement>) => {
    const r = e.currentTarget.getBoundingClientRect()
    const t = Math.max(0, Math.min(tMax, ((e.clientX - r.left - L) / pw) * tMax))
    return t
  }
  const hoverI = hover !== null ? nearest(after.points, hover) : null
  const hp = hoverI !== null ? after.points[hoverI] : null
  const hb = hover !== null && before ? before.points[nearest(before.points, hover)] : null

  const lineW = 2.2
  const [afterNow, afterFc] = splitRun(after, nowAt)
  const axisText = { fill: P.sub, fontFamily: 'IBM Plex Mono, ui-monospace, monospace', fontSize: 11 }
  const titleText = { fill: P.sub, fontFamily: 'Inter, system-ui, sans-serif', fontSize: 11.5 }
  const halo = { stroke: P.halo, strokeWidth: 3, paintOrder: 'stroke' as const, strokeLinejoin: 'round' as const }

  // chips for event markers, staggered over two rows so they do not collide
  const markXs = markers.map((m) => ({ ...m, px: x(Math.min(tMax, m.at_s)) }))

  const clearX = clear && clear.at_s !== null && clear.at_s > 0 ? x(Math.min(tMax, clear.at_s)) : null
  const clearText = clear?.clock ? `Clears at ${clear.clock}` : clear && clear.at_s !== null ? `Clears at ${mmss(clear.at_s)}` : ''

  return (
    <div className="flowchart">
      {(props.title || props.toggle) && (
        <div className="fc-head">
          <div className="fc-title">{props.title}</div>
          {props.toggle}
        </div>
      )}
      <div className="fc-wrap" ref={wrap}>
        <svg
          width={w}
          height={h}
          viewBox={`0 0 ${w} ${h}`}
          role="slider"
          tabIndex={onSeek ? 0 : -1}
          aria-label="Graph over time. Arrow keys move the time."
          aria-valuemin={0}
          aria-valuemax={Math.round(tMax)}
          aria-valuenow={Math.round(pos ?? 0)}
          aria-valuetext={`${mmss(pos ?? 0)} from the start`}
          onPointerMove={(e) => {
            const t = seekFromEvent(e)
            setHover(t)
            if (dragging.current) onSeek?.(t)
          }}
          onPointerLeave={() => !dragging.current && setHover(null)}
          onPointerDown={(e) => {
            if (!onSeek) return
            dragging.current = true
            e.currentTarget.setPointerCapture(e.pointerId)
            onSeek(seekFromEvent(e))
          }}
          onPointerUp={(e) => {
            dragging.current = false
            e.currentTarget.releasePointerCapture(e.pointerId)
          }}
          onKeyDown={(e) => {
            if (!onSeek) return
            const step = e.shiftKey ? 60 : 10
            if (e.key === 'ArrowRight') onSeek(Math.min(tMax, (pos ?? 0) + step))
            else if (e.key === 'ArrowLeft') onSeek(Math.max(0, (pos ?? 0) - step))
          }}
        >
          {nowAt !== undefined && <rect x={x(nowAt)} y={T} width={Math.max(0, L + pw - x(nowAt))} height={inner} fill={P.ink} fillOpacity={0.045} />}
          {/* walkway blocked band (After), full height of both panels */}
          {blocked.map(([a, b], i) => (
            <rect key={`b${i}`} x={x(a)} y={T} width={Math.max(2, x(b) - x(a))} height={inner} fill={P.red} fillOpacity={0.14} />
          ))}
          {blocked.length > 0 &&
            (() => {
              const [a, b] = blocked.reduce((m, r) => (r[1] - r[0] > m[1] - m[0] ? r : m), blocked[0])
              const wpx = x(b) - x(a)
              return wpx > 96 ? (
                <text x={x(a) + 6} y={T + 14} fill={P.red} fontFamily="Inter, system-ui, sans-serif" fontSize={12} fontWeight={600} {...halo}>
                  Walkway blocked
                </text>
              ) : null
            })()}
          {/* Before: dashed red bracket along the top edge */}
          {blockedBefore.map(([a, b], i) => (
            <line key={`bb${i}`} x1={x(a)} x2={x(b)} y1={T + 3} y2={T + 3} stroke={P.red} strokeWidth={2} strokeDasharray="5 3" strokeOpacity={0.9} />
          ))}

          {/* top panel: people in line (+ wait on the right when detailed) */}
          {qAxis.ticks.map((v) => (
            <g key={`q${v}`}>
              <line x1={L} x2={L + pw} y1={yq(v)} y2={yq(v)} stroke={P.grid} strokeWidth={1} />
              <text x={L - 8} y={yq(v) + 4} textAnchor="end" {...axisText}>
                {v}
              </text>
            </g>
          ))}
          <text transform={`translate(13 ${T + hTop / 2}) rotate(-90)`} textAnchor="middle" {...titleText}>
            People in line
          </text>
          {det && hasWait && (
            <>
              {wAxis.ticks.map((v) => (
                <text key={`w${v}`} x={L + pw + 8} y={yw(v) + 4} {...axisText}>
                  {v}
                </text>
              ))}
              <text transform={`translate(${w - 8} ${T + hTop / 2}) rotate(90)`} textAnchor="middle" {...titleText}>
                Wait (min)
              </text>
            </>
          )}

          {/* bottom panel: walkway density with the A–F grades (detailed) */}
          {det && (
            <g>
              {LOS_BANDS.map((b) => {
                const lo = Math.min(b.from, dAxis.max)
                const hi = Math.min(b.to, dAxis.max)
                if (hi <= lo) return null
                const tone = b.l <= 'B' ? P.link : b.l === 'C' ? P.amber : b.l === 'D' ? P.amber : P.red
                const op = b.l <= 'B' ? 0.05 : b.l === 'C' ? 0.08 : b.l === 'D' ? 0.16 : 0.2
                return (
                  <g key={b.l}>
                    <rect x={L} y={yd(hi)} width={pw} height={yd(lo) - yd(hi)} fill={tone} fillOpacity={op} />
                    {yd(lo) - yd(hi) >= 12 && (
                      <text x={L + pw + 8} y={(yd(lo) + yd(hi)) / 2 + 4} {...axisText} fontWeight={600}>
                        {b.l}
                      </text>
                    )}
                  </g>
                )
              })}
              {dAxis.ticks.map((v) => (
                <g key={`d${v}`}>
                  <line x1={L} x2={L + pw} y1={yd(v)} y2={yd(v)} stroke={P.grid} strokeWidth={1} />
                  <text x={L - 8} y={yd(v) + 4} textAnchor="end" {...axisText}>
                    {v}
                  </text>
                </g>
              ))}
              <text transform={`translate(13 ${botY0 + hBot / 2}) rotate(-90)`} textAnchor="middle" {...titleText}>
                Walkway (people/m²)
              </text>
              <text x={L + pw + 8} y={botY0 - 8} {...titleText} fontSize={10.5}>
                Grade
              </text>
            </g>
          )}

          {/* x axis */}
          <line x1={L} x2={L + pw} y1={plotBottom} y2={plotBottom} stroke={P.tick} strokeWidth={1} />
          {ticks.map((tk) => (
            <g key={`x${tk.label}`}>
              <line x1={x(tk.m * 60)} x2={x(tk.m * 60)} y1={plotBottom} y2={plotBottom + 4} stroke={P.tick} />
              <text x={x(tk.m * 60)} y={plotBottom + 17} textAnchor="middle" {...axisText}>
                {tk.label}
              </text>
            </g>
          ))}
          <text x={L + pw / 2} y={h - 5} textAnchor="middle" {...titleText}>
            {xKind === 'clock' ? 'Clock time (floor clock)' : xKind === 'ago' ? 'Minutes ago (now on the right)' : `Minutes from the start${startClock ? ` (0 = ${startClock})` : ''}`}
          </text>

          {/* clears at */}
          {clearX !== null && (
            <g>
              <line x1={clearX} x2={clearX} y1={T} y2={plotBottom} stroke={P.green} strokeWidth={1.5} strokeDasharray="5 3" />
              <g transform={`translate(${Math.min(clearX + 6, L + pw - 112)} ${T + 8})`}>
                <rect width={110} height={22} rx={6} fill={P.halo} stroke={P.green} strokeWidth={1} />
                <text x={8} y={15} fill={P.green} fontFamily="Inter, system-ui, sans-serif" fontSize={12} fontWeight={600}>
                  {clearText}
                </text>
              </g>
            </g>
          )}
          {clear && clear.never_crowded && (
            <text x={L + pw - 6} y={T + 16} textAnchor="end" fill={P.green} fontFamily="Inter, system-ui, sans-serif" fontSize={12} fontWeight={600} {...halo}>
              Walkway never crowded
            </text>
          )}
          {clear && clear.at_s === null && blocked.length > 0 && (
            <text x={L + pw - 6} y={T + hTop - 8} textAnchor="end" fill={P.red} fontFamily="Inter, system-ui, sans-serif" fontSize={12} fontWeight={600} {...halo}>
              Still blocked at the end
            </text>
          )}

          {/* lines: Before dashed, After solid */}
          {before && (
            <>
              <path d={linePath(before, x, (p) => yq(p.queue))} fill="none" stroke={P.link} strokeWidth={1.8} strokeDasharray="6 4" strokeOpacity={0.85} strokeLinejoin="round" />
              {det && hasWait && <path d={linePath(before, x, (p) => yw((p.wait_s ?? 0) / 60))} fill="none" stroke={P.ink} strokeWidth={1.4} strokeDasharray="3 4" strokeOpacity={0.6} />}
              {det && <path d={linePath(before, x, (p) => yd(p.density))} fill="none" stroke={P.ink} strokeWidth={1.4} strokeDasharray="6 4" strokeOpacity={0.6} />}
            </>
          )}
          {det && hasWait && <path d={linePath(after, x, (p) => yw((p.wait_s ?? 0) / 60))} fill="none" stroke={P.ink} strokeWidth={1.6} strokeOpacity={0.85} strokeLinejoin="round" />}
          {det && <path d={linePath(afterNow, x, (p) => yd(p.density))} fill="none" stroke={P.ink} strokeWidth={1.8} strokeLinejoin="round" />}
          {det && afterFc && <path d={linePath(afterFc, x, (p) => yd(p.density))} fill="none" stroke={P.ink} strokeWidth={1.6} strokeDasharray="5 4" strokeOpacity={0.55} strokeLinejoin="round" />}
          <path d={linePath(afterNow, x, (p) => yq(p.queue))} fill="none" stroke={P.link} strokeWidth={lineW} strokeLinejoin="round" />
          {afterFc && <path d={linePath(afterFc, x, (p) => yq(p.queue))} fill="none" stroke={P.link} strokeWidth={lineW} strokeDasharray="6 4" strokeOpacity={0.6} strokeLinejoin="round" />}
          {nowAt !== undefined && (
            <g pointerEvents="none">
              <line x1={x(nowAt)} x2={x(nowAt)} y1={T} y2={plotBottom} stroke={P.ink} strokeWidth={1.2} strokeOpacity={0.8} />
              <text x={x(nowAt) - 5} y={T + 11} textAnchor="end" {...axisText} {...halo}>
                now
              </text>
              <text x={x(nowAt) + 5} y={T + 11} {...axisText} {...halo}>
                forecast →
              </text>
            </g>
          )}
          {det && densityRef && densityRef.value <= dAxis.max && (
            <g pointerEvents="none">
              <line x1={L} x2={L + pw} y1={yd(densityRef.value)} y2={yd(densityRef.value)} stroke={P.red} strokeWidth={1} strokeOpacity={0.9} />
              <text x={L + 4} y={yd(densityRef.value) - 3} fill={P.red} fontFamily="IBM Plex Mono, ui-monospace, monospace" fontSize={10} {...halo}>
                {densityRef.label}
              </text>
            </g>
          )}

          {/* peak (detailed) */}
          {det && peak && peak.queue > 0 && (
            <g>
              <circle cx={x(peak.t)} cy={yq(peak.queue)} r={5} fill={P.halo} stroke={P.link} strokeWidth={2} />
              <text
                x={peakFlip ? Math.max(4 + peakW, x(peak.t) - 9) : x(peak.t) + 9}
                y={yq(peak.queue) - 8}
                textAnchor={peakFlip ? 'end' : 'start'}
                fill={P.ink}
                fontFamily="Inter, system-ui, sans-serif"
                fontSize={12}
                fontWeight={600}
                {...halo}
              >
                Peak {peak.queue} people · {peak.clock}
              </text>
            </g>
          )}

          {/* event markers */}
          {markXs.map((m, i) => (
            <g key={`m${i}`}>
              <line x1={m.px} x2={m.px} y1={T - 6} y2={plotBottom} stroke={P.ink} strokeOpacity={0.55} strokeDasharray="2 3" />
              <path d={`M${m.px - 5},${T - 12 - (i % 2) * 13} h10 l-5,8 z`} fill={P.ink} fillOpacity={0.9} transform={`translate(0 ${(i % 2) * 0})`} />
              <text
                x={m.px + (m.px > L + pw - 150 ? -8 : 8)}
                y={T - 5 - (i % 2) * 13}
                textAnchor={m.px > L + pw - 150 ? 'end' : 'start'}
                fill={P.ink}
                fontFamily="Inter, system-ui, sans-serif"
                fontSize={11.5}
              >
                {m.label}
              </text>
            </g>
          ))}

          {/* hover crosshair + playhead */}
          {hp && (
            <g pointerEvents="none">
              <line x1={x(hp.t)} x2={x(hp.t)} y1={T} y2={plotBottom} stroke={P.sub} strokeWidth={1} />
              <circle cx={x(hp.t)} cy={yq(hp.queue)} r={3.5} fill={P.link} />
              {hb && before && <circle cx={x(hb.t)} cy={yq(hb.queue)} r={3.5} fill="none" stroke={P.link} strokeWidth={1.5} />}
            </g>
          )}
          {pos !== undefined && (
            <g pointerEvents="none">
              <line x1={x(Math.min(tMax, pos))} x2={x(Math.min(tMax, pos))} y1={T} y2={plotBottom} stroke={P.ink} strokeWidth={1.6} />
              <rect x={x(Math.min(tMax, pos)) - 4} y={plotBottom - 1} width={8} height={6} rx={2} fill={P.ink} />
            </g>
          )}
        </svg>

        {hp && (
          <div className="fc-tip" style={{ left: x(hp.t) > w * 0.62 ? undefined : x(hp.t) + 14, right: x(hp.t) > w * 0.62 ? w - x(hp.t) + 14 : undefined, top: T + 4 }} role="status">
            <div className="fc-tip-h mono">
              {hp.clock} · {xKind === 'clock' ? (nowAt !== undefined && hp.t > nowAt ? 'forecast' : 'measured') : xKind === 'ago' ? `${mmss(tMax - hp.t)} ago` : `minute ${Math.floor(hp.t / 60)}:${String(Math.round(hp.t % 60)).padStart(2, '0')}`}
            </div>
            <table>
              <thead>
                <tr>
                  <th />
                  {hb && <th>{beforeName}</th>}
                  <th>{before ? afterName : ''}</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td>In line</td>
                  {hb && <td>{hb.queue}</td>}
                  <td>{hp.queue}</td>
                </tr>
                {hp.wait_s !== null && (
                  <tr>
                    <td>Wait</td>
                    {hb && <td>{mmss(hb.wait_s ?? 0)}</td>}
                    <td>{mmss(hp.wait_s)}</td>
                  </tr>
                )}
                <tr>
                  <td>Walkway</td>
                  {hb && <td>{hb.density.toFixed(2)}</td>}
                  <td>{hp.density.toFixed(2)}</td>
                </tr>
                <tr>
                  <td />
                  {hb && <td className={isBlocked(hb.level) ? 'bad' : ''}>{LEVEL_WORD[hb.level].toLowerCase()}</td>}
                  <td className={isBlocked(hp.level) ? 'bad' : ''}>{LEVEL_WORD[hp.level].toLowerCase()}</td>
                </tr>
              </tbody>
            </table>
            <div className="fc-tip-u mono">people · min:sec · people/m²</div>
          </div>
        )}
      </div>
      <div className="fc-legend">
        {before && (
          <span>
            <i className="ln dash" />
            {beforeName}
          </span>
        )}
        <span>
          <i className="ln" />
          {afterName}
        </span>
        <span>
          <i className="sw blue" />
          People in line
        </span>
        {det && hasWait && (
          <span>
            <i className="sw white" />
            Wait
          </span>
        )}
        {det && (
          <span>
            <i className="sw white thin" />
            Walkway
          </span>
        )}
        <span>
          <i className="sw red" />
          Walkway blocked
        </span>
        {markers.length > 0 && (
          <span>
            <i className="mk" />
            Event
          </span>
        )}
        {props.legendExtra}
      </div>
    </div>
  )
}
