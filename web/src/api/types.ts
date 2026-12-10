// Flowline API contract. The Rust server (crates/cloud) serialises exactly these shapes (snake_case).
// All coordinates are metres on the floor plan: origin = inside back-left corner, x → right, y → front.
// Split by domain under ./types/; import from '../api/types' as before.

export * from './types/floor'
export * from './types/live'
export * from './types/scenario'
export * from './types/sites'
export * from './types/advice'
export * from './types/settings'
export * from './types/plan'
export * from './types/team'
export * from './types/ask'
export * from './types/history'
export * from './types/video'
export * from './types/checkin'

/*
Video (docs/specs/video-floorplan.md):
  POST /api/video  (raw bytes, X-File-Name) → {job}   ·  GET /api/video/{job} → VideoJob
  POST /api/video/{job}/attach {site_id}             ·  GET /api/video/site/{site_id} → VideoSite | 404

Endpoints (all JSON; dev server proxies /api to http://localhost:8080):
  GET  /api/space                         → Space
  GET  /api/stream                        → SSE, event "frame", data Frame, ~4 per second
  GET  /api/scenario                      → ScenarioControls
  POST /api/scenario  Partial<ScenarioControls> & { preset?: Preset; event?: ScenarioEvent; reset?: boolean } → ScenarioControls
  GET  /api/whatif                        → WhatIf          (forks the live state, runs 10 min ahead)
  POST /api/recommend                     → Recommendation  (the configured model / fallback)
  POST /api/dispatch  { action: WhatIfId } → Task
  POST /api/tasks/{id}/ack | /done | /decline → Task      (done applies the action to the floor)
  GET  /api/tasks                         → Task[]
  GET  /api/history                       → HistoryEvent[]
  GET  /api/evaluation                    → Evaluation      (seeded runs; may take ~1-2 s)
  GET  /api/ai/providers                  → ProviderPreset[]
  GET  /api/settings                      → Settings
  POST /api/settings  Partial<Settings> & { api_key?: string } → Settings
  POST /api/settings/test                 → SettingsTest
  GET  /api/data-kept                     → DataKept
  GET  /api/archive                       → ArchiveStatus   (session database on/off, row counts)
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
