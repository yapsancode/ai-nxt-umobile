# Flowline build checklist (to the finale)

Submission: **Thu 10 Dec 2026, 12:00**. This file is the source of truth for what is done and what
is missing. Tick an item only after it is **verified** (tests/build pass and checked in the app),
and put the commit next to it. If work stops (quota, time), everything unticked is still to do.

Legend: `[ ]` to do · `[~]` in progress (who/where) · `[x]` done and verified (commit) · `[-]` dropped (why)

Waves: **W1** runs first in parallel; **W2** needs W1's engine/API; **W3** joins, docs, demo.

## Decisions taken (change here if the team disagrees)

- History store: JSON day files in `data/history/` behind one interface; Postgres later.
- Footage: CUHK Mall dataset (research use, cite the paper) for count accuracy; own simulated
  floor for the demo; a real filmed queue is optional if someone films one with permission.
- 5G: architecture slide only, no live measurements.
- 3D: secondary view; the graph is the main view.
- "Floor team" is renamed **Team**. Service points keep the owner's word ("Checkout" in shops).

## 0. Clean-up first (W0): organise, simplify, speed; no behaviour change

Proof for every W0 item: `cargo test --workspace` passes, clippy clean, and the seeded CLI
evaluation (`cargo run --release -p sim -- --eval`) prints byte-identical output before and after.

- [x] W0 Split `sim/engine.rs` (2,611 lines) into modules: controls, agents/movement, arrivals, lines + service, actions, measures/forecast, log (`52f775c`)
- [x] W0 Split `sim/plan.rs` (1,627) into requests/validation, runs, panel mode, verdict text (`52f775c`)
- [x] W0 Split `sim/layout.rs` (1,168) by concern (lines/slots, spawns, site hints) (`52f775c`)
- [x] W0 Split `cloud/routes.rs` (1,368) by area: live/scenario, plan/whatif, sites/spaces, team/tasks, settings/ai, eval (`a60583f`)
- [x] W0 Split `web/src/api/types.ts` by domain and `styles.css` per page/component (re-exported, no import churn) (`a60583f`)
- [x] W0 Remove dead code and duplicate helpers found while splitting (6 unused helpers, 1 duplicate; `52f775c`)
- [~] W0 Speed: measured: 15-min supermarket plan ~4.8 s, 1,000 live steps ~350 ms. Hotspot = distance-field (Dijkstra) recompute in `Nav::field` (~60%). No safe fix yet; retry on a quiet machine
- [ ] Ongoing rule: no source file over ~600 lines; new features go in their own module (still over: `cloud/ai.rs` 673, `wasm/core.rs` 744)

Verified W0 myself: fmt + clippy clean, 117 tests pass at the time (228 at `a423055`), seeded eval identical to the baseline, web typecheck OK.

## Already built (before this checklist)

- [x] Live floor + Simulate (Before -> After, same customers) (`c01ff84`)
- [x] Checkouts by name, each with its own speed (`f4d1bc8`)
- [x] Floor-plan editor + Floor plans page (`6c4b15d`, `3ea384d`)
- [x] HY4 recommendations via CodeBuddy CLI, built-in fallback (`afcec3c`)
- [x] 3D/2D floor, shared session with roles, Results page
- [x] Crowd cap: nobody walks into a packed crowd (`b38d8a7`)

## 1. Simulation you can trust

- [~] W1 Behaviour controls: patience (walk away after N min / line > N), arrival pattern over the day, group size, browsing time, walking speed, self-checkout share, pass-through share
- [x] W1 Behaviour presets (weekday lunch, family weekend, ...) that set all of the above  *(code + tests, checked in the app where it has UI)*
- [x] W1 Realism: leave if the line LOOKS too long (balking)  *(code + tests, checked in the app where it has UI)*
- [x] W1 Realism: switch lines (jockeying)  *(code + tests, checked in the app where it has UI)*
- [x] W1 Realism: groups arrive together  *(code + tests, checked in the app where it has UI)*
- [x] W1 Realism: basket size sets service time; express lane  *(code + tests, checked in the app where it has UI)*
- [x] W1 Realism: time-of-day arrival curve  *(code + tests, checked in the app where it has UI)*
- [x] W3 One-page "How the simulation works" with sources (`docs/how-the-simulation-works.md`)

