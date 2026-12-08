// Flowline API contract. The Rust server (crates/cloud) serialises exactly these shapes (snake_case).
// All coordinates are metres on the floor plan: origin = inside back-left corner, x → right, y → front.

export type Los = 'A' | 'B' | 'C' | 'D' | 'E' | 'F'
export type Pt = [number, number]

export interface Space {
  id: string
  name: string
  width_m: number
  depth_m: number
  assumed_dimensions: boolean
  walls: { a: Pt; b: Pt; thickness_m: number }[]
  openings: { kind: 'door' | 'window'; a: Pt; b: Pt; label?: string }[]
  fixtures: { id: string; kind: 'shelf' | 'table' | 'counter' | 'store' | 'barrier'; label: string; poly: Pt[] }[]
  zones: { id: string; kind: 'entry' | 'queue' | 'passage' | 'service' | 'open'; label: string; poly: Pt[] }[]
  /** Checkouts: each lane is one checkout ("Checkout 1"); pos = where the customer stands to pay. */
  service_points: { id: string; label: string; lanes: { id: string; pos: Pt; kind?: CheckoutKind; label?: string }[] }[]
  cameras: { id: string; pos: Pt; dir_deg: number; fov_deg: number; range_m: number }[]
}

export interface Person {
  id: number
  x: number
  y: number
  kind: 'shopper' | 'passer' | 'staff' | 'group'
  state: 'walking' | 'queuing' | 'serving' | 'standing'
}

/** The brief's sample record, one per zone. */
export interface ZoneRecord {
  window: string // "12:05-12:06"
  zone: string
  waiting_est: number | null // null = unknown
  arrivals_per_min: number | null
  passing_per_min: number | null
  passage_overlap_s: number
  frame_ts: string // "12:05:58.6"
  confidence: number // 0..1
  status: 'ok' | 'uncertain' | 'unknown'
  last_obs_age_s: number
}

export interface Grade {
  density: number // people per m², smoothed over a 2 × 2 m window and ~20 s
  los: Los
  worst_x?: number // where along the passage it is worst
}

export type AlertLevel = 'ok' | 'watch' | 'review' | 'alert' | 'critical'

export interface Alert {
  level: AlertLevel
  title: string
  reason: string
  zone: string
  since: string | null
  overlap_s: number
  confidence: number
  frame_age_s: number
  ai_text?: string | null
}

export interface Forecast {
  arrivals_per_min: number
  capacity_per_min: number
  queue_now: number
  queue_in_3min: number
  spill_in_s: number | null // null = not expected
  passage_los_in_3min: Los
}

export interface Task {
  id: number
  action: WhatIfId
  title: string
  zone: string
  status: 'sent' | 'acknowledged' | 'done' | 'declined'
  created: string
  ack: string | null
  done: string | null
  /** Session name of whoever sent it (absent when the server is open, i.e. no room code). */
  sent_by?: string
  /** Who pressed Got it. */
  ack_by?: string
  /** Who made the latest change (Got it, Done or Can't). */
  acted_by?: string
}

export type Role = 'manager' | 'staff'

/** A device with an open live stream. */
export interface Device {
  name: string
  role: Role
  since: string // ISO-8601 UTC, when it joined
}

/** GET /api/me and POST /api/join. `room` is null when the server is open (no room code). */
export interface Me {
  name: string
  role: Role
  room: string | null
}

/** GET /api/health: public, never contains the room code. */
export interface Health {
  ok: boolean
  room_required: boolean
  started_at: string
  devices: number
}

export interface Frame {
  t: number // sim seconds since start
  clock: string // "12:06:14"
  scenario: boolean
  paused: boolean
  speed: number
  people: Person[]
  site_id: string // which built-in site is running
  lanes_open: number
  /** One entry per checkout (staffed or self-checkout); the count is not always 2. */
  lanes: { id: string; label: string; kind: CheckoutKind; open: boolean; queue: number; serving: boolean; busy: boolean; service_s: number }[]
  barrier: 'straight' | 'folded'
  reroute: boolean
  records: ZoneRecord[]
  passage: Grade
  entrance: Grade
  alert: Alert
  forecast: Forecast
  queue: { length: number; est_wait_s: number; abandoned: number }
  link: { mode: '5g' | 'wifi'; latency_ms: number; frame_age_s: number; dropped_pct: number }
  trend: { clock: string; queue: number; passage_density: number }[] // last 10 min, one point per 10 s
  heat: { cell_m: number; cols: number; rows: number; values: number[] } // density p/m², row-major, row 0 at y=0
  tasks: Task[]
  devices: Device[] // sessions with an open stream; empty when the server is open
}

