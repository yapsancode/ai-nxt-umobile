# Decision log

One line per decision. Newest last. **Status**: decided · pick (can be overturned by a spike) · dropped.

| Date | Decision | Status | Why / evidence |
|---|---|---|---|
| 7 Dec | Challenge 01: Intelligent Visitor Flow and Space Utilisation | decided | Team's assigned challenge |
| 7 Dec | Rust core (tokio, axum) | decided | Team preference; speed; reference repos monocode/chimera |
| 7 Dec | PostgreSQL + TimescaleDB + PostGIS via sqlx | superseded | Original design, not shipped; replaced by SQLite below |
| 7 Dec | Browser on localhost (not a native app) | decided | Reaches control room and floor phones; native later via Tauri or GPUI |
| 7 Dec | Tencent HY4: hy4-flash (fast text), hy4 (recommendation) via TokenHub | decided | Tencent partner models; OpenAI-compatible API |
| 7 Dec | three.js r187 (WebGPU + TSL), R3F v10 beta, fallback R3F v9 | decided | Latest; gate on 8 Dec |
| 7 Dec | Bevy for 3D | dropped | three.js has the better web ecosystem |
| 7 Dec | Anime art direction | dropped | Replaced by professional digital twin (art direction v2) |
| 7 Dec | Scene follows the organisers' sample shop layout; dimensions assumed (20 × 14 m) | decided | Organisers gave a layout, not sizes |
| 7 Dec | Any space set up by its owner (shop, concourse pop-up, event hall) | decided | Fits the brief's broader users; generic `space` crate |
| 7 Dec | Detector counts, HY4 interprets (no LLM counting) | decided | Speed, accuracy in crowds, positions for tracking, privacy |
| 7 Dec | RF-DETR S/M on ort + jamtrack-rs (fallback YOLO) | pick | Apache-2.0 for N/S/M/L (verified on rf-detr README); Windows/ort unverified: Phase 0 spike |
| 7 Dec | MQTT 5 (rumqttc + broker) for the edge link (vs Zenoh) | pick | Industry standard for IoT over 5G; last-will for offline edges |
| 7 Dec | Passage alerts on Fruin LOS: watch C, alert D, critical E, smoothed | decided | AITPM 2024 / HCM tables (industry-research.md) |
| 7 Dec | Simulator: collision-free speed model; Erlang C check; JuPedSim reference | decided | Stable at a 2 m bottleneck |
| 7 Dec | AI two tiers: hy4-flash direct API; hy4 via CodeBuddy CLI + MCP read-only tools; deterministic fallback card | decided | CodeBuddy in the live product; demo never depends on a live round trip |
| 7 Dec | Scenario Lab drives a simulated floor through the real pipeline | decided | Like the organisers' simulator; queue on demand |
| 7 Dec | Cost calculator kept out of the product | decided | Not the challenge; pitch backup only (docs/cost-comparison.html) |
| 7 Dec | Heat grid stored as one array row per site per 10 s | decided | Per-cell rows would be ~11k rows/s at 100 sites |
| 7 Dec | Positioning: effect on the shared passage + simulate before acting + verify passage and entrance | decided | Xovis/V-Count already do predictive wait and lane alerts |
| 7 Dec | Simulation result (~half the rule's blocked time, ~28% less cashier time) is a target | decided | Toy model only (tools/policy_sim.py); must be reproduced in the Rust sim |
| 8 Dec | SQLite via sqlx on the demo host | decided | Owner chose a local file instead of PostgreSQL. The existing Rust engine and API still drive the UI; the database archives observations and incident history. No PostgreSQL data migration required in this repository. |
