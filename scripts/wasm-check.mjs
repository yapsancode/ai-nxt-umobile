// Node smoke test for the in-browser engine. Run: node scripts/wasm-check.mjs  (after npm run build:engine)
import { readFileSync } from 'node:fs'
import { initSync, Engine } from '../web/src/engine/pkg/flowline_wasm.js'

initSync({ module: readFileSync(new URL('../web/src/engine/pkg/flowline_wasm_bg.wasm', import.meta.url)) })
const e = new Engine(42)
const space = JSON.parse(e.space())
console.log('space', space.width_m, 'x', space.height_m, 'zones', space.zones.length)
e.set_scenario(JSON.stringify({ preset: 'spot' }))
let t0 = performance.now()
for (let i = 0; i < 1200; i++) e.step(0.1) // 120 s of real time at speed 1
const stepMs = performance.now() - t0
t0 = performance.now()
const f = JSON.parse(e.frame())
const frameMs = performance.now() - t0
console.log(`t=${f.t.toFixed(1)} clock=${f.clock} queue=${f.queue.length} wait=${f.queue.est_wait_s}s passage=LOS ${f.passage.los} (${f.passage.density?.toFixed?.(2)} p/m2) entrance=LOS ${f.entrance.los} alert=${f.alert.level}`)
console.log(`1200 ticks (120 sim s): ${stepMs.toFixed(0)} ms = ${(stepMs / 1200).toFixed(2)} ms/tick; frame(): ${frameMs.toFixed(1)} ms, ${JSON.stringify(f).length} bytes, people ${f.people.length}`)
t0 = performance.now()
const w = JSON.parse(e.whatif())
console.log(`whatif ${(performance.now() - t0).toFixed(0)} ms:`, w.options.map((o) => `${o.id}${o.recommended ? '*' : ''}`).join(' '))
const req = { from: 'live', situation: 'as_now', crowd_pct: 0, lanes: 1, minutes: 15, action: 'open_lane_2', recopy: true }
t0 = performance.now()
const p = JSON.parse(e.plan(JSON.stringify(req)))
const planMs = performance.now() - t0
console.log(`plan(15 min, open_lane_2) ${planMs.toFixed(0)} ms (self-reported ${p.computed_ms} ms) copied_at=${p.copied_at}`)
console.log('verdict:', p.verdict)
console.log('baseline', JSON.stringify(p.baseline.summary), '\nsuggested', p.suggested.action, JSON.stringify(p.suggested.summary))
t0 = performance.now()
JSON.parse(e.plan(JSON.stringify({ from: 'live', situation: 'as_now', crowd_pct: 0, lanes: 1, minutes: 15 })))
console.log(`plan(15 min, auto-choose) ${(performance.now() - t0).toFixed(0)} ms`)
const task = JSON.parse(e.dispatch('open_lane_2'))
JSON.parse(e.task_act(task.id, 'done'))
console.log('after dispatch+done lane2 =', JSON.parse(e.scenario()).lane2, 'lanes_open', JSON.parse(e.frame()).lanes_open)
try { e.set_scenario('{"preset":"nope"}') } catch (err) { console.log('error text:', err.message) }
