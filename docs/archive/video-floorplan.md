# Spec: upload a clip → analysed → new floor plan drafted from it (9 Dec)

Owner's flow: Floor plans → **New from video** → pick an MP4 → progress → the editor opens with a
**draft floor plan** built from what the camera saw, plus the measured numbers → owner checks and
saves → Simulate on that floor uses the clip's numbers.

Rules (AGENTS.md): metres and seconds; label everything estimated; privacy: the uploaded clip and
the still frame are deleted when analysis ends; only box coordinates, timestamps and the draft are
kept; HY4 only sees ONE still frame with every detected person blurred; HY4 never produces numbers
that end up in the plan's sizes (it names things and picks a side, the tracker gives positions).

## Pieces and owners

| Piece | Files (only these) | Owner |
|---|---|---|
| A. Analysis script | `scripts/vision/analyze_clip.py`, `scripts/vision/layout_from_tracks.py`, `scripts/vision/test_layout.py` | Python coder |
| B. Server: upload, job, HY4, draft check | `crates/cloud/src/video/*.rs`, `crates/cloud/src/routes/video.rs`, wiring in `routes/mod.rs`, `Cargo.toml` | orchestrator |
| C. Web: upload, progress, editor draft, Simulate | `web/src/pages/FloorPlans.tsx`, `web/src/components/VideoUpload.tsx` (new), `web/src/pages/FloorEditor.tsx`, `web/src/components/VideoStart.tsx`, `web/src/styles/*.css` | Web coder |
| Contract | `web/src/api/types/video.ts`, `web/src/api/client.ts` (video calls) | orchestrator (written before coders start) |

## A. `analyze_clip.py` (Python 3.12, `uv run` in `scripts/vision`)

```
uv run python analyze_clip.py --video <clip.mp4> --out <job_dir> [--fps 3] [--model small] [--max-seconds 120]
```

1. Detection + tracking exactly like `detect_clip.py` (reuse its code: factor the loop into a
   function `detect(video, fps, model, threshold, threads, max_seconds, progress)` in
   `detect_clip.py` is NOT allowed (other owner); copy the ~30-line loop instead). Stop after
   `--max-seconds` of video.
2. Progress: write `<job_dir>/progress.json` = `{"stage":"detect"|"layout"|"done"|"error","pct":0-100,"message":"…"}`
   at least every 10 processed frames (atomic: write `progress.tmp` then `os.replace`).
3. Still frame: pick the processed frame with the MOST detected people (ties: earliest). Blur every
   person box (expanded by 10 %) with a strong Gaussian blur (kernel ≥ 51 or box-size/3, odd) AND
   pixelate faces region (top 30 % of each box) to 12×12 blocks; downscale to max 1280 px wide; save
   `<job_dir>/still.png`. This is the ONLY image written, and the server deletes it after HY4.
