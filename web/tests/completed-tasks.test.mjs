import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'

const vite = await createServer({ server: { middlewareMode: true, hmr: false }, appType: 'custom' })
after(() => vite.close())
const { Floor } = await vite.ssrLoadModule('/src/pages/Floor.tsx')
const { AppCtx } = await vite.ssrLoadModule('/src/util.ts')

const clear = { los: 'A', density: 0.2 }
const blocked = { los: 'E', density: 1.5 }
const space = { id: 's', zones: [{ id: 'walkway', kind: 'passage' }, { id: 'door', kind: 'entry' }], service_points: [] }
const task = { id: 1, action: 'open_lane_2', title: 'Open another till', status: 'done', zone: 'checkout_a', created: '12:00:00', done: '12:01:00' }
const check = { task_ids: [task.id], checked_at: '12:02:20', passage: clear, entrance: clear }

function renderFloor({ online = true, routeCheck, observedAt = '12:01:00.5', current = clear } = {}) {
  const records = space.zones.map(({ id }) => ({ zone: id, status: 'ok', last_obs_age_s: 0.3, frame_ts: observedAt }))
  const frame = { site_id: space.id, clock: observedAt.slice(0, 8), tasks: [{ ...task, route_check: routeCheck }], passage: current, entrance: current, records }
  return renderToStaticMarkup(createElement(AppCtx.Provider, { value: { online, frame, space } }, createElement(Floor, { staff: true })))
}

test('a fractional observation in the completion second cannot verify the task', () => {
  const card = renderFloor()
  assert.match(card, /Waiting for the one-minute post-action check/)
  assert.doesNotMatch(card, /Both zones|Visitors can get through/)
})

test('reopening a completed task during a later blockage shows its original check', () => {
  const card = renderFloor({ routeCheck: check, observedAt: '12:14:00.0', current: blocked })
  assert.match(card, /Both zones were clear at this check/)
  assert.match(card, /12:02:20/)
  assert.doesNotMatch(card, /Check the queue at the walkway|1\.50 p\/m²/)
})

test('a disconnected phone labels the cached check and makes no current clearance claim', () => {
  const card = renderFloor({ online: false, routeCheck: check })
  assert.match(card, /Last known check at 12:02:20/)
  assert.match(card, /Offline\. Current floor conditions are unknown/)
  assert.doesNotMatch(card, /Both zones|Visitors can get through|route-summary clear/)
  assert.match(renderFloor({ online: false }), /Offline\. No post-action check received/)
})
