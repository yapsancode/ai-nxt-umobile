// In-browser engine (WebAssembly): the same simulator the server runs, for solo mode with no server.
// Build the package first: `npm run build:engine` (writes src/engine/pkg, git-ignored).
// The wasm is imported dynamically so it stays out of the main bundle.
import type {
  Frame,
  HistoryEvent,
  PlanRequest,
  PlanResult,
  ScenarioControls,
  Space,
  Task,
  WhatIf,
  WhatIfId,
} from '../api/types'

/** Same body as POST /api/scenario: any control fields plus optional preset / event / reset. */
export type LocalScenarioPatch = Partial<ScenarioControls> & {
  preset?: 'observe' | 'spot' | 'respond'
  event?: 'rush' | 'stationary_group' | 'camera_drop' | 'staff_break'
  reset?: boolean
}

/** Plan result as the server returns it (adds copied_at, the sim clock of the frozen copy). */
export type LocalPlanResult = PlanResult & { copied_at: string }

interface RawEngine {
  space(): string
  step(dt_s: number): void
  advance(steps: number): void
  frame(): string
  scenario(): string
  set_scenario(json: string): string
  whatif(): string
  plan(req_json: string): string
  dispatch(action: string): string
  task_act(id: number, act: string): string
  tasks(): string
  history(): string
  free(): void
}

/** Methods throw an Error carrying the server's error text on bad input. */
export interface LocalEngine {
  space(): Space
  frame(): Frame
  /** Advance by real seconds (the floor steps every 0.1 s of real time, `speed` steps each). */
  step(dtSeconds: number): void
  /** Run exactly n sim steps of 0.1 s regardless of pause (fast-forward, tests). */
  advance(steps: number): void
  scenario(): ScenarioControls
  setScenario(patch: LocalScenarioPatch): ScenarioControls
  whatif(): WhatIf
  plan(req: PlanRequest): LocalPlanResult
  dispatch(action: WhatIfId): Task
  taskAct(id: number, act: 'ack' | 'done' | 'decline'): Task
  tasks(): Task[]
  history(): HistoryEvent[]
  dispose(): void
}

function wrap(e: RawEngine): LocalEngine {
  const j = <T>(s: string) => JSON.parse(s) as T
  return {
    space: () => j<Space>(e.space()),
    frame: () => j<Frame>(e.frame()),
    step: (dt) => e.step(dt),
    advance: (n) => e.advance(n),
    scenario: () => j<ScenarioControls>(e.scenario()),
    setScenario: (p) => j<ScenarioControls>(e.set_scenario(JSON.stringify(p))),
    whatif: () => j<WhatIf>(e.whatif()),
    plan: (r) => j<LocalPlanResult>(e.plan(JSON.stringify(r))),
    dispatch: (a) => j<Task>(e.dispatch(a)),
    taskAct: (id, act) => j<Task>(e.task_act(id, act)),
    tasks: () => j<Task[]>(e.tasks()),
    history: () => j<HistoryEvent[]>(e.history()),
    dispose: () => e.free(),
  }
}

/** Load the wasm and start a floor (same demo concourse and default controls as the server). */
export async function loadEngine(seed = 42): Promise<LocalEngine> {
  const mod = await import('./pkg/flowline_wasm.js')
  await mod.default()
  return wrap(new mod.Engine(seed) as unknown as RawEngine)
}

export interface LoopHandle {
  stop(): void
}

/**
 * Drive the engine like the server loop: the floor advances with real time (speed and pause are
 * the engine's own controls) and a frame is emitted every 250 ms (~4 a second).
 * The first frame is emitted immediately.
 */
export function startLoop(engine: LocalEngine, onFrame: (f: Frame) => void): LoopHandle {
  const STEP_MS = 50
  const FRAME_MS = 250
  let last = performance.now()
  let sinceFrame = 0
  onFrame(engine.frame())
  const id = setInterval(() => {
    const now = performance.now()
    const dt = (now - last) / 1000
    last = now
    engine.step(dt)
    sinceFrame += dt * 1000
    if (sinceFrame >= FRAME_MS) {
      sinceFrame = 0
      onFrame(engine.frame())
    }
  }, STEP_MS)
  return { stop: () => clearInterval(id) }
}
