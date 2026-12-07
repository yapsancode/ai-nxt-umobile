import { useEffect, useRef, useState } from 'react'
import type {
  DataKept,
  Evaluation,
  Frame,
  PlanRequest,
  PlanResult,
  HistoryEvent,
  Preset,
  Recommendation,
  ScenarioControls,
  ScenarioEvent,
  Settings,
  SettingsTest,
  Space,
  Task,
  WhatIf,
  WhatIfId,
} from './types'

async function http<T>(path: string, method = 'GET', body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  if (!res.ok) {
    let msg = ''
    try {
      msg = (await res.text()).slice(0, 300)
    } catch {
      /* ignore */
    }
    throw new Error(`${method} ${path} failed: ${res.status}${msg ? ' ' + msg : ''}`)
  }
  return (await res.json()) as T
}

export type ScenarioPatch = Partial<ScenarioControls> & { preset?: Preset; event?: ScenarioEvent; reset?: boolean }
export type SettingsPatch = Partial<Settings> & { api_key?: string }

export const api = {
  space: () => http<Space>('/api/space'),
  scenario: () => http<ScenarioControls>('/api/scenario'),
  setScenario: (p: ScenarioPatch) => http<ScenarioControls>('/api/scenario', 'POST', p),
  whatif: () => http<WhatIf>('/api/whatif'),
  recommend: () => http<Recommendation>('/api/recommend', 'POST', {}),
  dispatch: (action: WhatIfId) => http<Task>('/api/dispatch', 'POST', { action }),
  taskAct: (id: number, act: 'ack' | 'done' | 'decline') => http<Task>(`/api/tasks/${id}/${act}`, 'POST', {}),
  tasks: () => http<Task[]>('/api/tasks'),
  history: () => http<HistoryEvent[]>('/api/history'),
  evaluation: () => http<Evaluation>('/api/evaluation'),
  settings: () => http<Settings>('/api/settings'),
  saveSettings: (p: SettingsPatch) => http<Settings>('/api/settings', 'POST', p),
  testSettings: () => http<SettingsTest>('/api/settings/test', 'POST', {}),
  plan: (r: PlanRequest) => http<PlanResult>('/api/plan', 'POST', r),
  dataKept: () => http<DataKept>('/api/data-kept'),
}

export interface StreamState {
  frame: Frame | null
  online: boolean
}

/** Subscribes to the SSE stream; marks offline on error and retries every 3 s. */
export function useStream(): StreamState {
  const [frame, setFrame] = useState<Frame | null>(null)
  const [online, setOnline] = useState(false)
  const lastRef = useRef(0)

  useEffect(() => {
    let es: EventSource | null = null
    let retry: number | undefined
    let dead = false

    const connect = () => {
      if (dead) return
      es = new EventSource('/api/stream')
      es.addEventListener('frame', (ev) => {
        try {
          const f = JSON.parse((ev as MessageEvent<string>).data) as Frame
          lastRef.current = Date.now()
          setFrame(f)
          setOnline(true)
        } catch {
          /* ignore malformed frame */
        }
      })
      es.onerror = () => {
        setOnline(false)
        es?.close()
        es = null
        if (!dead) retry = window.setTimeout(connect, 3000)
      }
    }
    connect()

    // watchdog: a silent stream is treated as offline and reopened
    const dog = window.setInterval(() => {
      if (lastRef.current && Date.now() - lastRef.current > 8000 && es) {
        setOnline(false)
        es.close()
        es = null
        lastRef.current = 0
        connect()
      }
    }, 2000)

    return () => {
      dead = true
      es?.close()
      window.clearTimeout(retry)
      window.clearInterval(dog)
    }
  }, [])

  return { frame, online }
}
