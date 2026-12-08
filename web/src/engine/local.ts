// In-browser engine (WebAssembly), owned by a Web Worker so a 2-4 s supermarket plan never
// freezes the page. Build the package first: `npm run build:engine` (writes src/engine/pkg).
import type {
  Frame,
  HistoryEvent,
  PlanRequest,
  PlanResult,
  ScenarioControls,
  SiteInfo,
  Space,
  Task,
  WhatIf,
  WhatIfId,
} from '../api/types'

export type LocalScenarioPatch = Partial<ScenarioControls> & {
  preset?: 'observe' | 'spot' | 'respond'
  event?: 'rush' | 'stationary_group' | 'camera_drop' | 'staff_break'
  reset?: boolean
}
export type LocalPlanResult = PlanResult & { copied_at: string }

type Reply = { id: number; ok: true; result: string } | { id: number; ok: false; error: string } | { frame: string }

export interface LocalEngine {
  space(): Promise<Space>
  frame(): Promise<Frame>
  scenario(): Promise<ScenarioControls>
  setScenario(patch: LocalScenarioPatch): Promise<ScenarioControls>
  whatif(): Promise<WhatIf>
  plan(req: PlanRequest): Promise<LocalPlanResult>
  dispatch(action: WhatIfId): Promise<Task>
  taskAct(id: number, act: 'ack' | 'done' | 'decline'): Promise<Task>
  tasks(): Promise<Task[]>
  history(): Promise<HistoryEvent[]>
  sites(): Promise<SiteInfo[]>
  setSite(id: string): Promise<SiteInfo>
  onFrame(cb: (f: Frame) => void): () => void
  dispose(): void
}

/** A worker method call with a JSON string result, parsed and typed. */
export async function loadEngine(seed = 42): Promise<LocalEngine> {
  const worker = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })
  const waiting = new Map<number, (r: Reply) => void>()
  const frameCbs = new Set<(f: Frame) => void>()
  let nextId = 1
  let failed = ''
  worker.onmessage = (e: MessageEvent<Reply>) => {
    const m = e.data
    if ('frame' in m) {
      const f = JSON.parse(m.frame) as Frame
      frameCbs.forEach((cb) => cb(f))
    } else {
      waiting.get(m.id)?.(m)
      waiting.delete(m.id)
    }
  }
  worker.onerror = (e) => {
    failed = e.message || 'the in-browser engine failed'
  }

  const call = <T>(method: string, ...args: unknown[]): Promise<T> =>
    new Promise<T>((resolve, reject) => {
      if (failed) return reject(new Error(failed))
      const id = nextId++
      waiting.set(id, (r) => {
        if ('frame' in r) return reject(new Error('bad reply'))
        if (!r.ok) return reject(new Error(r.error))
        try {
          resolve(JSON.parse(r.result) as T)
        } catch {
          resolve(r.result as unknown as T)
        }
      })
      worker.postMessage({ id, method, args })
    })

  const saved = (() => {
    try {
      return window.localStorage.getItem('flowline.site')
    } catch {
      return null
    }
  })()
  await call('init', seed, saved)

  return {
    space: () => call<Space>('space'),
    frame: () => call<Frame>('frame'),
    scenario: () => call<ScenarioControls>('scenario'),
    setScenario: (p) => call<ScenarioControls>('set_scenario', JSON.stringify(p)),
    whatif: () => call<WhatIf>('whatif'),
    plan: (r) => call<LocalPlanResult>('plan', JSON.stringify(r)),
    dispatch: (a) => call<Task>('dispatch', a),
    taskAct: (id, act) => call<Task>('task_act', id, act),
    tasks: () => call<Task[]>('tasks'),
    history: () => call<HistoryEvent[]>('history'),
    sites: () => call<SiteInfo[]>('sites'),
    setSite: (id) =>
      call<SiteInfo>('set_site', id).then((s) => {
        try {
          window.localStorage.setItem('flowline.site', id)
        } catch {
          /* private mode */
        }
        return s
      }),
    onFrame: (cb) => {
      frameCbs.add(cb)
      return () => frameCbs.delete(cb)
    },
    dispose: () => worker.terminate(),
  }
}
