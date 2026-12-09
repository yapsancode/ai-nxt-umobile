# Flowline: build plan (7 Dec 2026)

> **Status 9 Dec:** this is the original plan; what is built and what is not is in `docs/CHECKLIST.md` and `docs/challenge-coverage.md`. Not built: Postgres/Timescale store, MQTT edge link, MCP tools, live camera ingest (`scripts/vision` is an offline pipeline), real 5G measurement.

**One line:** resource utilisation for shared spaces. Flowline reads how people move and matches checkouts and staff to demand: it opens capacity when a queue is about to block the through-passage, closes it and frees the cashier when the floor goes quiet, simulates each move before anyone acts, sends it to a named person, and checks the passage *and* the entrance afterwards. HY4 recommends; the supervisor decides.

*(Reframed 9 Dec from "queue spillover management": the same engine, now adapting both ways. The brief's queue → passage → second-checkout walkthrough stays the demo spine.)*

**Any space, set up by its owner.** Flowline is not tied to one shop. The owner or operator brings their own floor plan or event space, and everything (zones, grid, rules, simulator, 3D twin) is generated from it:

1. **Bring the space**: upload a plan image/PDF and set the scale with one known length (two clicks), or draw it with a simple editor (walls, doors, counters, barriers, shelves, stage), or start from a template: shop unit, concourse with pop-up counter, event hall.
2. **HY4 proposes zones** from the plan: entries/exits, queue areas at each service point, through-passages, stage or stand areas. The owner drags to adjust and confirms.
3. **Service points**: each counter, gate or registration desk gets a service time and lane count (feeds the simulator).
4. **Cameras**: place each camera on the plan and tap 4 matching floor points to map pixels to metres.
5. **Save as a site**; the Scenario Lab can then simulate that space before any camera is installed.

The data model is generic: a space is walls and fixtures in metres; zones are typed (entry, exit, queue, passage, service point, open area); rules and LOS apply to any passage-type zone; the simulator runs on any layout. The demo uses the organisers' shop layout plus one event-hall template to show it generalises.

**Demo floor plan:** the organisers gave a layout, not dimensions. Our 20 × 14 m unit, 2.00 m passage and 5.5 × 3 m queue zone are **assumed** example sizes; label them as such in the demo, and ask the organisers whether a reference size exists. Real deployments load the mall's tenancy plan or a phone LiDAR scan.

**Who for:** the mall's property operations supervisor (decides) and the floor team (acts, confirms on site). Challenge 01, AI NXT 2026.

**Positioning:** Xovis and V-Count already do queue length, predictive wait, path analytics and lane alerts. Flowline's difference is narrower and stronger: it models the queue's **effect on the shared passage**, simulates the response **before** acting, and verifies **both passage and entrance** afterwards.

**The result we had to prove:** less time with the passage blocked and a faster response than the usual "open a lane when it's long" rule. Measured in the Rust `sim` (`cargo run --release -p sim -- --eval`, 20 seeded runs, concourse, **simulated**; `docs/specs/eval-baseline-w0.txt`): walkway blocked 892 s with no system, 258 s with the simple rule, 133 s with Flowline; average wait 181 / 65 / 51 s; walk-aways 31.2 / 11.8 / 7.4 %. It does not win everywhere: on the supermarket template the simple rule blocks the walkway less (38 s vs 55 s) while Flowline's waits are shorter. The early Python toy model (`docs/archive/policy_sim.py`) is archived and superseded.

## What it does (the loop)

1. **Sense**: arrivals, people waiting, people passing (three separate measures) + 0.5 m floor grid.
2. **Alert**: passage crowding graded with Fruin LOS (watch C 0.43, alert D 0.72, critical E 1.08 p/m², smoothed); amber *Review* for a stationary group; every alert shows zone, reason, data age, confidence; stale zone = uncertain, missing = unknown.
3. **Forecast & simulate**: queue a few minutes ahead (arrivals vs checkout capacity); what-if for do nothing / open lane 2 / split line / reroute, with resulting LOS, wait and entrance effect.
4. **Recommend**: HY4 explains the pick with evidence from the data and past events; the supervisor decides.
5. **Act**: dispatch to the floor team's phone (sent / acknowledged / done).
6. **Verify**: passage and entrance checked; before/after kept in history.

## Stack

Decided unless marked **pick**: a current choice that a benchmark spike can still overturn. Decision history: `docs/decisions.md`.

| Layer | Choice |
|---|---|
| Core | Rust workspace, tokio, axum (REST + SSE), served on localhost |
| Dashboard | Browser: React + Vite, three.js r187 (WebGPU + TSL), R3F v10 beta (fallback v9), 2D architectural floor plan |
| Data | **Status 9 Dec:** history is JSON day files in `data/history/` (28 days per site); PostgreSQL + TimescaleDB + PostGIS via sqlx is planned, not built. Counts and grids only, no video |
| Simulator | Rust: collision-free speed model + checkouts as service stations; Erlang C sanity check; JuPedSim as reference |
| AI | Switchable in Settings (9 Dec): own API key (presets, default Tencent HY4 Flash via TokenHub), the WorkBuddy/CodeBuddy CLI, or off; built-in text is always the fallback. Read-only MCP tools are planned, not built |
| Edge link | **pick**: MQTT 5 (rumqttc + broker) vs Zenoh |
| Detection | **pick**: RF-DETR S/M (Apache-2.0) on ort + jamtrack-rs; fallback YOLO; spike in Phase 0 |
| Link | 5G slice (simulated and labelled in the demo) |
| Look | Hermes Ultramarine, professional digital twin, organisers' shop layout |

## Build order

**Phase 0: foundations (before features)**
- *(Not built: `docker-compose.yml` with Postgres + TimescaleDB + PostGIS and an MQTT broker. Deferred; history is JSON day files.)*
- `proto` crate with the record type from the brief, used by both `sim` and the detector.
- **Detector spike (1 day)**: export RF-DETR S to ONNX, run it on `ort` on the organisers' queue image and a sample clip on this Windows machine; record speed and count. If it fails, switch to YOLO.
- **CodeBuddy + hy4 spike**: one headless call with one MCP tool; record latency. Needs the TokenHub key.

**Phase 1: core loop on simulated data (must work end to end)**
1. Rust workspace: `proto` (record types), `space` (generic layout: walls, fixtures, typed zones, service points, in metres; JSON import/export), `sim` (Scenario Lab floor + presets, runs on any `space`), `cloud` (ingest, rules, LOS, alerts), `store` (Postgres schema + migrations; **not built**, JSON day files instead).
1b. Space setup screen: draw/edit a layout or upload a plan image with scale; templates (shop, concourse pop-up, event hall); HY4 zone proposal comes in Phase 2.
2. Dashboard: 2D floor plan, alert card, three measures, queue/LOS trend, event history.
3. Scenario Lab drawer: arrivals, to-checkout %, service time, lane 2, events, 5G vs Wi-Fi, seed; dispatch opens lane 2 in the simulated floor.
4. Forecast + what-if cards.
5. Evaluation screen: Flowline vs simple rule vs nothing, on the same seeded scenarios: passage blocked time, **missed and false queue alerts**, **time from obstruction to alert**, **operator decision time**, wait, abandonment, staff time.
6. "Data kept" panel in the app: what is stored (counts, grid values, positions, timestamps), what is never stored (video), retention (raw 30 days, rollups kept), and that Snap & suggest stills are blurred and discarded.
7. Post-action check: after every intervention, the passage **and** entrance are re-graded automatically and shown together.

**Phase 2: AI and Tencent**
8. hy4-flash alert and staff text (direct API).
9. MCP server with read-only tools (zone metrics, heatmap summary, similar events, run simulation, data quality) and CodeBuddy CLI + hy4 recommendation card. **Deterministic fallback card** built from the simulator's ranking, shown if HY4/CodeBuddy is slow (>8 s) or fails, so the demo never depends on a live round trip.
10. Floor-team phone view: task, acknowledge, done.

**Phase 3: real-world input and polish**
11. Detector on a synthetic/anonymised clip: RF-DETR on ort + jamtrack-rs → same records as `sim`. **Hand-label sample**: one 60–90 s clip, every 10th frame (~100 frames), two annotators, disagreements resolved; report count accuracy, MOTA/HOTA.
12. 3D digital twin (three.js) extruded from the floor plan; heatmap layers with LOS legend.
13. Snap & suggest (photo → detector count → HY4 arrangement), if time allows.

## Demo script (follows the organisers' three stages)

Scene: the brief's **pop-up counter beside the entrance** (Concourse pop-up template). Numbers follow the organisers' simulator: 6/min and 12/min, one checkout serving one person every 10 s; the alert card uses the brief's sample record (12:05–12:06, Checkout A, ~7 waiting, **20 s** overlap).

1. **Observe flow**: 6/min, queue in its zone, passage LOS B.
2. **Spot a queue**: rush to 12/min; forecast warns before the spill; alert with reason, data age, confidence.
3. **Respond**: what-if shows options; HY4 recommends open lane 2; dispatch; floor team taps done; lane opens; passage clears; entrance checked.

Simulator as built (`crates/sim`, verified with `cargo run -p sim -- --preset spot --event respond@300 --minutes 10`): lane 2 is a separate counter with its own line on the entrance side. When it opens, people at the back of line 1 move to it, so the line can briefly push toward the entrance (the brief's trap), which the post-action check reports. Preset 3 = lane 2 + rush easing to 8/min (labelled): at a steady 12/min, two 10 s tills only just keep up and the backlog does not drain. Seed 42 run: alert at 12:02:34, lane 2 open 12:05:20 (12 people moved), passage clear about 12:07:50.
4. **Proof**: evaluation vs the simple rule; toggle 5G vs crowded Wi-Fi to show stale data and a late alert.

## Pitch (max 10 slides, 8 required sections)

Show CodeBuddy usage, label simulated 5G, state data kept (counts only). Benefit slide: blocked-time and staff-time result from simulation. Cost analysis stays in `docs/cost-comparison.html` as backup, not in the product.

## Decision gates

- **8 Dec evening**: if R3F v10 beta + WebGPU isn't stable, switch to R3F v9 / WebGL2 (same three.js r187).
- **8 Dec evening**: if the RF-DETR spike fails on Windows, switch to YOLO.
- **9 Dec evening**: feature freeze; only fixes and the pitch after this. If CodeBuddy + hy4 tool calling isn't reliable, demo the direct API + deterministic fallback and show CodeBuddy in the build log.

## Not building (or only if everything else works)

Cost calculator in the app, GPUI/native app, Bevy, POS integration, customer signage (mock only), real 5G slice.

## Reference docs

`docs/README.md` (index) · `docs/decisions.md` · `docs/stack-research.md` · `docs/industry-research.md` · `docs/challenge-coverage.md` · `docs/ai-data-design.md` · `docs/scenario-lab.md` · `docs/architecture.html` · `docs/ai-vs-traditional.html` · `design/` (brief, floor plan, mockups)
