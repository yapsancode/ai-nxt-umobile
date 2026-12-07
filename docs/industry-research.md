# Industry research: what exists, what to adopt (7 Dec 2026)

Three parallel research passes: commercial products, engineering standards, 5G + CodeBuddy. Only sources actually opened are cited as verified; others are marked.

## 1. What already exists

| Vendor | What they do | Source |
|---|---|---|
| V-Count (Nano AI + BoostBI) | 3D stereo counter, "up to 99%" accuracy; queue length, avg/max wait, abandonment; real-time alert to open a till; on-device processing | v-count.com/queue-management |
| Xovis (Queue Intelligence) | 3D sensors + ML; detects queues that bend/split with no manual zones; wait, throughput, path analytics for pinch points; alerts to open lanes; predictive wait | xovis.com/technology/queue-intelligence |
| Outsight | Anonymous LiDAR for queues/dwell/footfall; argues cameras fail in crowds and raise privacy issues | outsight.ai |
| Axis, Hikvision, Hanwha | Camera-edge queue apps: up to 3 thresholds, alarms on count or wait (snippets) | help.axis.com, hikvision.com |
| ShopperTrak, RetailNext | Traffic, occupancy, paths; RetailNext "Pulse AI" natural-language questions | retailnext.net |
| Qmatic, Wavetec | Ticket queues, predictive wait, SMS/WhatsApp, digital signage | qmatic.com, wavetec.com |
| Density, Butlr | Radar / thermal occupancy, no images; workplaces | density.io, butlr.com |

**Industry standard pattern:** count → threshold → "open next lane" alert. They alert and report.

## 2. Adopt (ranked for judging)

1. **Queue KPIs**: queue length, estimated wait, abandonment (left the queue). Cheap from our counts.
2. **Threshold + explicit prompt**: "Queue > 8 or wait > 3 min → open lane 2".
3. **Predictive alert**: "Passage will reach LOS D in ~4 min" from the trend/simulator.
4. **Accuracy and latency on screen**: measured count error and data age (vendors claim 95-99% but rarely state conditions).
5. **Staff loop**: acknowledged / done / time-to-resolve.
6. **Customer-facing signage mock**: "Lane 2 open · wait ~3 min".
7. Path analytics (our flow heatmap), POS integration (roadmap), occupancy limits (low priority).

## 3. Engineering standards to adopt

### Level of Service (Fruin), from AITPM Pedestrian Guidelines 2024 (opened)

Walkway LOS, people/m²: **A <0.31 · B 0.31–0.43 · C 0.43–0.72 · D 0.72–1.08 · E 1.08–2.15 · F >2.15**
Queuing LOS (HCM, FHWA-RD-98-107), m² per person: A >1.21 · B 0.93–1.21 · C 0.65–0.93 · D 0.27–0.65 · E 0.19–0.27 · F <0.19

Flowline rules for the 2.00 m passage (smoothed over 15–30 s and a 2 × 2 m window, never raw 0.5 m cells, where one person = 4 p/m²):
- **Watch**: LOS C (≥0.43 p/m²)
- **Alert**: LOS D (≥0.72 p/m²) or flow >33 people/m/min (flow band unverified)
- **Critical**: LOS E (≥1.08 p/m²)
- Heatmap legend uses the same LOS bands; red "never" band at 4.7 p/m² (UK Green Guide standing maximum, sports grounds).

Caveat (AITPM): Fruin comes from transit commuters; for queues, length and delay matter more than density. Malaysian UBBL figure not verified.

### Queueing maths
- Little's law L = λW as a sanity check.
- Erlang C (M/M/c) for the analytic baseline: Wq = P_wait / (cμ − λ). Fit service rate μ from till timestamps (no authoritative benchmark found).
- Queue length in metres ≈ N × 0.5–0.9 m; passage blocked when the tail passes the barrier end.

### Simulator
- **Collision-free speed model (CSM, Tordeux 2015)** in Rust: stable at bottlenecks, cheap, calibrated to the fundamental diagram. Social force oscillates at a 2 m bottleneck.
- Checkouts as service stations with a service-time distribution.
- **JuPedSim** (open source, ships CSM) as a reference to compare against, not linked (LGPL, C++).

### Validation (judges asked for evaluation)
- Fundamental diagram check at 1, 2, 3 m widths.
- Predicted vs observed queue length, wait, passage LOS: MAE and P90.
- Erlang C vs simulator within ~10% on simple cases.
- Counting accuracy = 1 − |count − truth| / truth on a hand-labelled window, conditions stated.
- Tracking: MOTA and HOTA.

## 4. 5G evidence for the pitch
- **U Mobile ULTRA5G at Berjaya Times Square**: Malaysia's first fully 5G-enabled mall, launched with a network-slicing demo (rcrwireless.com, opened).
- **U Mobile sells on-demand slicing** ("ULTRA5G Priority Pass", RM2/1 h) per adamlobo.tv (blog, opened). An enterprise slice for cameras is the proposed path, not available today.
- **Bell / TSN 2026 World Cup**: dedicated 5G Advanced slice isolated uplink video from fans' uploads in a packed stadium (bell.ca, opened). The exact "crowded venue" argument.
- **Verizon private 5G stadiums**: real-time video and crowd analytics on dedicated bandwidth (tolaga.com, analyst).
- No verified latency numbers from retail deployments: measure and show our own.
- Integrated sensing (ISAC) is future 3GPP work: roadmap only.

## 5. AI in the backend: two tiers

| Path | How | Use for |
|---|---|---|
| Fast | Rust → TokenHub HTTP API → `hy4-flash` | alert sentence, staff message; one call, timeout + retry |
| Deep | Rust spawns `codebuddy -p -y --output-format json --mcp-config flowline.json --strict-mcp-config --model hy4` | "why is the queue growing and what should we do": runs our read-only MCP tools, compares simulations, returns the recommendation card |

CodeBuddy notes (verified from Tencent docs): headless JSON output; MCP over stdio/http; set `"alwaysLoad": true` on our MCP server; long-lived session via `--input-format stream-json`. HY4 configured in `~/.codebuddy/models.json` (url `https://tokenhub.tencentmaas.com/v1`). **Untested: HY4 tool calling inside CodeBuddy, `hy4-flash` in CodeBuddy, latency (expect seconds).** Expose only read-only tools. Keep the direct API as fallback. Both paths need the 5G link to reach Tencent.

## 6. How Flowline is different (positioning)
- Vendors alert; Flowline **tests responses first** (simulator) and explains a recommendation with evidence.
- Vendors treat a queue in isolation; Flowline models its **effect on the through-passage** (LOS) and the entrance.
- Confidence and data age on every alert.
- One closed loop: detect, explain, simulate, act, verify.
- Counts and grids only over 5G; matches V-Count's on-device privacy baseline.
