# How HY4 reasons: data, not pictures

Camera frames are used once, at the edge, to turn video into numbers. Everything the AI reasons over comes from the database.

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
| `cell_occupancy` | 0.5 m floor cell × 10 s | **occupancy heatmap** |
| `cell_dwell` | cell × 1 min | **dwell heatmap** (stationary group vs queue) |
| `cell_flow` | cell × 1 min | **flow heatmap**: direction and speed vectors |
| `overlap` | zone pair × 5 s | queue/passage overlap seconds |
| `alerts`, `interventions`, `outcomes` | event | history: what was done and what happened after |

Cells are a PostGIS grid over the floor plan; TimescaleDB continuous aggregates roll them up to 1 min / 15 min / 1 h.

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

## Why this gives better suggestions

- Grounded: every claim in the card points to a number the operator can check.
- Learns from history: past interventions and their outcomes inform the next suggestion.
- Private: no video is stored or sent to the AI, only counts and grids.
- Cheap and fast: a few KB of numbers per call instead of images.