4. `<job_dir>/boxes.json`: same shape as detect_clip.py's output.
5. Layout (`layout_from_tracks.py`, pure functions, no cv2/torch, unit-tested on synthetic tracks):
   - **Image → floor (no calibration):** pinhole camera, horizontal field of view 70° (assumed),
     person height 1.70 m (assumed). For a box NOT touching the top or bottom frame edge (≥ 4 px
     margin): `f = W / (2*tan(35°))`, depth `Z = f*1.70/h_px`, lateral `X = (cx - W/2)*Z/f`. For a
     box touching an edge, use the median `h_px` of that track's untouched boxes; if none, skip it.
     Floor point = (X, Z) in metres, camera at (0,0) looking +Z.
   - Smooth each track's floor points (median of 3) and compute speed.
   - **Stationary spells:** speed < 0.35 m/s for ≥ 3 s.
   - **Cashier:** a track stationary ≥ 50 % of the clip (or ≥ 20 s) whose spell positions sit
     within 1 m; take the longest such track; may be absent.
   - **Serving point:** cluster (0.8 m grid, merge neighbours) of stationary spells of OTHER tracks
     with the most distinct tracks, nearest the cashier if there is one. Its centre = lane `pos`.
   - **Line:** stationary spells of other tracks within 6 m of the serving point and not in the
     serving cluster; direction = PCA of those points (fallback: away from the camera, +Z); line
     zone = rectangle from 0.6 m behind the serving point along that direction to the furthest
     waiting point + 1 m, width 1.4 m.
   - **Walkway:** floor points with speed > 0.6 m/s that are outside the line zone; passage zone =
     a 2.0 m-wide band (assumed width if < 3 tracks moving) along the dominant movement direction
     (PCA of the moving points' velocity), placed through the median of moving points, clipped to the plan.
   - **Entrance side:** the plan side (left/right/front/back) where most tracks are first seen.
   - **Plan rectangle:** bounding box of all floor points + 1.5 m margin, snapped to 0.5 m, at
     least 8 × 6 m, at most 40 × 30 m. Shift so the origin is the inside back-left corner (x → right,
     y → front, as in `crates/space`). Camera position → `cameras[0]` (pos, dir_deg, fov_deg 70, range_m = max depth).
   - **Counter fixture:** 0.6 m deep × 1.8 m long rectangle between cashier and serving point
     (if no cashier: 0.8 m beyond the serving point, away from the line), kind `counter`, label "Checkout counter".
   - Every element records `source`: `"seen"` (from tracks) or `"assumed"` (fallback/default).
     Fallbacks when something is not seen: serving point at the centre of the people seen;
     line 3 m behind it; walkway 2 m in front; entrance on the side nearest the walkway end.
6. Output `<job_dir>/draft.json`:

```json
{
  "space": { …a full Space as in crates/space (id "", name "From video: <file stem>",
             assumed_dimensions: true, walls (4, 0.15 m), openings [one door, label "Entry", 1.6 m wide],
             fixtures [counter], zones [queue "Line", passage "Walkway", entry "Entrance", service "Checkout"],
             service_points [{id:"sp1",label:"Checkouts",lanes:[{id:"c1",pos:[x,y],kind:"staffed",label:"Checkout 1"}]}],
             cameras [ … ] } ,
  "found": [ {"what":"Checkout (where customers pay)","source":"seen","detail":"14 customers stopped here"}, … ],
  "measured": { same keys as scripts/vision/clip_to_sim.py's measured.json "observed", "service_time",
                "arrivals", plus "walk_speed": {"value_m_s": median moving speed or null, "status", "why"},
                "people_tracked", "duration_s", "processed_fps", "detector", "tracker" },
  "assumptions": ["Sizes from people's height (1.70 m) and a 70° lens: about ±30 %.", …],
  "privacy": "The clip and the still frame are deleted after analysis; only positions and timestamps were kept."
}
```

   Service time / arrivals measured exactly like `clip_to_sim.py` but from the serving point and
   line found in metres (stints at the serving cluster; first sightings in the line zone),
   with the same `MIN_*` honesty rules (null + why when not enough events).
7. Exit 0 on success with progress `done`; on failure write progress `error` with a plain message and exit 1.
8. Checks: `uv run python -m pytest test_layout.py -q` (synthetic tracks: a line of 4 people
   behind a serving spot + a cashier + 6 walkers → serving point within 0.5 m, line direction
   within 20°, plan passes basic shape checks: every zone/lane/fixture inside the rectangle);
   then a real run on `.cache/clip/auckland-checkout.mp4` with `--fps 3 --max-seconds 36`, which
   must finish with a draft. Report its `found` list.

## B. Server (Rust, `crates/cloud`)

- `POST /api/video` — body = raw video bytes (`Content-Type: video/*` or `application/octet-stream`),
  header `X-File-Name` (optional). Max 200 MB. Manager only (same guard as other POSTs). Saves to
  `<data>/video-jobs/<job>/clip.<ext>` (git-ignored `data/`), starts the job, returns
  `{"job":"<id>"}` (202). One job at a time: 409 "A clip is already being analysed." if busy.
- `GET /api/video/{job}` → `VideoJob` (below). Poll every 2 s.
- Job: spawn `uv run python analyze_clip.py --video … --out <job dir>` in `scripts/vision`
  (files for stdout/stderr, not pipes; kill on timeout 15 min). Progress = the script's progress.json.
  Then stage `hy4`: if AI is on and `still.png` exists, ask CodeBuddy (`hy4-flash`, image via `@still.png`
  in the CLI's work dir) for strict JSON `{"place":"supermarket checkout|cafe counter|ticket desk|clinic reception|other",
  "objects":[…short nouns…],"entrance_side":"left|right|front|back|unknown","notes":"one sentence"}`;
  validate; apply: lane kind from place (checkout→staffed, ticket→ticket_check, clinic→clinic_desk,
  cafe→food_stall), plan name "<Place> (from video)", entrance side only if the tracker had no
  evidence, `found` += `{"what":"…","source":"hy4"}`. HY4 failure/timeout → skip with a note, never fail the job.
  Then delete `clip.*` and `still.png`, run `sim::check_space` on the draft; if it fails, keep the
  draft anyway (the editor shows the errors).
- After the owner saves the plan, the web calls `POST /api/video/{job}/attach {"site_id":"custom-N"}`;
  the server stores `measured` + `found` as `<data>/video/<site_id>.json`.
  `GET /api/video/site/{site_id}` → that file or 404. Used by Simulate.

## Contract (`web/src/api/types/video.ts`)

```ts
export type VideoStage = 'queued' | 'detect' | 'layout' | 'hy4' | 'done' | 'error'
export interface VideoFound { what: string; source: 'seen' | 'assumed' | 'hy4'; detail?: string }
export interface VideoMeasured { … as draft.json "measured" … }
export interface VideoDraft { space: Space; found: VideoFound[]; measured: VideoMeasured; assumptions: string[]; privacy: string; check?: SpaceCheck }
export interface VideoJob { job: string; stage: VideoStage; pct: number; message: string; elapsed_s: number; file_name: string | null; draft: VideoDraft | null; error: string | null }
export interface VideoSite { site_id: string; clip: string; measured: VideoMeasured; found: VideoFound[] }
```
`api.videoUpload(file: File): Promise<{job:string}>`, `api.videoJob(id)`, `api.videoAttach(job, siteId)`,
`api.videoForSite(siteId): Promise<VideoSite | null>` (null on 404 / solo).

## C. Web

- Floor plans page: button **New from video** next to "New floor plan". Solo mode (public site):
  button disabled with title "Needs the Flowline server (runs on your laptop)", and a link to the
  sample in Simulate.
- `VideoUpload.tsx` modal/card: file picker (accept `video/*`), privacy line, Upload → progress
  bar with stage words (Finding people · Drawing the floor · HY4 looks at one blurred frame · Done),
  elapsed seconds, typical "2–4 min for a 1-minute clip". On done → stash the draft in
  `sessionStorage['flowline.videoDraft']` (`{job, draft}`) and go to `#/floors/edit?video=<job>`.
- Editor: `?video=<job>` → load the stashed draft into the editor as a NEW plan (name from draft),
  show a dismissable side card "Drafted from video": the `found` list with a tag per item
  (seen = green "seen", assumed = amber "assumed", hy4 = blue "HY4"), the `assumptions`, the
  measured numbers (measured / not in clip), and "Check sizes before saving". After a successful
  save, call `api.videoAttach(job, saved.id)`.
- Simulate `VideoStart`: when the active site has `api.videoForSite(space.id)` → show THAT clip's
  numbers ("From this floor's video") and the button **Use the video's numbers** (customers per
  minute and service time from the clip when measured); else the bundled Auckland sample, button
  renamed **Use these numbers** with the line "Sample clip: its numbers, run on this floor plan".
  Keep the dot replay for the sample only.
- Strings: "Checkout", never "Till". 8 px grid, existing tokens, no new colours.