## 2. Graph as the main view

- [x] W1 Simple graph: line length, "walkway blocked" band, "clears at" label  *(code + tests, checked in the app where it has UI)*
- [x] W1 Detailed graph: peak marker, wait, A-F bands, Before vs After, events on the timeline, hover values  *(code + tests, checked in the app where it has UI)*
- [x] W1 Toggle simple/detailed; 3D becomes secondary  *(code + tests, checked in the app where it has UI)*
- [x] W1 Graph collapsible: floor is the main view; graph sits UNDER it and collapses to a one-line summary (checked at 1180x820: floor 434px -> 626px, graph 236px -> 44px; simple/detailed toggle still inside)

## 3. Save staff, not just add staff

- [x] W2 Target ("nobody waits > 3 min, walkway clear") -> cheapest move that meets it, scored by staff-minutes  *(code + tests, checked in the app where it has UI)*
- [x] W1 Low-cost moves in the engine: bagging helper, line-buster, send to self-checkout + 1 helper, express lane, borrow a shelf-stacker for 10 min (shared line and move line into aisle already exist)  *(code + tests, checked in the app where it has UI)*
- [x] W2 Staffing plan per 15 min: open just in time, close as soon as the line drains *(9 Dec: Erlang C per 15 min from history, holds through dips <= 30 min, fixed vs adaptive simulated on the same seeded customers; Results card + `GET /api/staffing`; numbers in challenge-coverage.md from real runs)*
- [x] W2 Quiet-time advice on Live: busy % per checkout, "Quiet: close Checkout N" (Send to Team / Check first in Simulate, verdict "frees a cashier"); refuses when only one is open *(9 Dec, browser-checked at 1180x820)*
- [x] Engine fix: a wedged customer could freeze a checkout at busy 100% on long runs; watchdog + regression test, eval byte-identical *(9 Dec)*
- [x] Video → sim: `detect_clip.py` (boxes only) → `clip_to_sim.py` (waiting, busy %, cashiers measured; service time / arrivals only when the clip shows them, else kept/estimated and labelled) → Simulate "From video" with dot replay and "Simulate from this clip" *(9 Dec, checked locally and on tuandev.app/flowline)*
- [ ] Video → sim gaps: no floor homography for this clip (feet out of frame), so no walking speed; a longer clip (2+ min) would measure arrivals and service time instead of estimating
- [x] W2 Cost vs benefit table (staff-min vs wait vs walk-aways vs walkway blocked), cheapest that meets the target highlighted  *(code + tests, checked in the app where it has UI)*

## 4. Space utilisation

- [x] W1 Per-zone metrics collected in the engine: occupancy over time vs capacity, dwell, dead areas, main routes, queue/route clashes  *(code + tests, checked in the app where it has UI)*
- [x] W2 Space-use view in the app *(space-use card; 9 Dec)*
- [ ] W2 Layout A vs B: same day, same customers, compare flow/waits/blocked/space used
- [ ] W2 HY4 layout suggestions, each checked by simulation before shown

## 5. Any kind of space

- [x] W1 Service point types: checkout, self-service kiosk, registration/ticket check, clinic desk (appointments + walk-ins), food stall; owner word per type  *(code + tests, checked in the app where it has UI)*
- [x] W1 Open-air plans (no walls needed; fences optional)  *(code + tests, checked in the app where it has UI)*
- [x] W2 Templates per space type: six built-in templates (concourse pop-up, supermarket, restaurant, clinic, kiosk hall, event entry), each with a sensor + network layout *(9 Dec)*
- [x] W1 Opening hours per floor plan (open, last entry, close)  *(code + tests, checked in the app where it has UI)*
- [x] W1 Closing: "close the line at 20:41 or after ~38 people" (live)  *(code + tests, checked in the app where it has UI)*
- [~] W2 Simulate closing: arrivals stop at cut-off, line drains; turned away, overtime, trade-off
- [x] W1 Kiosks: customers who need help, kiosk faults  *(code + tests, checked in the app where it has UI)*
- [ ] W2 Kiosk helper rule + plan kiosks/helpers for an expected crowd
- [x] W1 Barriers optional (none by default); line options worded for shops without posts  *(code + tests, checked in the app where it has UI)*
- [ ] W2 Visitor guidance as a simulated option (sign: "use the left entrance")

