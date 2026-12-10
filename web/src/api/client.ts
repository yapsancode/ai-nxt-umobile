import { useEffect, useRef, useState } from 'react'
import type {
  ArchiveStatus,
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
  CliStatus,
  ProviderPreset,
  Settings,
  SettingsTest,
  TelegramTest,
  SiteInfo,
  Space,
  SpaceCheck,
  Task,
  WhatIf,
  WhatIfId,
  CheckoutPatch,
  LineMode,
  LinePreview,
  TeamMember,
  TeamSuggest,
  JoinQr,
  AskAnswer,
  HistoryDay,
  HistoryProfile,
  StaffingPlan,
  VideoJob,
  VideoSite,
} from './types'
import { loadEngine, type LocalEngine } from '../engine/local'
import type { BarrierMode, BarrierStatus, CheckinInfo, CheckinInsights, CheckinRecords, CheckinRequest, Ticket } from './types'
import { mockCheckin, mockOn } from './mockCheckin' // MOCKCHECKIN

// ---------------------------------------------------------------------------------------------
// Backend: a Flowline server (shared floor, multiplayer) when this page is served by one, else the
// in-browser engine (solo; e.g. the static copy at tuandev.app/flowline/). Decided once at start.
// ---------------------------------------------------------------------------------------------

let local: LocalEngine | null = null
export const isSolo = () => local !== null

/** Pick the backend before the app renders. `?solo` forces solo mode (testing). */
export async function initBackend(): Promise<'server' | 'solo'> {
  const force = new URLSearchParams(window.location.search).has('solo')
  if (!force) {
    try {
      const ctl = new AbortController()
      const t = window.setTimeout(() => ctl.abort(), 3000)
      const r = await fetch('/api/health', { cache: 'no-store', signal: ctl.signal })
      window.clearTimeout(t)
      if (r.ok && ((await r.json()) as Health).ok) return 'server'
    } catch {
      /* no server here: fall through to solo */
    }
  }
  local = await loadEngine(42)
  return 'solo'
}

/** Run an engine call (async: the engine lives in a worker). Engine errors carry the server's text. */
function viaLocal<T>(f: (e: LocalEngine) => Promise<T>): Promise<T> {
  return f(local!).catch((e: unknown) => {
    throw new ApiError(400, e instanceof Error ? e.message : String(e))
  })
}

const needsServer = (what: string) => Promise.reject(new ApiError(503, `${what} is available in the live session`))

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
  const pin = path.startsWith('/api/settings') || path.startsWith('/api/ai/cli') ? adminPin.get() : ''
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
    if (res.status === 401 && path !== '/api/me' && path !== '/api/join' && !path.startsWith('/api/checkin')) window.dispatchEvent(new Event(UNAUTH_EVENT))
    // customer check-in: the server's own sentence ("It is not your turn yet", "The line is full"), no login involved
    if (path.startsWith('/api/checkin')) throw new ApiError(res.status, said || `Something went wrong (${res.status})`)
    if (res.status === 429) throw new ApiError(429, 'Busy, try again in a moment')
    if (res.status === 403) throw new ApiError(403, said || 'Manager only')
    if (res.status === 401) throw new ApiError(401, said || 'join required')
    throw new ApiError(res.status, `${method} ${path} failed: ${res.status}${msg ? ' ' + msg : ''}`)
  }
  return (await res.json()) as T
}

