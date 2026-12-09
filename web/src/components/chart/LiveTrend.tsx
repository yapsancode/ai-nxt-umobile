import { useMemo } from 'react'
import type { Frame } from '../../api/types'
import { ChartModeToggle, FlowChart, useChartMode } from './FlowChart'
import { fromTrend } from './chartData'

/** The last 10 minutes of the live floor, drawn with the same chart as Simulate. */
export function LiveTrend({ trend }: { trend: Frame['trend'] }) {
  const [mode, setMode] = useChartMode()
  const run = useMemo(() => fromTrend(trend), [trend])
  return (
    <div className="card trendcard">
      <FlowChart
        after={run}
        mode={mode}
        xKind="ago"
        afterName="Live"
        title={<b>Last 10 minutes</b>}
        toggle={<ChartModeToggle mode={mode} onChange={setMode} />}
        minHeight={240}
      />
    </div>
  )
}