export interface ScenarioControls {
  checkout_per_min: number // arrivals joining the checkout queue (organisers' slider, default 6)
  passers_per_min: number // people walking through the passage
  service_s: number // seconds per customer (default 10)
  walk_speed: number // m/s
  lane2: boolean
  /** Staffed tills open is the authority; lane2 mirrors tills >= 2. */
  tills: number
  single_line: boolean
  barrier: 'straight' | 'folded'
  reroute: boolean
  link: '5g' | 'wifi'
  speed: number // 1, 2, 5
  paused: boolean
  seed: number
  /** Every checkout on the floor, in display order (staffed first, then self-checkouts). */
  checkouts: CheckoutState[]
}

export type CheckoutKind = 'staffed' | 'self_checkout'

/** One checkout as the owner sees it. service_s = average seconds per customer at this checkout. */
export interface CheckoutState {
  id: string
  label: string // "Checkout 1", "Self-checkout 2"
  kind: CheckoutKind
  open: boolean // self-checkouts are always open
  service_s: number
}

/** POST /api/scenario may carry `checkouts`: change some checkouts by id (fields left out stay as they are). */
export interface CheckoutPatch {
  id: string
  open?: boolean
  service_s?: number
}

/** How the line is laid out. 'shared' = one snake line feeding every open checkout (sites with 3+ checkouts). */
export type LineMode = 'normal' | 'folded' | 'into_aisle' | 'shared'

/** GET /api/line-paths: where people would stand in each line layout on the active floor plan, so the
 *  UI can show the destination before the owner picks it. One entry per mode the site offers.
 *  `paths`: one polyline per line (standing spots in order, front of the line first), metres.
 *  `overflow`: where people stand once the lines are full (toward the walkway, or into the aisle). */
export interface LinePreview {
  mode: LineMode
  paths: Pt[][]
  overflow: Pt[]
}

export type Preset = 'observe' | 'spot' | 'respond'
export type ScenarioEvent = 'rush' | 'stationary_group' | 'camera_drop' | 'staff_break'

export type WhatIfId = 'do_nothing' | 'open_lane_2' | 'fold_line' | 'reroute' | 'single_line'

/** GET /api/sites: a built-in floor that can be switched to. */
export interface SiteInfo {
  id: string
  name: string
  width_m: number
  depth_m: number
  tills: number // staffed checkouts available (a custom plan needs at least one)
  self_checkouts: number
  active: boolean
  /** Made in the floor-plan editor (can be edited and deleted); built-in sites are templates. */
  custom: boolean
}

/** POST /api/spaces/check and the `check` field of a refused save. Messages are plain owner words. */
export interface SpaceCheck {
  ok: boolean // no errors: the simulator can run this floor plan
  errors: string[] // must fix, e.g. "Add a walkway: mark where people walk past the checkouts."
  warnings: string[] // may run but looks odd, e.g. "Checkout 3 is 0.2 m from a shelf."
  checkouts: number // staffed
  self_checkouts: number
  lines: number // queue lines the simulator will form
}

export interface WhatIfOption {
  id: WhatIfId
  label: string
  blocked_s: number // passage at LOS D or worse during the horizon
  avg_wait_s: number
  peak_queue: number
  passage_los: Los // worst
  entrance_los: Los // worst
  staff_delta: number
  note: string
  recommended: boolean
}

export interface WhatIf {
  horizon_s: number
  computed_ms: number
  options: WhatIfOption[]
}

export interface Recommendation {
  move: WhatIfId
  title: string
  reason: string
  evidence: string[]
  confidence: number
  caveats: string[]
  source: 'hy4' | 'codebuddy' | 'fallback'
  model?: string | null
  latency_ms: number
  error?: string | null
}

export interface HistoryEvent {
  clock: string
  t: number
  kind: 'alert' | 'review' | 'dispatch' | 'ack' | 'done' | 'check' | 'scenario' | 'link'
  text: string
  passage_los?: Los | null
  entrance_los?: Los | null
}

export interface EvalPolicy {
  policy: 'none' | 'rule' | 'flowline'
  label: string
  blocked_s: number
  obstruction_to_alert_s: number | null
  missed_alerts: number
  false_alerts: number
  avg_wait_s: number
  abandoned: number
  staff_min: number
}

export interface Evaluation {
  runs: number
  scenario: string
  policies: EvalPolicy[]
  operator_decision_s: number | null // measured from live use: alert shown → dispatch pressed
  notes: string[]
}