/** Run a call for an endpoint an older server may not have: 404 (or solo mode) gives null instead of an error. */
async function optional<T>(f: () => Promise<T>): Promise<T | null> {
  if (local) return null
  try {
    return await f()
  } catch (e) {
    if (e instanceof ApiError && (e.status === 404 || e.status === 405 || e.status === 403)) return null
    throw e
  }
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

export type ScenarioPatch = Partial<Omit<ScenarioControls, 'checkouts'>> & {
  preset?: Preset
  event?: ScenarioEvent
  reset?: boolean
  /** Change some checkouts by id: open/close, seconds per customer. */
  checkouts?: CheckoutPatch[]
  line?: LineMode
}
export type SettingsPatch = Partial<Settings> & { api_key?: string; telegram_token?: string; clear_telegram_token?: boolean; clear_key?: boolean; cli_api_key?: string; clear_cli_key?: boolean }

/** After a floor plan is saved, deleted or switched, tell the sidebar list to reload at once, and
 *  the floor views to re-read the plan (saving the active plan changes it in place). */
function sitesChanged<T>(p: Promise<T>): Promise<T> {
  return p.then((r) => {
    window.dispatchEvent(new Event('flowline:sites-changed'))
    window.dispatchEvent(new Event('flowline:site-changed'))
    return r
  })
}

/** A customer check-in call: the server's answer; in solo mode there is no server to check in to. */
function ck<T>(mock: () => T, real: () => Promise<T>): Promise<T> {
  if (mockOn()) return Promise.resolve().then(mock).catch((e: Error & { mockStatus?: number }) => { throw new ApiError(e.mockStatus ?? 500, e.message) }) // MOCKCHECKIN
  if (local) return Promise.reject(new ApiError(503, 'Check-in needs the live server'))
  return real()
}

const SOLO_ME: Me = { name: 'You', role: 'manager', room: null }
const started = new Date().toISOString()

export const api = {
  space: () => (local ? viaLocal((e) => e.space()) : http<Space>('/api/space')),
  sites: () => (local ? viaLocal((e) => e.sites()) : http<SiteInfo[]>('/api/sites')),
  setSite: (id: string) => sitesChanged(local ? viaLocal((e) => e.setSite(id)) : http<SiteInfo>('/api/site', 'POST', { id })),
  /** Any site's floor plan (built-in or custom), e.g. to open it in the editor. */
  siteSpace: (id: string) => (local ? viaLocal((e) => e.siteSpace(id)) : http<Space>(`/api/sites/${encodeURIComponent(id)}/space`)),
  /** Where each line layout puts people on the active floor plan (preview before choosing). */
  linePaths: () => (local ? viaLocal((e) => e.linePaths()) : http<LinePreview[]>('/api/line-paths')),
  /** Validate a floor plan without saving it. */
  checkSpace: (s: Space) => (local ? viaLocal((e) => e.checkSpace(s)) : http<SpaceCheck>('/api/spaces/check', 'POST', s)),
  /** Save a custom floor plan (new id when `s.id` is empty or built-in). Fails (400) when the check fails. */
  saveSpace: (s: Space) => sitesChanged(local ? viaLocal((e) => e.saveSpace(s)) : http<SiteInfo>('/api/spaces', 'POST', s)),
  deleteSpace: (id: string) =>
    sitesChanged(local ? viaLocal((e) => e.deleteSpace(id)) : http<{ ok: boolean }>(`/api/spaces/${encodeURIComponent(id)}`, 'DELETE')),
  scenario: () => (local ? viaLocal((e) => e.scenario()) : http<ScenarioControls>('/api/scenario')),
  setScenario: (p: ScenarioPatch) =>
    local ? viaLocal((e) => e.setScenario(p as Parameters<LocalEngine['setScenario']>[0])) : http<ScenarioControls>('/api/scenario', 'POST', p),
  whatif: () => (local ? viaLocal((e) => e.whatif()) : http<WhatIf>('/api/whatif')),
  recommend: () => (local ? needsServer('AI advice') : http<Recommendation>('/api/recommend', 'POST', {})),
  /** `assignee`: a team member id; omitted = everyone (first to accept takes it). */
  dispatch: (action: WhatIfId, assignee?: number | string | null) =>
    local ? viaLocal((e) => e.dispatch(action)) : http<Task>('/api/dispatch', 'POST', assignee !== undefined && assignee !== null ? { action, assignee } : { action }),
  taskAct: (id: number, act: 'ack' | 'done' | 'decline', reason?: string) =>
    local ? viaLocal((e) => e.taskAct(id, act)) : http<Task>(`/api/tasks/${id}/${act}`, 'POST', reason ? { reason } : {}),
  // ---- W1 team / ask / history: each resolves to null when this server does not have the endpoint (404) or runs solo
  team: () => optional(() => http<TeamMember[] | { members: TeamMember[] }>('/api/team')).then((r) => (r === null ? null : Array.isArray(r) ? r : (r.members ?? []))),
  setLocation: (p: { label?: string; x?: number; y?: number }) => optional(() => http<unknown>('/api/team/location', 'POST', p)),
  teamSuggest: (x: number, y: number) => optional(() => http<TeamSuggest | null>(`/api/team/suggest?x=${x.toFixed(2)}&y=${y.toFixed(2)}`)),
  setRoster: (names: string[]) => http<unknown>('/api/team/roster', 'POST', { names }),
  removeMember: (id: number | string) => http<unknown>('/api/team/remove', 'POST', { id }),
  joinQr: () => optional(() => http<JoinQr>('/api/join-qr')),
  ask: (question: string) => (local ? Promise.resolve(null) : http<AskAnswer>('/api/ask', 'POST', { question })),
  /** Day summaries from the history store (the old GET /api/history, with no query, is the live event log). */
  historyDays: (q: { site?: string; from?: string; to?: string; weekday?: string }) =>
    optional(() => http<HistoryDay[] | { days: HistoryDay[] }>(`/api/history?${new URLSearchParams(q as Record<string, string>).toString()}`)).then((r) =>
      r === null ? null : Array.isArray(r) ? r : (r.days ?? []),
    ),
  historyProfile: (q: { site?: string; weekday?: string }) => optional(() => http<HistoryProfile>(`/api/history/profile?${new URLSearchParams(q as Record<string, string>).toString()}`)),
  /** Where the first checkout's line would stand under each line option (metres); null when the
   *  server has no such endpoint or in solo mode. */
  linePreview: () => optional(() => http<Partial<Record<'normal' | 'folded' | 'into_aisle', [number, number][]>>>('/api/line-preview')),
  /** Upload a clip for analysis (server only): raw bytes, file name in a header. */
  videoUpload: async (file: File): Promise<{ job: string }> => {
    if (local) return needsServer('Video analysis')
    const res = await fetch('/api/video', {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'Content-Type': file.type || 'application/octet-stream', 'X-File-Name': encodeURIComponent(file.name) },
      body: file,
    })
    if (!res.ok) {
      let said = ''
      try {
        said = ((await res.json()) as { error?: string }).error ?? ''
      } catch {
        /* not JSON */
      }
      throw new ApiError(res.status, said || `Upload failed: ${res.status}`)
    }
    return (await res.json()) as { job: string }
  },
  videoJob: (job: string) => http<VideoJob>(`/api/video/${encodeURIComponent(job)}`),
  /** Link the analysed clip's numbers to the floor plan saved from its draft. */
  videoAttach: (job: string, siteId: string) => http<{ ok: boolean }>(`/api/video/${encodeURIComponent(job)}/attach`, 'POST', { site_id: siteId }),
  /** The clip a floor plan was drafted from; null when none (or solo / older server). */
  videoForSite: (siteId: string) => optional(() => http<VideoSite>(`/api/video/site/${encodeURIComponent(siteId)}`)),
  /** Staffing plan per 15 min for a typical day of the active floor (fixed vs adaptive, simulated). */
  staffing: (weekday: string, targetWaitS = 60) =>
    local ? needsServer('Staffing plan') : http<StaffingPlan>(`/api/staffing?${new URLSearchParams({ weekday, target_wait_s: String(targetWaitS) }).toString()}`),
  /** One GET /api/health round trip in ms; rejects when the server does not answer ok (and in solo mode). */
  ping: async (): Promise<number> => {
    if (local) throw new ApiError(503, 'No server in solo mode')
    const t0 = performance.now()
    const r = await fetch('/api/health', { cache: 'no-store' })
    if (!r.ok) throw new ApiError(r.status, `health ${r.status}`)
    return performance.now() - t0
  },
  /** Does this server have the endpoint? A GET that answers 404/403, a 5xx or an HTML page means no; 405/400/401/200 mean yes (the route is there, it just wants another method or a login). */
  has: async (path: string): Promise<boolean> => {
    if (local) return false
    try {
      const r = await fetch(path, { credentials: 'same-origin' })
      if (r.status === 404 || r.status === 403 || r.status >= 500) return false
      return !(r.headers.get('content-type') ?? '').includes('text/html')
    } catch {
      return false
    }
  },
  tasks: () => (local ? viaLocal((e) => e.tasks()) : http<Task[]>('/api/tasks')),
  history: () => (local ? viaLocal((e) => e.history()) : http<HistoryEvent[]>('/api/history')),
  evaluation: () => (local ? needsServer('Results') : http<Evaluation>('/api/evaluation')),
  aiProviders: () => (local ? needsServer('Settings') : http<ProviderPreset[]>('/api/ai/providers')),
  settings: () => (local ? needsServer('Settings') : http<Settings>('/api/settings')),
  saveSettings: (p: SettingsPatch) => (local ? needsServer('Settings') : http<Settings>('/api/settings', 'POST', p)),
  testTelegram: () => (local ? needsServer('Telegram') : http<TelegramTest>('/api/settings/telegram-test', 'POST', {})),
  cliStatus: () => (local ? needsServer('Settings') : http<CliStatus>('/api/ai/cli/status')),
  cliCheck: () => (local ? needsServer('Settings') : http<CliStatus>('/api/ai/cli/check', 'POST', {})),
  cliLogin: () => (local ? needsServer('Settings') : http<{ ok: boolean; message: string }>('/api/ai/cli/login', 'POST', {})),
  testSettings: () => (local ? needsServer('Settings') : http<SettingsTest>('/api/settings/test', 'POST', {})),
  plan: (r: PlanRequest) => (local ? viaLocal<PlanResult>((e) => e.plan(r)) : planWithRetry(r)),
  health: () =>
    local ? Promise.resolve<Health>({ ok: true, room_required: false, started_at: started, devices: 0 }) : http<Health>('/api/health'),
  me: () => (local ? Promise.resolve(SOLO_ME) : http<Me>('/api/me')),
  join: (code: string, name: string, role: Role) =>
    local ? Promise.resolve(SOLO_ME) : http<Me>('/api/join', 'POST', { code, name, role }),
  leave: () => (local ? Promise.resolve({ ok: true }) : http<{ ok: boolean }>('/api/leave', 'POST', {})),
  // ---- customer check-in (no login) and the line barrier (manager). A 404 on /api/barrier = older server: null.
  checkinInfo: () => ck(mockCheckin.info, () => http<CheckinInfo>('/api/checkin/info')),
  checkin: (b: CheckinRequest) => ck(() => mockCheckin.create(b), () => http<Ticket>('/api/checkin', 'POST', b)),
  ticket: (token: string) => ck(() => mockCheckin.get(token), () => http<Ticket>(`/api/checkin/${encodeURIComponent(token)}`)),
  ticketEnter: (token: string) => ck(mockCheckin.enter, () => http<Ticket>(`/api/checkin/${encodeURIComponent(token)}/enter`, 'POST', {})),
  ticketLeave: (token: string) => ck(mockCheckin.leave, () => http<Ticket>(`/api/checkin/${encodeURIComponent(token)}/leave`, 'POST', {})),
  forgetMember: (id: string) => ck(() => ({ ok: true }), () => http<{ ok: boolean }>(`/api/checkin/member/${encodeURIComponent(id)}/forget`, 'POST', {})),
  barrier: () => (mockOn() ? Promise.resolve(mockCheckin.barrier()) : optional(() => http<BarrierStatus>('/api/barrier'))), // MOCKCHECKIN
  setBarrier: (mode: BarrierMode) => (mockOn() ? Promise.resolve(mockCheckin.setMode(mode)) : local ? needsServer('The barrier') : http<BarrierStatus>('/api/barrier', 'POST', { mode })), // MOCKCHECKIN
  /** Once when the customer page opens (a QR scan); failures are ignored. */
  checkinScan: () => (mockOn() || local ? Promise.resolve(null) : http<{ ok: boolean }>('/api/checkin/scan', 'POST', {}).catch(() => null)), // MOCKCHECKIN
  checkinInsights: (days: number) => (mockOn() ? Promise.resolve(mockCheckin.insights(days)) : optional(() => http<CheckinInsights>(`/api/checkin/insights?days=${days}`))), // MOCKCHECKIN
  checkinRecords: (limit = 50) => (mockOn() ? Promise.resolve(mockCheckin.records()) : optional(() => http<CheckinRecords>(`/api/checkin/records?limit=${limit}`))), // MOCKCHECKIN
  archive: () => (local ? needsServer('Data kept') : http<ArchiveStatus>('/api/archive')),
  dataKept: () => (local ? needsServer('Data kept') : http<DataKept>('/api/data-kept')),
}

/** Solo mode only: the host's live session, if one is running (read from live.json next to the page). */
export async function findLiveSession(): Promise<string | null> {
  try {
    const live = (await (await fetch(`live.json?t=${Date.now()}`, { cache: 'no-store' })).json()) as { url?: string | null }
    if (!live.url) return null
    const base = live.url.replace(/\/$/, '')
    const h = (await (await fetch(`${base}/api/health`, { cache: 'no-store' })).json()) as Health
    return h.ok ? base : null
  } catch {
    return null
  }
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
    if (local) {
      return local.onFrame((f: Frame) => {
        setFrame(f)
        setOnline(true)
      })
    }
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