## 5b. Added 9 Dec evening (built; see `docs/challenge-coverage.md`)

- [x] Network layer on the floor (3D and 2D): cameras on Ethernet to an edge box, counts only; uplink wired / 5G / wired with 5G backup; staff phones on 5G. All simulated and labelled
- [x] Guided demo run (Guided run button, includes a Connect step)
- [x] Telegram alerts (optional), AI-worded when AI is on
- [x] AI switchable in Settings: own API key with presets, WorkBuddy/CodeBuddy CLI, or off; built-in text always the fallback

## 6. AI grounded in data

- [x] W1 History store (JSON day files, `data/history/`), synthetic history labelled as such for the demo  *(code + tests, checked in the app where it has UI)*
- [x] W1 Ask HY4 ("I expect 500 people today"): HY4 reads the question -> tools read history -> seeded simulation -> HY4 explains; numbers always from tools; same question = same numbers  *(code + tests, checked in the app where it has UI)*
- [x] W1 Ask HY4 box in the app  *(code + tests, checked in the app where it has UI)*
- [~] W2 HY4 answers staffing/kiosk/closing questions with the new plan tools
- Runtime AI is switchable in Settings (9 Dec): own API key (BYOK presets, `/api/ai/providers`) or the WorkBuddy/CodeBuddy CLI (`/api/ai/cli/status|check|login`, in-app sign-in window), or Off; plain-language Telegram alerts (PR #10); no tick changed.

## 7. Real footage

- [x] W1 Count accuracy on CUHK Mall dataset vs its hand labels; error figure on Results page (W2 shows it)  *(code + tests, checked in the app where it has UI)*
- [x] W1 Clip -> detect/track -> metres (4-point calibration) -> same records as the simulator  *(code + tests, checked in the app where it has UI)*
- [~] W2 Calibrate the simulator from the footage: people waiting, checkout busy %, cashiers, walking speed measured; arrivals and service time only from clips of 2+ min (null + why otherwise); patience not measured *(9 Dec)*
- [x] W2 Replay real tracks as dots (Simulate, sample clip, camera view) *(9 Dec)*
- [x] Upload your own clip (Floor plans → New from video): analysed on the server, clip + still deleted, draft floor plan opens in the editor with seen / assumed / HY4 tags; Simulate uses that floor's numbers *(9 Dec, `55aea62`; end to end on :8091 with the Auckland clip, ~100 s, draft passes the check; not on the public site: needs the server)*
- [x] W1 Check whether CodeBuddy CLI accepts images  *(code + tests, checked in the app where it has UI)*
- [x] W2 HY4 drafts a floor plan from a video frame; opens in the editor for a person to fix *(tracker places things in metres, HY4 names the place and objects on one blurred frame; no sizes from HY4)*

## 8. Team (renamed from Floor team)

- [x] W1 Rename "Floor team" -> "Team" everywhere people read it (API ids unchanged)  *(code + tests, checked in the app where it has UI)*
- [x] W1 Join by QR code on the supervisor screen, no app install  *(code + tests, checked in the app where it has UI)*
- [x] W1 Roster: name, role, status (free / on a task / offline), location, current task + how long, last seen  *(code + tests, checked in the app where it has UI)*
- [x] W1 Team members as markers on the 2D/3D floor  *(code + tests, checked in the app where it has UI)*
- [x] W1 Send a task to a person (nearest free suggested) or to everyone (first to accept takes it)  *(code + tests, checked in the app where it has UI)*
- [x] W1 Phone task card with a mini map and a pin; same pin on the supervisor's floor with state  *(code + tests, checked in the app where it has UI)*
- [x] W1 Staff location by tap ("I'm at Checkout 2")  *(code + tests, checked in the app where it has UI)*
- [x] W1 Confirm: Accept -> Done or "Can't, because..." (+ optional blurred photo); then check walkway and entrance  *(code + tests, checked in the app where it has UI)*
- [x] W1 Offline after ~30 s; task returns to unassigned; supervisor told  *(code + tests, checked in the app where it has UI)*
- [x] W1 Shift setup: names once, join code per shift, remove a person  *(code + tests, checked in the app where it has UI)*
- [ ] W2 Push alert to the phone (browser notification) so nobody has to watch a tablet

## 9. 5G (slide only)

- [x] W3 Architecture slide: counts up, HY4, task to phones, confirmation back (`docs/5g-architecture-slide.html`)
- [~] W1 Link-drop behaviour: edge keeps counting, simple rules still alert, data "uncertain", built-in advice instead of HY4 (check what exists)

## 10. Ship

- [~] W3 Team member's feedback (received 9 Dec 00:40, reviewed 9 Dec): still to apply: rename "Copy live again"; show where "Line into aisle" goes on the map before choosing; label the graph "Forecast replay" (1×/5×/20× = watch speed); show last-update age / round trip on the staff phone
- [ ] Bug: Simulate says "Closing a checkout ... is not a task for the team", but Live can now send close_checkout
- [ ] W3 Known gap: Simulate replay highlights the next checkout in order, not the one chosen
- [ ] W3 Known gap: a copied built-in plan uses generic 20 s service times
- [~] W3 Known gap: test on a real iPad / touch (editor gestures, Safari). Emulated touch verified 9 Dec at 1024x768 / 820x1180 / 768x1024 / 1366x1024 with touch events: all six pages fit with no scroll or overflow, 3D/Plan taps, graph collapse and editor load work. Real device + Safari still untested.
- [x] W3 Solo (in-browser) engine rebuilt (`npm run build:engine`, `node scripts/wasm-check.mjs` passes)
- [x] W3 End-to-end check of the joins between parts, on iPad size (Team flow, graph, Ask, Results checked at 1180x820)
- [x] W3 Evaluation re-run; eval output byte-identical to the baseline; pitch deck uses the real table
- [x] W3 Update `docs/challenge-coverage.md`, `AGENTS.md` commands, `docs/CODEBUDDY.md`
- [x] W3 Republish tuandev.app/flowline (9 Dec: `index-C1T-55u8.js`, css, wasm, favicon all verified 200; 3D opt-in works on the public site)
- [x] W3 Demo video rendered 9 Dec: `docs/flowline-why-video/renders/flowline-demo.mp4` (1920x1080, 87.2 s, H.264/AAC, 22 MB). HyperFrames `check` passes; frames at 6 s / 40 s / 82 s inspected. An earlier 83.6 s explainer (`docs/flowline-explainer-video/renders/flowline-explainer.mp4`) also exists.
- [x] W3 Pitch deck (`docs/pitch-deck.html`, 11 slides, numbers from real runs)
- [ ] W3 Update PR #2 (push commits, description) — needs your go-ahead
- [ ] W3 Submit by Thu 10 Dec 12:00

## Session notes (9 Dec 2026)

- Claude weekly quota exhausted during Wave 1 (resets 10 Dec 15:00, after the deadline); the remaining work was finished in this session without delegation.
- Final checks: fmt + clippy clean, 159 tests pass at the time (228 at `a423055`), eval identical, web typecheck + build OK, wasm engine rebuilt, public site republished.
- :8080 runs the new binary from `D:/flowline-w1-verify/release/cloud.exe`; `web/dist` is the published build.
- Unticked items are honest gaps, not hidden work. See `docs/challenge-coverage.md` for the judge-facing version.
- 9 Dec, local-first pass (no hackathon-repo GitHub changes): 3D floor fixed (`689d384`), public site republished, demo video rendered, emulated iPad/touch check done across six pages at four sizes.
- The ~20 commits after `umobile/flowline-2` are still local only. PR #2 is already MERGED; the "update PR #2" line is stale — the real remaining GitHub step is a decision on how to land the local commits, deferred by the owner.
