# Flowline vs Challenge 01 brief

Source: https://krackeddevs.com/ainxt/challenges/visitor-flow (read 7 Dec 2026).
Status: ✅ covered in the design · ⚠️ partly · ❌ missing (must add).

## The scenario (the demo must follow these three beats)

| Brief | Flowline | Status |
|---|---|---|
| Mall concourse with a **pop-up counter near an entrance** | Scene uses a generic checkout area | ⚠️ Set the scene as a pop-up counter beside the entrance |
| Beat 1: queue stays in its zone, passage usable | Calm floor frame | ✅ |
| Count **arrivals, people waiting, people passing through as separate measures** | Zone cards show per-zone counts | ⚠️ Show three named measures: arrivals/min, waiting, passing/min |
| Beat 2: queue grows toward entrance, crosses through-route; compare queue outline with passage boundary; **how long the overlap lasts** | Alert frame, overlap hatched, timer 00:24 | ✅ |
| Beat 3: supervisor opens a staffed second lane; arrivals split; passage clears | Intervention frame | ✅ |
| **Check whether the blockage shifts toward the entrance** | Only in the compare "trap" card | ⚠️ After intervention, show entrance AND passage status side by side |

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
| Sample record: window 12:05–12:06, zone Checkout A, ~7 waiting, 20 s passage overlap, recent frame timestamp | Not yet a defined schema | ❌ Adopt as the record format (below) |
| State what data is retained and why | Privacy note on the board only | ⚠️ Show it in the prototype (settings or footer) |

Record format to adopt:
```json
{ "window": "12:05-12:06", "zone": "checkout_a", "waiting_est": 7, "arrivals_per_min": 12,
  "passing_per_min": 18, "passage_overlap_s": 20, "frame_ts": "12:05:58.6",
  "confidence": 0.87, "status": "ok | uncertain | unknown" }
```

## Screens

| Brief | Flowline | Status |
|---|---|---|
| Floor plan with entry, queue, passage zones | 3D concourse with labelled zones | ✅ (keep a flat 2D plan toggle) |
| Queue-length trend | Sparkline in the rail | ✅ |
| Short alert explaining what changed | Alert panel | ✅ |
| Event history to compare before/after the second lane | Review frame | ✅ |

## Edge cases the brief names

| Brief | Flowline | Status |
|---|---|---|
| A brief stationary group may look like a queue: use **position and duration** to decide whether to **ask for a review** | Not designed | ❌ Add a "Review" state (amber) before a full alert |
| Uncertain zone: mark it, show **when the last usable observation arrived**, missing count = **unknown** | Review frame shows this | ✅ |
| A shorter checkout queue can still leave a worse route for arrivals | Compare trap card | ⚠️ Make it a standard post-intervention check |

## Evaluation (judges will look for this)

| Brief | Flowline | Status |
|---|---|---|
| Hand-label a short sample, compare estimated counts with labels | Not planned | ❌ |
| Record **missed and false queue alerts** | Not planned | ❌ |
| **Time from obstruction to alert** | Not planned | ❌ |
| **How long the operator takes to decide** | Not planned | ❌ |
| Passage overlap before vs after the intervention | Review frame | ✅ |

Add an **Evaluation** panel (or pitch slide) with these five numbers.

## Where Flowline goes beyond the brief

- What-if simulator (test open lane / split / reroute before acting), with HY4 recommending.
- 5G argument: reliable link in crowds where Wi-Fi fails.

Keep these as extras on top of the three beats, not a replacement: the brief's own walkthrough is the demo spine.
