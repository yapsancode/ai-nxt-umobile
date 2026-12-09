// Turns the live frame + floor + roster into the devices and links the Network layer draws.
// Device positions come from `space.network` when the floor has one; otherwise a suggested layout is derived.
import { useMemo } from 'react'
import type { Frame, Pt, Space, TeamMember, Task } from '../../api/types'
import { useApp } from '../../util'
import { cardState } from '../team/places'
import { useTeam } from '../team/useTeam'
import { zoneCentre } from '../../geometry'
import { coverage, exitPoint, placeBackbone, wallRoute, wedgePoints } from './netGeometry'

export type Tone = 'ok' | 'amber' | 'red' | 'idle'
export type DevKind = 'camera' | 'edge' | 'router' | 'phone' | 'counter' | 'other'
export type LinkKind = 'ethernet' | '5g' | 'wifi'
export type Uplink = 'wired' | '5g' | 'wired+5g_backup'

/** The optional `network` block of a floor (typed here until it lands in the shared Space type). */
export interface NetSpec {
  uplink: Uplink
  summary: string
  /** longer explanation, shown in the card that opens when the badge is tapped */
  detail?: string
  devices: { id: string; kind: 'camera' | 'edge' | 'router_5g' | 'switch_poe' | 'ap_wifi' | 'kiosk' | 'phone_dock'; pos: Pt; link: LinkKind; label: string; note?: string; covers?: string[] }[]
}
const specOf = (space: Space): NetSpec | null => (space as Space & { network?: NetSpec }).network ?? null

export interface NetDevice {
  id: string
  kind: DevKind
  /** data kind for 'other' devices: switch_poe, ap_wifi, kiosk, phone_dock */
  sub?: string
  label: string
  /** 2-5 character tag drawn next to the icon (null: no text by default); the full label is in the tap card */
  tag: string | null
  /** who keeps its tag when two collide: lower wins (router 0, edge 1, cameras 3) */
  prio: number
  pos: Pt
  /** height of the label anchor above the floor in 3D (m) */
  h: number
  tone: Tone
  link?: LinkKind
  note?: string
}
export interface CamInfo {
  dev: NetDevice
  dir_deg: number
  wedge: Pt[]
  zones: string[]
  zoneNames: string[]
  /** seconds since the freshest / stalest covered zone was seen */
  freshS: number
  staleS: number
  problem: boolean
}
export interface PhoneInfo {
  dev: NetDevice
  member: TeamMember
  task: Task | null
}
/** A path out of the building: the active uplink, or the idle backup. */
export interface Route {
  path: Pt[]
  style: 'solid' | 'dashed'
  /** 'grey' = idle backup */
  tone: Tone | 'grey'
  backup: boolean
}
export interface NetLink {
  a: Pt
  b: Pt
  /** Ethernet runs follow the walls: orthogonal points from a to b */
  path?: Pt[]
  kind: 'eth' | 'cell' | 'wifi'
  tone: Tone
}
export interface NetModel {
  frame: Frame
  uplink: Uplink
  summary: string
  /** the longer explanation of the uplink, or null */
  detail: string | null
  /** no `network` data on this floor: positions are suggestions */
  suggested: boolean
  devices: NetDevice[]
  cams: CamInfo[]
  phones: PhoneInfo[]
  hub: NetDevice
  router: NetDevice | null
  others: NetDevice[]
  counter: NetDevice | null
  routes: Route[]
  links: NetLink[]
  /** where the pulse travels (the active uplink) */
  pulsePath: Pt[]
  /** where the 'to Flowline server' arrow ends and its label sits */
  serverAt: Pt
  wifi: boolean
  uplinkTone: Tone
  /** full sentence for the card */
  uplinkLabel: string
  /** compact one for the stage: "5G · 40 ms" */
  uplinkShort: string
}

const TONE_AMBER_TO_RED_S = 30
/** Short tags for the small devices; kiosks and phones carry no text by default. */
const OTHER_TAG: Record<string, string> = { switch_poe: 'PoE', ap_wifi: 'Wi-Fi' }

