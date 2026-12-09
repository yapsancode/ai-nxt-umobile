# Flowline vs Challenge 01 brief

Source: https://krackeddevs.com/ainxt/challenges/visitor-flow (read 7 Dec 2026; re-checked 9 Dec 2026).
**Last updated: 9 Dec 2026.** Status describes the running prototype, not the plan.

Legend: ✅ built and verified · ⚠️ partly / simulated only · ❌ missing.

Everything numeric on screen comes from a seeded simulation and carries a **SCENARIO** badge. The
one exception is the count-accuracy card on Results, which comes from real labelled footage.

## The scenario (the demo's three beats)

| Brief | Flowline | Status |
|---|---|---|
| Mall concourse with a pop-up counter near an entrance | Concourse pop-up template (20 × 14 m, **assumed**, labelled on the floor) | ✅ |
| Beat 1: queue stays in its zone, passage usable | Calm live floor / Simulate | ✅ |
| Count arrivals, people waiting and people passing through as separate measures | Three separate measures in the record type and the dashboard | ✅ |
| Beat 2: queue grows toward the entrance and crosses the through-route; **how long the overlap lasts** | Live alert, Before/After graph with a blocked band and a "clears at" label, overlap timer | ✅ |
| Beat 3: supervisor opens a staffed second checkout; arrivals split; passage clears | Simulate / dispatch to the Team; per-checkout open states | ✅ |
| **Check whether the blockage shifts toward the entrance** | Passage and entrance are re-graded after every intervention | ✅ |

## Who decides, and what they need

| Brief | Flowline | Status |
|---|---|---|
| Property ops supervisor decides whether to send staff | Supervisor dashboard; HY4 recommends, human decides | ✅ |
| Floor team confirms what they see on site | **Team** page: QR join, roster, task with a pin on a mini map, Accept → On the way → Done / "Can't, because…" | ✅ |
| Alert gives **zone, reason, how recent, how reliable** | Zone, reason, confidence, frame age | ✅ |
| Show how the prototype flags uncertainty, and state what data it retains and why | "Review" before red, `uncertain` with "last observation N s ago", `unknown` for missing counts, and an in-app "Data kept" panel | ✅ |

## Data

| Brief | Flowline | Status |
|---|---|---|
| Synthetic or anonymised clip, simple floor plan | Simulated floor is the default; floor-plan editor draws any space | ✅ |
| Timestamped counts by zone streamed over 5G | SSE stream of frames; the 5G link is **simulated** and labelled; the architecture slide explains the real link | ⚠️ |
| Sample record: window, zone, ~7 waiting, 20 s overlap, recent frame timestamp, confidence | `proto` record format, emitted by the simulator and by the video pipeline | ✅ |
| Video pipeline: clip → tracks → metres → zone records | `scripts/vision/pipeline.py`, demo on a MEVA clip (CC BY 4.0) with an assumed calibration | ⚠️ demo only |
| Hand-label a short sample and compare estimated counts with labels | CUHK Mall dataset, all 2,000 frames vs head dots: MAE 10.02, MAPE 30.5%, bias −9.98. Shown honestly as a baseline that undercounts dense crowds | ✅ |

Record format (in `proto`, emitted identically by `sim` and the detector pipeline):
```json
{ "window": "12:05-12:06", "zone": "checkout_a", "waiting_est": 7, "arrivals_per_min": 12,
  "passing_per_min": 18, "passage_overlap_s": 20, "frame_ts": "12:05:58.6",
  "confidence": 0.87, "status": "ok | uncertain | unknown" }
```

## Screens

| Brief | Flowline | Status |
|---|---|---|
| Floor plan with entry, queue and passage zones | 2D plan (3D digital twin optional; public site defaults to 2D) | ✅ |
| Queue-length trend | "Line and walkway over time": simple / detailed, axes with units, peak, events, hover | ✅ |
| Short alert explaining what changed | Alert panel + HY4 answer with numbers from tools | ✅ |
| Event history to compare before/after the second checkout | Before → After table, chart, and event log | ✅ |
| Show the timestamp, estimated queue size and overlap that led to the alert | Hover values on the detailed graph and the alert card | ✅ |

## Edge cases the brief names

| Brief | Flowline | Status |
|---|---|---|
| A brief stationary group may look like a queue: use **position and duration** to **ask for a review** | Amber Review before red | ✅ |
| Uncertain zone: show **when the last usable observation arrived**, missing count = **unknown** | Review frame shows this | ✅ |
| A shorter checkout queue can still leave a worse route for arrivals | Post-action passage + entrance check | ✅ |
| Check both the entrance and the passage after staff intervene | Standard post-action check | ✅ |

## Evaluation (judges will look for this)

| Brief | Flowline | Status |
|---|---|---|
| Hand-label a short sample, compare estimated counts with labels | Mall-dataset baseline above, on Results | ✅ |
| Record **missed and false queue alerts** | Results: no system / simple rule / Flowline, seeded runs | ✅ |
| **Time from obstruction to alert** | Results | ✅ |
| **How long the operator takes to decide** | Results (alert → dispatch) | ✅ |
| Passage overlap before vs after the intervention | Before/After chart and table | ✅ |
| Demonstrate improved flow, space use or faster response | Cost-vs-benefit "Compare fixes" table; space-use metrics in the engine | ⚠️ space-use view in the app still missing |

## What goes beyond the brief

- **What-if before acting**: change checkouts, line layout, crowd level, events and behaviour presets, and see Before → After on the same customers.
- **Cheapest fix, not just another checkout**: bagging helper, line-buster, express lane, borrow staff, move the line — ranked by staff-minutes against a target.
- **Any space**: owner-drawn plans; clinics, event registration, ticket checks, food stalls and outdoor kiosk fields as service point types; opening hours and a closing cut-off.
- **Ask HY4 grounded in data**: "I expect 500 people on Wednesday" → read-only history tools → seeded simulation → HY4 explains. Same question + same data = same numbers.
- **Team**: QR join, roster, per-person assignment, location by tap, offline handling, and marker pins on the floor.
- **3D digital twin**, in-browser solo engine, multiplayer session, and a published site at tuandev.app/flowline.
- **Real footage**: clip → tracks → metre positions → zone records; CodeBuddy CLI confirmed to accept images (floor-plan drafting from a frame is planned, not built).

## What is still missing (be honest with judges)

1. **No live camera on the stand.** All live demo numbers are simulated. The brief allows synthetic data.
2. **Counting accuracy is a baseline, not a product claim** (MAE 10, MAPE 30.5%, worse in dense crowds).
3. **5G is simulated**, described on an architecture slide; no real SIM or slice measurement.
4. **The space-use view in the app** and layout A vs B comparison UI are not built (the engine collects the metrics).
5. **Not tested on a real iPad / touch**, and public 3D on a real GPU is unverified.
6. **The DB/store crate is not built**; history is JSON day files in `data/history/`.
7. **HY4 floor-plan drafting from a video frame** is planned; the CLI accepts images but the editor integration is not built.

Keep the brief's three beats as the demo spine; the extras sit on top, never replace them.