export interface Settings {
  provider: 'tokenhub' | 'workbuddy' | 'custom'
  base_url: string
  api_key_set: boolean
  api_key_hint: string // e.g. "sk-…a9F2", never the full key
  fast_model: string // hy4-flash
  deep_model: string // hy4
  engine: 'api' | 'codebuddy' | 'off'
  codebuddy_cmd: string
  timeout_s: number
}

export interface SettingsTest {
  ok: boolean
  latency_ms: number
  model: string
  message: string
}

export interface DataKept {
  stored: string[]
  never_stored: string[]
  retention: string[]
}

/*
Endpoints (all JSON; dev server proxies /api to http://localhost:8080):
  GET  /api/space                         → Space
  GET  /api/stream                        → SSE, event "frame", data Frame, ~4 per second
  GET  /api/scenario                      → ScenarioControls
  POST /api/scenario  Partial<ScenarioControls> & { preset?: Preset; event?: ScenarioEvent; reset?: boolean } → ScenarioControls
  GET  /api/whatif                        → WhatIf          (forks the live state, runs 10 min ahead)
  POST /api/recommend                     → Recommendation  (HY4 / CodeBuddy / fallback)
  POST /api/dispatch  { action: WhatIfId } → Task
  POST /api/tasks/{id}/ack | /done | /decline → Task      (done applies the action to the floor)
  GET  /api/tasks                         → Task[]
  GET  /api/history                       → HistoryEvent[]
  GET  /api/evaluation                    → Evaluation      (seeded runs; may take ~1-2 s)
  GET  /api/settings                      → Settings
  POST /api/settings  Partial<Settings> & { api_key?: string } → Settings
  POST /api/settings/test                 → SettingsTest
  GET  /api/data-kept                     → DataKept
  POST /api/plan      PlanRequest         → PlanResult      (~1-3 s; runs several futures side by side)
  GET  /api/sites                         → SiteInfo[]      (built-in + custom floor plans)
  POST /api/site      { id }              → SiteInfo        (switch the live floor to this plan)
  GET  /api/sites/{id}/space              → Space           (any site, e.g. to open it in the editor)
  POST /api/spaces/check  Space           → SpaceCheck      (validate only, nothing saved)
  POST /api/spaces        Space           → SiteInfo        (save a custom plan: a "custom-<n>" id is kept (update,
                                             or restore under that id); a built-in or empty id gets a new
                                             "custom-<n>" id. 400 { error, check: SpaceCheck } when check fails)
  DELETE /api/spaces/{id}                 → { ok: true }    (custom only; 400 for the active site or a built-in)
  Custom plans are saved on the server in data/spaces/<id>.json and loaded at start. Spaces routes: manager only.
  POST /api/scenario also takes `checkouts: CheckoutPatch[]` and `line: LineMode`; GET returns `checkouts`.
  GET  /api/line-paths                    → LinePreview[]   (active floor plan; staff may read it too)

Rooms and roles (when the server has FLOWLINE_ROOM, or FLOWLINE_PUBLIC=1 which makes a random code):
  GET  /api/health                        → Health          (public; CORS *)
  POST /api/join { code, name, role }     → Me              (sets the HttpOnly cookie flowline_session; 403 wrong code)
  GET  /api/me                            → Me              (401 {error:'join required'} when not joined; always 200 when open)
  POST /api/leave                         → { ok: true }    (clears the cookie)
  Without a session every other /api route is 401. role 'staff' may only call GET space/stream/tasks/history and
  POST tasks/{id}/ack|done|decline (anything else: 403 'Manager only'). Settings need header X-Admin-Pin matching
  FLOWLINE_ADMIN_PIN (403 otherwise; read-only if the server has no PIN). POST /api/plan: one in flight and 20/min per
  session; POST /api/recommend: 5/min per session; both answer 429 'Busy, try again in a moment'.
  Each session has its own Simulate snapshot (POST /api/plan with from 'live').
*/

// ---------------------------------------------------------------------------------------------
// Owner-facing planning: "what if it gets busier?" and "will the suggestion help?"
// ---------------------------------------------------------------------------------------------

/** Owner words for the walkway/entrance grade: A-B clear, C busy, D crowded, E-F blocked. */
export type Level = 'clear' | 'busy' | 'crowded' | 'blocked'

export type Situation =
  | 'as_now' // keep today's live demand (only with from: 'live')
  | 'normal' // quiet weekday, ~5 customers/min to the till
  | 'lunch_rush' // builds to 12/min between minutes 5 and 20
  | 'weekend' // steady 9/min
  | 'sale_day' // 11/min with a 14/min peak
  | 'bus_group' // normal, then a tour group: 25/min for 2 minutes at minute 8
  | 'staff_break' // lunch-rush demand and the only cashier takes a 2 min break at minute 6

