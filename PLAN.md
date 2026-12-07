# Flowline: build plan (7 Dec 2026)

**One line:** queue spillover management for shared spaces. Flowline spots when a checkout queue starts blocking the through-passage, forecasts it before it happens, tests responses, and gets staff acting in time; then checks the passage *and* the entrance actually cleared.

**Any space, set up by its owner.** Flowline is not tied to one shop. The owner or operator brings their own floor plan or event space, and everything (zones, grid, rules, simulator, 3D twin) is generated from it:

1. **Bring the space**: upload a plan image/PDF and set the scale with one known length (two clicks), or draw it with a simple editor (walls, doors, counters, barriers, shelves, stage), or start from a template: shop unit, concourse with pop-up counter, event hall.
2. **HY4 proposes zones** from the plan: entries/exits, queue areas at each service point, through-passages, stage or stand areas. The owner drags to adjust and confirms.
3. **Service points**: each counter, gate or registration desk gets a service time and lane count (feeds the simulator).
4. **Cameras**: place each camera on the plan and tap 4 matching floor points to map pixels to metres.
5. **Save as a site**; the Scenario Lab can then simulate that space before any camera is installed.

The data model is generic: a space is walls and fixtures in metres; zones are typed (entry, exit, queue, passage, service point, open area); rules and LOS apply to any passage-type zone; the simulator runs on any layout. The demo uses the organisers' shop layout plus one event-hall template to show it generalises.

**Demo floor plan:** the organisers gave a layout, not dimensions. Our 20 × 14 m unit, 2.00 m passage and 5.5 × 3 m queue zone are **assumed** example sizes; label them as such in the demo, and ask the organisers whether a reference size exists. Real deployments load the mall's tenancy plan or a phone LiDAR scan.

**Who for:** the mall's property operations supervisor (decides) and the floor team (acts, confirms on site). Challenge 01, AI NXT 2026.

**Positioning:** existing products (V-Count, Xovis, Axis…) count the queue and alert when it is long. Flowline manages the queue's effect on the shared space, acts *before* the spill, and shows the trade-off of each response.

**The result we must prove:** less time with the passage blocked and a faster response than the usual "open a lane when it's long" rule. Simulation so far: half the blocked time of that rule, about the same as running two tills all lunch with ~28% less cashier time.

## What it does (the loop)

1. **Sense**: arrivals, people waiting, people passing (three separate measures) + 0.5 m floor grid.
2. **Alert**: passage crowding graded with Fruin LOS (watch C 0.43, alert D 0.72, critical E 1.08 p/m², smoothed); amber *Review* for a stationary group; every alert shows zone, reason, data age, confidence; stale zone = uncertain, missing = unknown.
3. **Forecast & simulate**: queue a few minutes ahead (arrivals vs checkout capacity); what-if for do nothing / open lane 2 / split line / reroute, with resulting LOS, wait and entrance effect.
4. **Recommend**: HY4 explains the pick with evidence from the data and past events; the supervisor decides.
5. **Act**: dispatch to the floor team's phone (sent / acknowledged / done).
6. **Verify**: passage and entrance checked; before/after kept in history.

## Stack (decided)

| Layer | Choice |
|---|---|
| Core | Rust workspace, tokio, axum (REST + SSE), served on localhost |
| Dashboard | Browser: React + Vite, three.js r187 (WebGPU + TSL), R3F v10 beta (fallback v9), 2D architectural floor plan |
| Data | PostgreSQL + TimescaleDB + PostGIS via sqlx; counts and grids only, no video |
| Simulator | Rust: collision-free speed model + checkouts as service stations; Erlang C sanity check; JuPedSim as reference |
| AI | Tencent HY4 via TokenHub: **hy4-flash** direct API for fast text; **hy4 via CodeBuddy CLI headless + MCP tools** for the recommendation (direct API as fallback) |
| Link | 5G slice (simulated and labelled in the demo) |
| Look | Hermes Ultramarine, professional digital twin, organisers' shop layout |

Open, current picks: **MQTT 5** (vs Zenoh) for the edge link, **RF-DETR** (vs YOLO26) for detection.

## Build order

**Phase 1: core loop on simulated data (must work end to end)**
1. Rust workspace: `proto` (record types), `space` (generic layout: walls, fixtures, typed zones, service points, in metres; JSON import/export), `sim` (Scenario Lab floor + presets, runs on any `space`), `cloud` (ingest, rules, LOS, alerts), `store` (Postgres schema + migrations).
1b. Space setup screen: draw/edit a layout or upload a plan image with scale; templates (shop, concourse pop-up, event hall); HY4 zone proposal comes in Phase 2.
2. Dashboard: 2D floor plan, alert card, three measures, queue/LOS trend, event history.
3. Scenario Lab drawer: arrivals, to-checkout %, service time, lane 2, events, 5G vs Wi-Fi, seed; dispatch opens lane 2 in the simulated floor.
4. Forecast + what-if cards.
5. Evaluation screen: Flowline vs simple rule vs nothing (blocked time, time to alert, wait, abandonment, staff time).

**Phase 2: AI and Tencent**
6. hy4-flash alert and staff text (direct API).
7. MCP server with read-only tools (zone metrics, heatmap summary, similar events, run simulation, data quality) and CodeBuddy CLI + hy4 recommendation card; measure latency.
8. Floor-team phone view: task, acknowledge, done.

**Phase 3: real-world input and polish**
9. Detector on a synthetic/anonymised clip: RF-DETR on ort + jamtrack-rs → same records as `sim`; hand-label a sample for count accuracy.
10. 3D digital twin (three.js) extruded from the floor plan; heatmap layers with LOS legend.
11. Snap & suggest (photo → detector count → HY4 arrangement), if time allows.

## Demo script (follows the organisers' three stages)

1. **Observe flow**: 6/min, queue in its zone, passage LOS B.
2. **Spot a queue**: rush to 12/min; forecast warns before the spill; alert with reason, data age, confidence.
3. **Respond**: what-if shows options; HY4 recommends open lane 2; dispatch; floor team taps done; lane opens; passage clears; entrance checked.
4. **Proof**: evaluation vs the simple rule; toggle 5G vs crowded Wi-Fi to show stale data and a late alert.

## Pitch (max 10 slides, 8 required sections)

Show CodeBuddy usage, label simulated 5G, state data kept (counts only). Benefit slide: blocked-time and staff-time result from simulation. Cost analysis stays in `docs/cost-comparison.html` as backup, not in the product.

## Not building (or only if everything else works)

Cost calculator in the app, GPUI/native app, Bevy, POS integration, customer signage (mock only), real 5G slice.

## Reference docs

`docs/stack-research.md` · `docs/industry-research.md` · `docs/challenge-coverage.md` · `docs/ai-data-design.md` · `docs/scenario-lab.md` · `docs/architecture.html` · `docs/ai-vs-traditional.html` · `design/` (brief, floor plan, mockups)
