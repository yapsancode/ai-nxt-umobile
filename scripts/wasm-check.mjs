// Node smoke test for the in-browser engine. Run: node scripts/wasm-check.mjs  (after npm run build:engine)
import { readFileSync } from 'node:fs'
import { initSync, Engine } from '../web/src/engine/pkg/flowline_wasm.js'

initSync({ module: readFileSync(new URL('../web/src/engine/pkg/flowline_wasm_bg.wasm', import.meta.url)) })
const e = new Engine(42)
const space = JSON.parse(e.space())
console.log('space', space.id, space.width_m, 'x', space.depth_m, 'zones', space.zones.length)
console.log('sites', JSON.parse(e.sites()).map((s) => `${s.id}${s.active ? '*' : ''}(${s.tills} tills)`).join(' '))
e.set_scenario(JSON.stringify({ preset: 'spot' }))
let t0 = performance.now()
for (let i = 0; i < 1200; i++) e.step(0.1) // 120 s of real time at speed 1
const stepMs = performance.now() - t0
t0 = performance.now()
const f = JSON.parse(e.frame())
const frameMs = performance.now() - t0
console.log(`t=${f.t.toFixed(1)} clock=${f.clock} site=${f.site_id} queue=${f.queue.length} wait=${f.queue.est_wait_s}s passage=LOS ${f.passage.los} (${f.passage.density?.toFixed?.(2)} p/m2) entrance=LOS ${f.entrance.los} alert=${f.alert.level}`)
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

// ---- the mall supermarket ----
console.log('\n== mall-supermarket ==')
t0 = performance.now()
const site = JSON.parse(e.set_site('mall-supermarket'))
console.log(`set_site ${(performance.now() - t0).toFixed(0)} ms ->`, site.id, `${site.tills} tills + ${site.self_checkouts} self-checkouts`)
const sp = JSON.parse(e.space())
console.log('space', sp.id, sp.width_m, 'x', sp.depth_m, 'zones', sp.zones.length, 'fixtures', sp.fixtures.length)
e.set_scenario(JSON.stringify({ preset: 'spot' }))
t0 = performance.now()
for (let i = 0; i < 1200; i++) e.step(0.1) // 120 s
const mStepMs = performance.now() - t0
t0 = performance.now()
const m = JSON.parse(e.frame())
const mFrameMs = performance.now() - t0
console.log(`t=${m.t.toFixed(1)} site=${m.site_id} queue=${m.queue.length} lanes_open=${m.lanes_open} tills=${m.lanes.length} (${m.lanes.filter((l) => l.kind === 'self_checkout').length} self) passage=LOS ${m.passage.los} entrance=LOS ${m.entrance.los} alert=${m.alert.level}`)
console.log(`1200 ticks (120 sim s): ${mStepMs.toFixed(0)} ms = ${(mStepMs / 1200).toFixed(2)} ms/tick (includes one-off distance fields); frame(): ${mFrameMs.toFixed(1)} ms, ${JSON.stringify(m).length} bytes, people ${m.people.length}`)
t0 = performance.now()
for (let i = 0; i < 1200; i++) e.step(0.1)
console.log(`next 1200 ticks: ${(performance.now() - t0).toFixed(0)} ms`)
t0 = performance.now()
const mw = JSON.parse(e.whatif())
console.log(`whatif ${(performance.now() - t0).toFixed(0)} ms:`, mw.options.map((o) => `${o.id}${o.recommended ? '*' : ''}`).join(' '))
const mreq = { from: 'fresh', situation: 'lunch_rush', crowd_pct: 0, lanes: 3, minutes: 15 }
t0 = performance.now()
const mp = JSON.parse(e.plan(JSON.stringify(mreq)))
const mPlanMs = performance.now() - t0
console.log(`plan(15 min, lunch_rush, 3 tills) ${mPlanMs.toFixed(0)} ms (self-reported ${mp.computed_ms} ms), response ${(JSON.stringify(mp).length / 1e6).toFixed(1)} MB`)
console.log('verdict:', mp.verdict)
console.log('baseline', JSON.stringify(mp.baseline.summary), '\nsuggested', mp.suggested.action, JSON.stringify(mp.suggested.summary))
t0 = performance.now()
JSON.parse(e.plan(JSON.stringify({ from: 'live', situation: 'as_now', crowd_pct: 0, lanes: 3, minutes: 15, recopy: true })))
console.log(`plan(15 min, from the live floor, auto-choose) ${(performance.now() - t0).toFixed(0)} ms`)
try { e.plan(JSON.stringify({ ...mreq, lanes: 7 })) } catch (err) { console.log('lanes check:', err.message) }
const mt = JSON.parse(e.dispatch('open_lane_2'))
JSON.parse(e.task_act(mt.id, 'done'))
console.log('after dispatch+done tills =', JSON.parse(e.scenario()).tills)
try { e.set_site('nowhere') } catch (err) { console.log('error text:', err.message) }
e.set_site('demo-concourse')
console.log('back on', JSON.parse(e.space()).id)
