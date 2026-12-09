# How HY4 reasons: data, not pictures

> **Status 9 Dec:** this is the design. The PostgreSQL + TimescaleDB + PostGIS store drawn below is **not built**: history is JSON day files in `data/history/` and live state is in memory. The read-only MCP tools are not built either; the data goes in the prompt. The runtime AI is switchable (own key, WorkBuddy CLI, or off).

Camera frames are used once, at the edge, to turn video into numbers. Everything the AI reasons over **continuously** comes from the database.

**Privacy rule:** no raw video is stored or leaves the edge. The one exception is Snap & suggest: a staff-taken still, with faces blurred at the edge, is sent transiently to HY4 and discarded after the request (not stored, not logged); only the count, positions and suggestion are kept.

```
camera ──► detector + tracker (edge) ──► positions & tracks (no images kept)
                                            │ 5G
                                            ▼
                     PostgreSQL + TimescaleDB + PostGIS
          zone_counts · cell_occupancy · dwell · flows · alerts · interventions
                                            │
                     ┌──────────────────────┼──────────────────────┐
                     ▼                      ▼                      ▼
              rules engine           what-if simulator        HY4 (tool calls)
           (fast, every second)    (fork live state, run)   reads data, explains,
                                                             recommends a move
```

## What gets stored (all numeric, per site)

| Table | Grain | Used for |
|---|---|---|
| `zone_counts` | zone × 5 s | arrivals, waiting, passing (the brief's three measures) |
| `grid_frames` | **one row per site × 10 s**, holding the whole 0.5 m grid as a compressed array (occupancy, dwell, flow per cell) | **heatmaps** |
| `overlap` | zone pair × 5 s | queue/passage overlap seconds |
| `alerts`, `interventions`, `outcomes` | event | history: what was done and what happened after |

Cells are a PostGIS grid over the floor plan; TimescaleDB continuous aggregates roll them up to 1 min / 15 min / 1 h.

**Volume.** A 20 × 14 m space has 1,120 cells; one row per cell every 10 s would be ~112 rows/s per site (~11k rows/s at 100 sites). So the grid is stored as **one array row per site per 10 s** instead:
- zone counts: 100 sites × 10 zones every 5 s ≈ 200 rows/s
- grid frames: 100 sites every 10 s = 10 rows/s (~4–5 KB each, compressed further by TimescaleDB)
- Raw grid frames kept 30 days; 1-min rollups kept long term. Comfortably within one Postgres.

## Heatmap layers (dashboard and AI input)

1. **Occupancy**: where people are now.
2. **Dwell**: where people stand still and for how long; separates a queue from a group chatting.
3. **Flow**: arrows/streamlines showing direction and speed; reveals the through-route being squeezed.
4. **Conflict**: cells where queue dwell and passage flow overlap: the blockage itself.
5. **Typical vs now**: today against the same weekday and hour average, so "busy" means unusual, not just high.
6. **Predicted** (simulator): the heatmap 10 min ahead for each response, as dashed ultramarine overlays.

The dashboard draws these as floor layers with a time slider. HY4 receives them as **numbers** (summarised grids and series), not images.

## HY4 tools (function calling)

| Tool | Returns |
|---|---|
| `zone_metrics(zone, window)` | arrivals, waiting, passing, overlap, trend |
| `heatmap_summary(layer, window)` | top cells, hotspots, change vs typical |
| `similar_past_events(state)` | past alerts with this pattern, what was done, how it worked |
| `run_simulation(moves[])` | per move: passage blocked s, avg wait, entrance effect, staff |
| `data_quality(zone)` | frame age, confidence, uncertain zones |

Routing: **hy4-flash** for the alert sentence and staff message (fast). **hy4** for the recommendation: it calls the tools, compares simulations with past outcomes, and returns a structured card (move, reason, evidence, confidence, caveats). The supervisor decides.

## Snap & suggest (floor photo → count → arrangement)

Floor staff or the supervisor takes a live photo on a phone; Flowline counts people and suggests how to sort the queue.

1. Phone uploads the photo over 5G to the edge.
2. **Count with the detector** (RF-DETR on ort): boxes, people count, positions mapped to the floor plan via the camera's known view or the phone's selected zone. Detectors count crowds far more reliably than an LLM reading a picture.
3. **Faces blurred** at the edge before anything else sees the image.
4. **HY4 (vision) interprets**: given the blurred photo, the detector's count and positions, and the live zone data, it describes the queue shape and suggests an arrangement (e.g. "fold the line into the barrier lane, move the stanchion 1 m back, open lane 2"), with a sketch overlay of where people should stand. hy4-flash for a quick read, hy4 for the full suggestion.
5. The result is a card plus overlay on the photo; the photo is discarded after processing, only the count, positions and suggestion are kept.

Uses:
- **Confirm on site**: the brief's "floor team confirms what they see" with evidence.
- **Fill gaps**: zones with no camera, a pop-up counter, or a zone marked uncertain.
- **Ground truth**: snaps double as labelled samples for the accuracy evaluation.

Check the AI's count against the detector's; if they disagree by more than 2, show both and flag for review.

## Why this gives better suggestions

- Grounded: every claim in the card points to a number the operator can check.
- Learns from history: past interventions and their outcomes inform the next suggestion.
- Private: no video is stored or sent to the AI, only counts and grids.
- Cheap and fast: a few KB of numbers per call instead of images.
