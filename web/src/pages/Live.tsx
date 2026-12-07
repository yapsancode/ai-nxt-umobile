import { useState } from 'react'
import { FloorPlan, Legend, type Layers } from '../components/FloorPlan'
import { ScenarioLab } from '../components/ScenarioLab'
import { AlertCard, DataKept, ForecastLine, History, Measures, RecordsTable, Trend } from '../components/Widgets'
import { useApp } from '../util'

const LAYER_LABEL: [keyof Layers, string][] = [
  ['zones', 'Zones'],
  ['people', 'People'],
  ['heat', 'Heat'],
  ['cameras', 'Cameras'],
]

export function Live() {
  const { frame, space, online } = useApp()
  const [layers, setLayers] = useState<Layers>({ zones: true, people: true, heat: true, cameras: false })

  return (
    <div className="live">
      <div className="live-main">
        <div className="card plan-card">
          <div className="plan-head">
            <div>
              <div className="kicker">Plan view</div>
              <h1>{space?.name ?? 'Floor plan'}</h1>
            </div>
            <div className="seg" role="group" aria-label="Layers">
              {LAYER_LABEL.map(([k, t]) => (
                <button key={k} type="button" className={layers[k] ? 'on' : ''} aria-pressed={layers[k]} onClick={() => setLayers({ ...layers, [k]: !layers[k] })}>
                  {t}
                </button>
              ))}
            </div>
          </div>
          <div className="plan-wrap">
            {space ? <FloorPlan space={space} frame={frame} layers={layers} /> : <div className="empty">{online ? 'Loading floor plan' : 'Waiting for server'}</div>}
            {frame?.scenario && <span className="plan-badge pill amber">SCENARIO</span>}
            {space?.assumed_dimensions && (
              <span className="plan-note">Dimensions assumed: {space.width_m} × {space.depth_m} m</span>
            )}
          </div>
          <Legend />
        </div>

        {frame ? (
          <>
            <div className="below">
              <AlertCard alert={frame.alert} />
              <div className="stack">
                <Measures frame={frame} space={space} />
                <ForecastLine frame={frame} />
              </div>
            </div>
            <Trend trend={frame.trend} />
            <RecordsTable records={frame.records} />
          </>
        ) : (
          <div className="card empty">{online ? 'Waiting for first frame' : 'Server offline. Retrying'}</div>
        )}
        <History online={online} />
        <DataKept />
      </div>
      <ScenarioLab frame={frame} online={online} />
    </div>
  )
}