export interface PlanRequest {
  from: 'live' | 'fresh' // start from the current floor, or an empty shop at 12:00
  situation: Situation
  crowd_pct: number // -50..100: scales customers and passers-by (+30 = 30% busier)
  lanes: number // 1..site's staffed till count
  minutes: number // 10..30
  service_s?: number // seconds per customer, default 10
  /** The owner's own change, applied at action_at_s (default 0 = straight away). Omit to let Flowline choose. */
  action?: WhatIfId
  action_at_s?: number
  /** from 'live': take a new frozen copy of the live floor (otherwise reuse the last copy) */
  recopy?: boolean

  // ---- Control panel mode. When `checkouts` or `line` is present the request is in panel mode:
  // ---- `situation`, `crowd_pct`, `lanes` and `action` are ignored, and two futures run with the
  // ---- same customers and the same random numbers: "Do nothing" (the floor as copied/started)
  // ---- and "Your change" (the checkouts and line below). `others` still holds the stock responses.
  /** Customers heading to the checkouts per minute (absolute). Default: as copied (live) or the site default. */
  customers_per_min?: number
  /** People walking through the walkway per minute. Default: as copied or the site default. */
  passers_per_min?: number
  /** Things that happen during the run, both futures. */
  events?: PlanEvent[]
  /** The owner's change: the wanted state of each listed checkout from `at_s` (default 0 = right away).
   *  `service_s` is how fast that checkout serves and applies to BOTH futures (a condition, not a change). */
  checkouts?: CheckoutPlan[]
  /** Line layout in "Your change" from `line_at_s` (default 0). "Do nothing" keeps the copied layout. */
  line?: LineMode
  line_at_s?: number
}

export type PlanEventKind = 'tour_group' | 'lunch_rush' | 'cashier_break' | 'group_in_walkway'
/** tour_group: ~25 extra customers over 2 min. lunch_rush: arrivals ramp to double over 5 min and stay.
 *  cashier_break: the first open staffed checkout closes for 2 min. group_in_walkway: 6 people stand in the walkway 90 s. */
export interface PlanEvent {
  kind: PlanEventKind
  at_s: number
}

export interface CheckoutPlan {
  id: string
  open: boolean
  service_s?: number
  at_s?: number
}

/** The starting point of a plan, so the control panel can show "now" values and reset to them. */
export interface PlanStart {
  clock: string
  customers_per_min: number
  passers_per_min: number
  checkouts: CheckoutState[]
  line: LineMode
}

/** people: [x, y, code] with code 0 shopper, 1 passer-by, 2 staff, 3 group, 4 waiting in line. */
export interface PlanSample {
  t: number // seconds from the start of the plan
  clock: string // "12:06:30"
  queue: number
  walkway: number // people per m², smoothed
  walkway_level: Level
  entrance_level: Level
  wait_s: number // estimated wait for someone joining now
  lanes_open: number
  people: [number, number, number][]
}

export interface PlanSummary {
  blocked_min: number // minutes the walkway was crowded or blocked (LOS D or worse)
  first_block_clock: string | null // when it first got crowded or blocked
  avg_wait_s: number // for people who joined during the plan
  peak_queue: number
  worst_entrance: Level
  extra_staff_min: number // staff-minutes beyond one cashier
  gave_up: number // people who left the line
  walkway_clear_from_s: number | null // stays clear from here to the end (0 = never crowded; null = still crowded)
  walkway_clear_clock: string | null // "12:06:30"
}

export interface PlanRun {
  label: string // "Do nothing" / "Open lane 2 at 12:04"
  action: WhatIfId
  action_at_s: number | null // when the action is taken (s from start); null = never
  samples: PlanSample[] // one every 2 s
  summary: PlanSummary
}

export interface PlanResult {
  situation_label: string // "Lunch rush, 30% busier, 1 till"
  demand_note: string // "Customers to the till: 6 → 16 per min; one till serves 6 per min"
  baseline: PlanRun // do nothing
  suggested: PlanRun // the best response, taken when Flowline would raise it
  others: { action: WhatIfId; label: string; summary: PlanSummary }[] // the remaining responses
  verdict: string // one plain sentence: "Opening checkout 2 at 12:04 keeps the walkway clear: blocked 9 min → 1 min; waits 4:10 → 1:20."
  computed_ms: number
  /** Always present: the state the plan started from (copied live floor or fresh site). */
  start: PlanStart
}
