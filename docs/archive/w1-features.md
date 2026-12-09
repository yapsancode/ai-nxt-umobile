# Wave 1 spec: engine features, Team, history + Ask HY4, graph, footage

Read first: `AGENTS.md`, `docs/CHECKLIST.md` (items marked W1), this file. Wave 0 split the big
files into modules; work in the module that owns the concern, and keep every file under ~600 lines
(new features go in new modules).

Shared rules for every W1 agent:
- Units metres and seconds. Plain owner words in anything a person reads ("Checkout", "Team").
- Deterministic: every random choice goes through the seeded `Rng`. Same inputs + seed = same output.
- **Defaults must reproduce today's behaviour exactly**: with every new setting at its default the
  seeded eval (`cargo run --release -p sim -- --eval`) must print the same table as
  `docs/specs/eval-baseline-w0.txt` (ignore the timing line). New behaviour is opt-in.
- `cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  must pass. Use your own `CARGO_TARGET_DIR` (given in your task). Never kill `cloud.exe`/port 8080.
- Web agents: `npm run -s typecheck` only; never `npm run build`. Must tolerate an OLD server
  (missing fields/endpoints -> hide the feature, no crash).
- Do not edit `docs/CHECKLIST.md`; report which items you finished and how you verified them.
- Contract changes: only the agent that owns a file edits it; others report the exact change needed.

## A. Engine (owner: sim agent; `crates/sim`, `crates/space`)

### A1 Behaviour (`Behaviour` struct inside `Controls`, `#[serde(default)]`)
| field | meaning | default (= today) |
|---|---|---|
| `patience_min: Option<f64>` | a person in line leaves after this many minutes of waiting | `None` (today's line-length rule only) |
| `balk_at: Option<u32>` | an arriving buyer who sees more than N in the shortest line leaves (counted as `balked`) | `None` |
| `jockey: bool` | a person in line moves to another open line that is >= 3 shorter (at most once, only from the back half) | `false` |
| `group_size: (f64, f64)` | people per arriving party, uniform range; a party walks together and pays as one (service time x 1.3 for a group) | `(1,1)` |
| `basket: Option<(f64,f64)>` | items per basket range; service time scales with items around the mean | `None` |
| `express_max_items: Option<u32>` + which checkout ids are express | express lane | `None` |
| `browse_s: Option<(f64,f64)>` | browsing time override | `None` (layout default) |
| `walk_speed` | already exists | 1.3 |
| `self_share: Option<f64>` | share of buyers who choose self-checkout when one is open | `None` (today's rule) |
| `pass_share` | through-passers are already `passers_per_min`; keep | — |
| `arrival_curve: Option<Vec<(f64 /*min from start*/, f64 /*per min*/)>>` | piecewise-linear arrivals over the day; overrides `checkout_per_min` when set | `None` |

Presets (`BehaviourPreset`): `weekday_lunch`, `family_weekend`, `elderly_morning`, `event_burst`,
each a named bundle of the above; list them with labels for the UI.

Counters added to the summary: `balked`, `reneged` (patience), `jockeyed`.

### A2 Service point kinds and any space
- `space::LaneKind` gains: `kiosk` (self-service; `assist_share`, `assist_extra_s`), `registration`,
  `ticket_check`, `clinic_desk` (`appointments: Vec<f64>` arrival times + walk-ins), `food_stall`
  (two steps: order then pickup wait `pickup_s`). Existing `staffed`/`self_checkout` unchanged.
- Each kind has an owner word: Checkout, Self-checkout, Kiosk, Registration, Ticket check, Counter,
  Food stall (`fn owner_word(kind)` in `space`). Per-lane `label` still wins.
- Open-air plans: a space with no walls must pass `check` (boundary = the plan rectangle; fences
  are optional fixtures of kind `barrier`). Add a test plan "kiosk field" (40 x 30 m, 4 kiosks,
  no walls).
- Barriers: optional; `Barrier::None` is the default for NEW plans and the editor (existing demo
  sites keep their current barrier setting so the eval does not move). Line modes that need posts
  (`shared`) are only offered when the plan has barriers; `folded` is described as "staff guide
  the line" when there are none (wording only, owner = web agent; expose `plan.has_barriers`).
- Kiosk faults: event `kiosk_fault { lane_id, minutes }` takes a kiosk out of service.
- Customers who need help at a kiosk wait for a helper (staff with role `helper`) or take
  `assist_extra_s` longer when none is present.

### A3 Opening hours and closing
- `Hours { open: "HH:MM", last_entry: Option<"HH:MM">, close: "HH:MM" }` per space (optional).
- `fn cutoff(&Sim) -> Cutoff { close_line_at: clock, or_after_people: u32, served_by_close: bool }`:
  from the current line length, open service points and service times (Erlang-style estimate,
  checked by a short seeded look-ahead) so everyone in line is served by `close`.
- In a run: after `last_entry` (or a cut-off time passed in), no new buyers join lines (they are
  counted `turned_away`); lines drain; report `overtime_s` (last service end - close).

### A4 Low-cost moves (new actions, same `apply_action` path as the others)
`bagging_helper { lane_id }` (service time x 0.75 at that lane, costs 1 staff),
`line_buster { lane_id }` (pre-scan: service x 0.8 for the next people in that line, costs 1 staff),
`to_self_checkout` (staff member redirects: `self_share` +0.3 while active, 1 helper),
`express_lane { lane_id }`, `borrow_staff { lane_id, minutes }` (opens a closed checkout for N
minutes then closes it; costs N staff-minutes). The factors are ASSUMPTIONS: put them in one
`assumptions.rs` with a comment and expose them in the API so the UI can label them.
Every action reports `staff_cost_min` so plans can rank by cost.

### A5 Space-use metrics (collected during any run)
Per zone and for the whole floor, sampled every 5 s: occupancy (people) and occupancy / capacity
(capacity = area x 1.08 p/m², LOS D threshold), mean and p90 dwell, share of time unused
(occupancy 0), queue/route clash seconds (queue zone people inside the passage zone), and a
coarse "where people walk" grid (1 m cells, visits count). Return as `SpaceUse` in run summaries.

### A6 Layout A vs B
`fn compare_layouts(a: &Space, b: &Space, req: &PlanRequest) -> LayoutComparison`: same customers
(same seed and arrival stream), both run; summaries + `SpaceUse` side by side. Both spaces must
pass `check`.

## B. Server (owner: cloud agent; `crates/cloud`)

### B1 Team
Extend presence (auth module) into a roster: `TeamMember { id, name, role, status: free|on_task|offline,
location: Option<{label, x, y}>, task_id, task_since, last_seen }`.
- `GET /api/team` roster (manager); `POST /api/team/location {label|x,y}` (self);
  `POST /api/tasks` gains `assignee: Option<member id>` (`None` = everyone, first accept takes it);
  `GET /api/team/suggest?x=&y=` nearest free member.
- Offline: no stream and no request for 30 s -> `offline`; their open task returns to unassigned
  and a log event "Aisha went offline; task back to unassigned" is emitted.
- Shift: `POST /api/team/roster {names[]}` (manager), `POST /api/team/remove {id}`; join code per
  shift = the existing room code; `GET /api/join-qr` returns the join URL (the web renders the QR).
- Task card data includes `{x, y, label}` for the pin and a state `sent|accepted|on_way|done|cant`
  with `cant_reason`.

### B2 History store
`data/history/<site_id>/<YYYY-MM-DD>.json` day summaries: arrivals per 15 min, served, mean/p90
wait, peak line + time, walkway blocked minutes, service time mean, staffing per 15 min.
- Written by the live sim at "end of day" and by a generator `sim --gen-history <site> --days 28`
  that produces SYNTHETIC days from seeded runs (weekday/weekend patterns) and marks
  `"synthetic": true` in every file. UI must show "synthetic history" when it is.
- Read API (read-only): `GET /api/history?site=&from=&to=&weekday=` and
  `GET /api/history/profile?site=&weekday=` (mean arrivals per 15 min over matching days).

### B3 Ask HY4 (grounded)
`POST /api/ask { question }` ->
1. HY4 (CodeBuddy CLI, `hy4-flash`) turns the question into a STRICT JSON intent:
   `{ kind: "expected_crowd"|"staffing"|"closing"|"kiosks"|"layout"|"other", expected_people?, date?,
      weekday?, open?, close?, target_wait_min? }`. Validate; on failure use a regex fallback
   ("(\d+) people", weekday names, times).
2. The server (no AI) builds the arrival curve: history profile for that weekday scaled so the day
   totals `expected_people` (or the profile as is); runs the seeded plan(s) with fixed seeds.
3. HY4 writes 2-4 plain sentences from the RESULT JSON only (numbers must appear verbatim in the
   result; reject the text if it contains a number not in the result -> fall back to a template).
Response: `{ intent, inputs_used: {days_used, synthetic, profile}, result, answer, source }`.
Same question + same data -> identical `result`. Test that.

## C. Web (owner: web agent; `web/src`)
- C1 Graph: one chart component used by Simulate (and Live trend): simple (line length, blocked
  band, "clears at") and detailed (peak marker + value/time, wait, A-F bands, Before dashed vs
  After solid, event markers, hover tooltip with all values). Toggle persists. Axes with units.
  3D/2D floor becomes a smaller secondary panel on Simulate.
- C2 Team: rename "Floor team" -> "Team" everywhere people read it; roster panel for the manager;
  QR join (render the join URL as a QR, no external service; a tiny QR encoder lib is fine if MIT
  and pinned, say why); team markers on the 2D floor (3D if simple); send-to-person with the
  suggested nearest; phone task card with mini top-down map + pin; "I'm at ..." picker; Accept ->
  Done / Can't because; offline badges.
- C3 Ask HY4 box (on Live and Simulate): question field, examples ("I expect 500 people today"),
  answer with "based on N past Wednesdays (synthetic)" and a button "Open in Simulate" that loads
  the inputs used.
- C4 Barrier wording: without barriers show "Staff guide the line" instead of "Fold the line" and
  hide "Shared line".

## D. Footage (owner: vision agent; `scripts/vision/`, `docs/vision.md`, `docs/results/`)
- D1 CUHK Mall dataset (research use; cite Chen, Loy, Gong, Xiang, BMVC 2012 / CVPR 2013): download
  frames + ground truth (head points), run a person detector (licence must allow it: e.g. RF-DETR
  Apache-2.0; NOT Ultralytics AGPL), count per frame inside the dataset ROI, report MAE, MAPE and
  per-frame CSV to `docs/results/count-accuracy.json`. Python via `uv`, pinned deps.
- D2 Clip pipeline: video -> detections -> tracks (ByteTrack-style, permissive licence) -> image
  points -> metres via a 4-point homography from a JSON calibration -> per-zone records in the
  Flowline record format (`{window, zone, waiting_est, arrivals_per_min, passing_per_min,
  passage_overlap_s, frame_ts, confidence, status}`) + tracks JSON. Demo it on a clip rendered
  from our own simulated floor (top-down) or a MEVA clip (CC BY 4.0). No video or images are
  stored; faces never leave the script.
- D3 Check whether the CodeBuddy CLI accepts an image (flag or @path); write the finding to
  `docs/vision.md`.