function buildNetModel(space: Space, frame: Frame, members: TeamMember[] | null): NetModel {
  const spec = specOf(space)
  const W = space.width_m
  const D = space.depth_m
  // frame.link is the one simulated link; the uplink uses it
  const wifi = frame.link.mode !== '5g'
  const uplinkTone: Tone = wifi ? 'amber' : 'ok'
  const uplink: Uplink = spec?.uplink ?? '5g'
  const sd = spec?.devices ?? []
  const dev = (kind: string) => sd.find((d) => d.kind === kind)

  const derived = placeBackbone(space)
  const e = dev('edge')
  const r = dev('router_5g')
  const suggested = !spec
  const hub: NetDevice = { id: e?.id ?? 'edge', kind: 'edge', label: e?.label ?? 'Edge box (counts only)', tag: 'Edge', prio: 1, pos: e?.pos ?? derived.edge, h: 1.2, tone: 'ok', link: e?.link, note: e?.note }
  const router: NetDevice | null = r
    ? { id: r.id, kind: 'router', label: r.label, tag: '5G', prio: 0, pos: r.pos, h: 1.5, tone: uplink === 'wired+5g_backup' && !wifi ? 'idle' : uplinkTone, link: r.link, note: r.note }
    : spec
      ? null
      : { id: 'router', kind: 'router', label: 'U Mobile 5G router', tag: '5G', prio: 0, pos: derived.router, h: 1.5, tone: uplinkTone }

  const zoneName = (id: string) => space.zones.find((z) => z.id === id)?.label ?? id
  const cams: CamInfo[] = space.cameras.map((c, i) => {
    const d = sd.find((x) => x.kind === 'camera' && x.id === c.id)
    let zones = d?.covers?.length ? d.covers : coverage(c, space.zones)
    let recs = frame.records.filter((rec) => zones.includes(rec.zone))
    if (recs.length === 0) {
      recs = frame.records
      zones = recs.map((rec) => rec.zone)
    }
    const ages = recs.map((rec) => rec.last_obs_age_s)
    const staleS = ages.length ? Math.max(...ages) : 0
    const freshS = ages.length ? Math.min(...ages) : 0
    const problem = recs.some((rec) => rec.status !== 'ok')
    const tone: Tone = !problem ? 'ok' : staleS >= TONE_AMBER_TO_RED_S ? 'red' : 'amber'
    return {
      dev: { id: `cam:${c.id}`, kind: 'camera', label: d?.label ?? `Camera ${i + 1}`, tag: `Cam ${i + 1}`, prio: 3, pos: c.pos, h: 2.8, tone, link: d?.link ?? 'ethernet', note: d?.note },
      dir_deg: c.dir_deg,
      wedge: wedgePoints(c, W, D),
      zones,
      zoneNames: zones.map(zoneName),
      freshS,
      staleS,
      problem,
    }
  })

  const others: NetDevice[] = sd
    .filter((d) => d.kind === 'switch_poe' || d.kind === 'ap_wifi' || d.kind === 'kiosk' || d.kind === 'phone_dock')
    .map((d) => ({ id: d.id, kind: 'other' as const, sub: d.kind, label: d.label, tag: OTHER_TAG[d.kind] ?? null, prio: d.kind === 'ap_wifi' ? 2 : 4, pos: d.pos, h: 1.1, tone: (d.link === 'wifi' && wifi ? 'amber' : 'ok') as Tone, link: d.link, note: d.note }))

  // staff phones are on 5G (cellular), so crowded Wi-Fi does not touch them
  const phones: PhoneInfo[] = (members ?? [])
    .filter((m) => m.location && Number.isFinite(m.location.x) && Number.isFinite(m.location.y))
    .map((m) => {
      const mine = frame.tasks.filter((t) => String(t.assignee ?? '') === String(m.id))
      const task = mine.length ? mine.reduce((a, b) => (b.id > a.id ? b : a)) : null
      return { dev: { id: `phone:${m.id}`, kind: 'phone' as const, label: m.name, tag: null, prio: 9, pos: [m.location!.x, m.location!.y] as Pt, h: 1.0, tone: (m.status === 'offline' ? 'idle' : 'ok') as Tone, link: '5g' as LinkKind }, member: m, task }
    })

  // a floor without network data, on the pop-up site: its checkout counter has no wired line
  let counter: NetDevice | null = null
  if (!spec && frame.site_id === 'demo-concourse') {
    const c = space.fixtures.find((f) => f.kind === 'counter')
    if (c) counter = { id: 'counter', kind: 'counter', label: `${c.label} · on 5G (no wired network)`, tag: '5G', prio: 2, pos: zoneCentre(c.poly), h: 1.0, tone: 'ok', link: '5g' }
  }

  // routes out of the building
  const exit = exitPoint((router ?? hub).pos, W, D)
  const hubExit = exitPoint(hub.pos, W, D)
  const via5g: Pt[] = router ? [hub.pos, router.pos, exit] : [hub.pos, exit]
  const routes: Route[] = []
  if (uplink === 'wired') routes.push({ path: [hub.pos, hubExit], style: 'solid', tone: uplinkTone, backup: false })
  else if (uplink === '5g') routes.push({ path: via5g, style: 'dashed', tone: uplinkTone, backup: false })
  else {
    routes.push({ path: [hub.pos, hubExit], style: 'solid', tone: uplinkTone, backup: false })
    routes.push({ path: via5g, style: 'dashed', tone: 'grey', backup: true })
  }
  const pulsePath = routes[0].path
  const serverAt = pulsePath[pulsePath.length - 1]

  const phoneSrc: Pt = router?.pos ?? exit
  const links: NetLink[] = []
  const eth = (a: Pt, tone: Tone): NetLink => ({ a, b: hub.pos, kind: 'eth', tone, path: wallRoute(a, hub.pos, W, D) })
  for (const c of cams) links.push(eth(c.dev.pos, c.dev.tone))
  for (const o of others) {
    if (o.link === 'ethernet') links.push(eth(o.pos, 'ok'))
    else if (o.link === 'wifi') links.push({ a: o.pos, b: others.find((x) => x.sub === 'ap_wifi' && x.id !== o.id)?.pos ?? hub.pos, kind: 'wifi', tone: o.tone })
    else if (o.sub !== 'kiosk') links.push({ a: phoneSrc, b: o.pos, kind: 'cell', tone: 'ok' }) // a kiosk has its own modem: no line to our router
  }
  for (const p of phones) links.push({ a: phoneSrc, b: p.dev.pos, kind: 'cell', tone: p.dev.tone })
  if (counter) links.push({ a: phoneSrc, b: counter.pos, kind: 'cell', tone: 'ok' })

  const delay = `${frame.link.latency_ms} ms`
  const base = uplink === '5g' ? '5G' : 'Wired broadband'
  const uplinkLabel = wifi
    ? `Crowded Wi-Fi · ${delay} · data ${frame.link.frame_age_s.toFixed(1)} s old`
    : uplink === 'wired+5g_backup'
      ? `${base} · ${delay} (simulated) · 5G backup idle`
      : `${base} · ${delay} (simulated)`
  const uplinkShort = wifi ? `Crowded Wi-Fi · ${delay}` : uplink === 'wired+5g_backup' ? `Wired · ${delay} · 5G backup` : `${base} · ${delay}`
  const summary = (spec?.summary ?? '5G uplink · staff phones on 5G').replace(/\s*\(simulated\)/gi, '')
  const detail = spec?.detail ?? null

  const devices = [...cams.map((c) => c.dev), hub, ...(router ? [router] : []), ...others, ...phones.map((p) => p.dev), ...(counter ? [counter] : [])]
  return { frame, uplink, summary, detail, suggested, devices, cams, phones, hub, router, others, counter, routes, links, pulsePath, serverAt, wifi, uplinkTone, uplinkLabel, uplinkShort }
}

/** The model for the floor shown; null while the layer is off or the frame is not there yet. */
export function useNetModel(space: Space, enabled: boolean): NetModel | null {
  const { frame } = useApp()
  const { members } = useTeam()
  return useMemo(() => (enabled && frame ? buildNetModel(space, frame, members) : null), [space, frame, members, enabled])
}

export const toneColour = (t: Tone | 'grey', p: { link: string; amber: string; red: string; sub: string }) =>
  t === 'amber' ? p.amber : t === 'red' ? p.red : t === 'idle' || t === 'grey' ? p.sub : p.link

export const stateWord = (t: Task): string => {
  const s = cardState(t)
  return s === 'sent' ? 'sent, waiting' : s === 'accepted' ? 'accepted' : s === 'on_way' ? 'on the way' : s === 'done' ? 'done' : "can't do it"
}
