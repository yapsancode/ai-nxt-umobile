// Web Worker that owns the wasm engine and runs the floor loop (like the server's tick task).
// Requests: { id, method, args } -> { id, ok, result | error }. Pushes: { frame } about 4 a second.
// A long call (plan, what-if: seconds) pauses the live floor for that long, but never the page.
interface RawEngine {
  sites(): string
  set_site(id: string): string
  space(): string
  step(dt_s: number): void
  frame(): string
  scenario(): string
  set_scenario(json: string): string
  whatif(): string
  plan(req_json: string): string
  dispatch(action: string): string
  task_act(id: number, act: string): string
  tasks(): string
  history(): string
  // custom floor plans (crates/wasm): JSON in, JSON out; throw with an owner-readable message on failure
  site_space(id: string): string // Space
  line_paths(): string // LinePreview[] for the active site
  check_space(space_json: string): string // SpaceCheck
  save_space(space_json: string): string // SiteInfo (assigns a "custom-<n>" id when needed)
  delete_space(id: string): string // { ok: true }
}

const ctx = self as unknown as { postMessage(m: unknown): void; onmessage: ((e: MessageEvent) => void) | null }
let eng: RawEngine | null = null
const STEP_MS = 50
const FRAME_MS = 250

function startLoop() {
  let last = performance.now()
  let since = 0
  ctx.postMessage({ frame: eng!.frame() })
  setInterval(() => {
    const now = performance.now()
    const dt = (now - last) / 1000
    last = now
    eng!.step(dt)
    since += dt * 1000
    if (since >= FRAME_MS) {
      since = 0
      ctx.postMessage({ frame: eng!.frame() })
    }
  }, STEP_MS)
}

ctx.onmessage = async (ev: MessageEvent<{ id: number; method: string; args: unknown[] }>) => {
  const { id, method, args } = ev.data
  try {
    let result: string
    if (method === 'init') {
      const mod = await import('./pkg/flowline_wasm.js')
      await mod.default()
      eng = new mod.Engine(Number(args[0])) as unknown as RawEngine
      const site = args[1] as string | null
      if (site) {
        try {
          eng.set_site(site)
        } catch {
          /* an unknown saved site: keep the default */
        }
      }
      startLoop()
      result = 'null'
    } else {
      if (!eng) throw new Error('engine not ready')
      const fn = (eng as unknown as Record<string, (...a: unknown[]) => string>)[method]
      result = fn.apply(eng, args)
      // a new site or a reset should show at once, not at the next frame tick
      if (method === 'set_site' || method === 'set_scenario') ctx.postMessage({ frame: eng.frame() })
    }
    ctx.postMessage({ id, ok: true, result })
  } catch (e) {
    ctx.postMessage({ id, ok: false, error: e instanceof Error ? e.message : String(e) })
  }
}
