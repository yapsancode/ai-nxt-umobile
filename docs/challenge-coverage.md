# Flowline vs Challenge 01 brief

Source: https://krackeddevs.com/ainxt/challenges/visitor-flow (read 7 Dec 2026).
**Last updated: 7 Dec 2026, after the plan review.** Status refers to the *plan* (`PLAN.md`); nothing is built yet.
Status: ✅ planned and specified · ⚠️ partly · ❌ missing.

## The scenario (the demo must follow these three beats)

| Brief | Flowline | Status |
|---|---|---|
| Mall concourse with a **pop-up counter near an entrance** | Demo uses the Concourse pop-up template (PLAN demo script) | ✅ |
| Beat 1: queue stays in its zone, passage usable | Calm floor frame | ✅ |
| Count **arrivals, people waiting, people passing through as separate measures** | Three measures in the record type and dashboard | ✅ |
| Beat 2: queue grows toward entrance, crosses through-route; compare queue outline with passage boundary; **how long the overlap lasts** | Alert frame, overlap hatched, timer 00:24 | ✅ |
| Beat 3: supervisor opens a staffed second lane; arrivals split; passage clears | Intervention frame | ✅ |
| **Check whether the blockage shifts toward the entrance** | Standard post-action check: passage and entrance re-graded after every intervention (PLAN Phase 1, item 7) | ✅ |

## Who decides, and what they need

| Brief | Flowline | Status |
|---|---|---|
| Property ops supervisor decides whether to send staff | Supervisor dashboard; HY4 recommends, human decides | ✅ |
| Floor team confirms what they see on site | Staff phone with Accept and photo confirm | ✅ |
| Alert gives **zone, reason, how recent, how reliable** | Zone, reason, confidence, frame age | ✅ |

## Data

| Brief | Flowline | Status |
|---|---|---|
| Synthetic or anonymised clip, simple floor plan | Planned | ✅ |
| Timestamped counts by zone **streamed over 5G** | Edge to cloud over 5G (simulated, labelled) | ✅ |
| Sample record: window 12:05–12:06, zone Checkout A, ~7 waiting, 20 s passage overlap, recent frame timestamp | Adopted as the `proto` record type (Phase 0); alert card uses these values | ✅ |
| State what data is retained and why | In-app "Data kept" panel (PLAN Phase 1, item 6) | ✅ |

Record format (in `proto`, emitted identically by `sim` and the detector):
```json
{ "window": "12:05-12:06", "zone": "checkout_a", "waiting_est": 7, "arrivals_per_min": 12,
  "passing_per_min": 18, "passage_overlap_s": 20, "frame_ts": "12:05:58.6",
  "confidence": 0.87, "status": "ok | uncertain | unknown" }
```

## Screens

| Brief | Flowline | Status |
|---|---|---|
| Floor plan with entry, queue, passage zones | 2D architectural plan (+ 3D twin later) | ✅ |
| Queue-length trend | Sparkline in the rail | ✅ |
| Short alert explaining what changed | Alert panel | ✅ |
| Event history to compare before/after the second lane | Review frame | ✅ |

## Edge cases the brief names

| Brief | Flowline | Status |
|---|---|---|
| A brief stationary group may look like a queue: use **position and duration** to decide whether to **ask for a review** | Amber Review state before a red alert | ✅ |
| Uncertain zone: mark it, show **when the last usable observation arrived**, missing count = **unknown** | Review frame shows this | ✅ |
| A shorter checkout queue can still leave a worse route for arrivals | Post-action passage + entrance check | ✅ |

## Evaluation (judges will look for this)

| Brief | Flowline | Status |
|---|---|---|
| Hand-label a short sample, compare estimated counts with labels | 60–90 s clip, ~100 frames, two annotators (Phase 3) | ✅ planned |
| Record **missed and false queue alerts** | Evaluation screen, seeded scenarios (Phase 1) | ✅ planned |
| **Time from obstruction to alert** | Evaluation screen | ✅ planned |
| **How long the operator takes to decide** | Evaluation screen (alert shown → dispatch pressed) | ✅ planned |
| Passage overlap before vs after the intervention | Review frame | ✅ |

Evaluation screen is Phase 1, item 5.

## Where Flowline goes beyond the brief

- What-if simulator (test open lane / split / reroute before acting), with HY4 recommending.
- Any space set up by its owner (shop, concourse pop-up, event hall).
- 5G argument: reliable link in crowds where Wi-Fi fails.

Keep these as extras on top of the three beats, not a replacement: the brief's own walkthrough is the demo spine.
