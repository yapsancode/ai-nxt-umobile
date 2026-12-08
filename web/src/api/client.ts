import { useEffect, useRef, useState } from 'react'
import type {
  DataKept,
  Evaluation,
  Frame,
  Health,
  Me,
  Role,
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

/** An API failure with its HTTP status, so pages can react to 401/403/429. */
export class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

export const UNAUTH_EVENT = 'flowline:unauth'
const PIN_KEY = 'flowline_admin_pin'

/** The admin PIN lives in sessionStorage only (gone when the tab closes). */
export const adminPin = {
  get: () => {
    try {
      return window.sessionStorage.getItem(PIN_KEY) ?? ''
    } catch {
      return ''
    }
  },
  set: (v: string) => {
    try {
      if (v) window.sessionStorage.setItem(PIN_KEY, v)
      else window.sessionStorage.removeItem(PIN_KEY)
    } catch {
      /* private mode: keep going without storage */
    }
  },
}

async function http<T>(path: string, method = 'GET', body?: unknown): Promise<T> {
  const headers: Record<string, string> = {}
  if (body !== undefined) headers['Content-Type'] = 'application/json'
  const pin = path.startsWith('/api/settings') ? adminPin.get() : ''
  if (pin) headers['X-Admin-Pin'] = pin
  const res = await fetch(path, {
    method,
    headers,
    credentials: 'same-origin',
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  if (!res.ok) {
    let msg = ''
    try {
      msg = (await res.text()).slice(0, 300)
    } catch {
      /* ignore */
    }
    let said = ''
    try {
      said = (JSON.parse(msg) as { error?: string }).error ?? ''
    } catch {
      /* not JSON */
    }
    if (res.status === 401 && path !== '/api/me' && path !== '/api/join') window.dispatchEvent(new Event(UNAUTH_EVENT))
    if (res.status === 429) throw new ApiError(429, 'Busy, try again in a moment')
    if (res.status === 403) throw new ApiError(403, said || 'Manager only')
    if (res.status === 401) throw new ApiError(401, said || 'join required')
    throw new ApiError(res.status, `${method} ${path} failed: ${res.status}${msg ? ' ' + msg : ''}`)
  }
  return (await res.json()) as T
}

const sleep = (ms: number) => new Promise((r) => window.setTimeout(r, ms))

/** The planner allows one run per visitor at a time: a 429 means our previous run is finishing, so wait and retry. */
async function planWithRetry(r: PlanRequest): Promise<PlanResult> {
  for (let i = 0; ; i++) {
    try {
      return await http<PlanResult>('/api/plan', 'POST', r)
    } catch (e) {
      if (!(e instanceof ApiError && e.status === 429) || i >= 4) throw e
      await sleep(1200)
    }
  }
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
  plan: (r: PlanRequest) => planWithRetry(r),
  health: () => http<Health>('/api/health'),
  me: () => http<Me>('/api/me'),
  join: (code: string, name: string, role: Role) => http<Me>('/api/join', 'POST', { code, name, role }),
  leave: () => http<{ ok: boolean }>('/api/leave', 'POST', {}),
  dataKept: () => http<DataKept>('/api/data-kept'),
}

export interface StreamState {
  frame: Frame | null
  online: boolean
}

/** Subscribes to the SSE stream; marks offline on error and retries every 5 s. A stream that ends because the session is gone sends the user back to Join. */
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
        if (dead) return
        // EventSource hides the status code: ask /api/me whether we were signed out
        void api.me().catch((e) => {
          if (e instanceof ApiError && e.status === 401) window.dispatchEvent(new Event(UNAUTH_EVENT))
        })
        retry = window.setTimeout(connect, 5000)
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
