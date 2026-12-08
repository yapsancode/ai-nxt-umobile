# Scenario Lab: changing what happens on the floor

The organisers' challenge page has a queue simulator: an **arrivals per minute** slider (default 6), an **Open second checkout** toggle, **Reset**, and presets for the three stages (Observe flow / Spot a queue / Respond). Its model: starts with 3 waiting and 1 being served, each checkout serves one person every 10 s.

Flowline needs the same thing, because nobody can make a real crowd queue on demand at the EIP Hub. The Scenario Lab drives a **simulated floor** that feeds the real pipeline.

## Two modes, one pipeline

```
LIVE:      cameras ─► detector ─► edge aggregator ─┐
                                                   ├─► MQTT over 5G ─► ingest ─► rules / heatmaps / HY4 / dashboard
SCENARIO:  floor simulator (crate: sim) ───────────┘
```

The simulated floor publishes exactly the records the edge would (zone counts, 0.5 m grid cells, frame time, confidence). Everything downstream runs unchanged, so the demo exercises the real system. The dashboard shows a clear **SCENARIO** badge so it is never mistaken for live data.

The **what-if simulator** is different: it forks the current state to predict outcomes of a response. The Scenario Lab changes the world itself.

## Controls (supervisor sees them in a side drawer; demo presenter uses them live)

| Control | Range | Default | What it changes |
|---|---|---|---|
| Arrivals per minute | 0–30 | 6 | spawn rate at 01 Entry (Poisson) |
| Share heading to checkout | 0–100 % | 40 % | how many join the queue vs pass through |
| Service time per customer | 5–60 s | 10 s | checkout speed (matches the organisers' model) |
| Open checkouts | 1–2 (lane 2 toggle) | 1 | capacity |
| Walking speed | 0.8–1.4 m/s | 1.2 | crowd model (collision-free speed model) |
| Barrier layout | straight / folded / extended 1 m | straight | where the queue can stand |
| Playback | pause, 1×, 2×, 5× | 1× | time |
| Seed | number | 42 | same run every time (safe demo) |

**Events** (one-tap buttons):
- **Rush**: 25 arrivals in 30 s (a bus, a sale announcement).
- **Stationary group**: 4 people stop near the passage for 40 s, to show the amber Review state.
- **Camera drop**: zone goes uncertain, counts become unknown.
- **Network: 5G slice ↔ crowded Wi-Fi**: 20 ms vs 2.5 s with drops.
- **Staff break**: a checkout closes.

**Presets** (match the organisers' three stages):
1. Observe flow: 6/min, 1 lane, queue stays in its zone.
2. Spot a queue: 12/min, 1 lane, queue grows into the passage.
3. Respond: 12/min, then lane 2 opens; passage clears; check the entrance.

## Closing the loop

When the supervisor dispatches "Open lane 2" and the floor team taps Done, the simulated world actually opens lane 2. The audience watches the passage clear because of the decision, and the before/after history records it.

## The maths behind the presets

Each checkout serves 6 people/min (one per 10 s).
- 6 arrivals/min × 40 % to checkout = 2.4/min against capacity 6/min: utilisation 0.4, queue stays small.
- Rush or 12/min with 100 % to checkout: 12/min against 6/min: utilisation 2.0, the queue grows by ~6 people a minute and reaches the passage in about a minute.
- Lane 2 open: capacity 12/min: utilisation 1.0 at 12/min (queue stops growing; Erlang C says waits stay long), so it clears only when arrivals drop below 12/min. Show this honestly; it is exactly the kind of trade-off the simulator should reveal.

## Also via HY4

A text box: "Lunch rush, one cashier on break" → hy4-flash turns it into control settings (arrivals 18/min, 1 lane, rush event) and runs it. Useful for judges to try their own scenario.
