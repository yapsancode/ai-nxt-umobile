# Sensor strategy: beyond cameras

**Status:** idea / post-submission planning. Written 9 Dec 2026. Since then (9 Dec evening): the
"5G slice" wording fix (§20.1) is done; uploaded clips are analysed on the Flowline server and HY4
sees one blurred still frame (§17.3 note); the staff phone and a 5G link panel show measured round
trip and update age (§18). Everything else here is still unbuilt.

**In one line for the pitch:** 5G is not built into Flowline; it is the connection we recommend
deploying it on. Flowline runs the same on Wi-Fi or 5G and says so when data goes stale (§17.5).
**Why U Mobile ULTRA5G specifically — the full justification, with the limits stated: §17.6.**
**Why this file exists:** some venues will not accept a camera — staff rooms, prayer rooms,
washrooms, changing rooms, unionised workplaces, or a shop owner who simply does not want one.
Today Flowline assumes a camera per coverage area. This explores what else could feed the same
records.

---

## 1. The constraint that decides everything

Flowline does not need "how many people entered". It needs five things, and most cheap sensors
only give the first:

| # | Measure | What it requires |
|---|---|---|
| 1 | `arrivals_per_min` | crossing a line |
| 2 | `passing_per_min` | crossing a different line |
| 3 | `waiting_est` | **people standing in a zone** |
| 4 | `passage_overlap_s` | **people standing in the passage zone** |
| 5 | 0.5 m heat grid | **positions in metres** |

Measures 3–5 are the product. "Queue spillover into the through-passage" is a statement about
*where people are standing*, not about a door count.

**This rules out the cheapest options immediately.** A beam counter cannot tell you whether
anyone is standing in the walkway. That is not a limitation to work around — it is a different
product.

---

## 2. Options, with what each can actually deliver

Costs are 2025–26 published vendor ranges, USD, per sensor. Accuracy figures are vendor claims
under good conditions — see the warning in §5.

| Sensor | Line count | Zone occupancy | Positions / grid | Works in dark | Privacy | Cost/sensor |
|---|---|---|---|---|---|---|
| Infrared beam | yes (95–98% single file) | **no** | no | yes | no image possible | 100–500 |
| PIR | motion only (80–90%) | **no** — loses still people | no | yes | no image | 5–30 module |
| Thermal array (80×60 / 160×120) | yes (85–95%) | yes | coarse | yes | no recognisable image | 300–800 |
| ToF depth | yes (95–99%) | yes | yes, depth map | yes (self-lit) | no colour image by design | 15–60 module, few hundred finished |
| 3D stereo vision | yes (95–99%) | yes | yes, height map | **no** (~3 lux needed) | optical; anonymised on device | 300–1,200 |
| 60 GHz mmWave radar | yes (95–97%) | yes, **incl. still people** | yes, multi-target | yes | no image; penetrates ceiling tiles | 80–200 commercial |
| 24 GHz mmWave radar | coarse | presence only | weak (0.75 m range resolution) | yes | no image | 30–100 |
| LiDAR | yes (97–99%) | yes | yes, cm point cloud | yes | geometry only | 3,000–15,000 usable |

### The important finding

**ToF, thermal, 60 GHz radar and 3D stereo all do their own processing on the sensor.** They emit
counts or zone occupancy directly. They do **not** need an edge box with a GPU.

That is the real cost story. It is not "a cheaper sensor" — it is **no edge box at all**. The
GPU box was the expensive part of the camera design, and sensors that process on-device remove it.

It also removes the problem in `docs/vision.md:94`: CPU detection runs at 2.7 s/frame, far too
slow for live alerting. A sensor that outputs counts natively has no such bottleneck.

---

## 3. What each option costs against the current design

Current camera design, per site (from the 5G discussion):

- 1 edge box with GPU, ~8–16 streams: ~RM2,000–5,000
- cameras: usually already installed
- U Mobile SIM: RM108/month

Sensor alternatives, per coverage area:

| Option | Hardware | Edge box needed? | Notes |
|---|---|---|---|
| Camera + edge box | sunk cost + 1 box | **yes** | reuses existing CCTV over RTSP/ONVIF |
| ToF depth | few hundred per doorway | **no** | narrow coverage (1–5 m); wide entrance needs several |
| 60 GHz radar | 80–200 per sensor | **no** | 6–8 m range, ±60° azimuth; can sit above a ceiling tile |
| Thermal | 300–800 per sensor | **no** | only ~10 m² each — large floors need many |
| 3D stereo | 300–1,200 per unit | **no** | accuracy leader, but still an optical lens |

**Honest read:** for a *small* space, sensors are cheaper than buying an edge box. For a *large*
floor already wired with CCTV, the camera route is cheaper because the cameras are sunk cost and
one box covers 8–16 streams. Neither wins everywhere.

**Total cost of ownership caveat:** gateway, cabling, PoE, calibration and platform fees
(commonly 0–150 USD/sensor/month) often erase a cheap unit price. Compare TCO, not sticker.

---

## 4. Recommendation: sensors as a *type*, not a replacement

The right shape is not "pick one sensor". It is to stop modelling a coverage area as a camera.

### 4.1 Generalise the model

Today `crates/space/src/lib.rs` has:

```rust
pub struct Camera { id, pos, dir_deg, fov_deg, range_m }
pub cameras: Vec<Camera>
```

A sensor-agnostic version would carry a kind plus the fields that kind needs — for example
`SensorKind::{Camera, ToF, Radar, Thermal, Stereo}` with `pos`, coverage polygon or radius,
and an optional `height_m`. The heat grid and zone records stay exactly as they are: the
*record* format does not care what produced it, which is already the design (`proto` is shared
by `sim` and the detector).

### 4.2 Add mounting height

The industry research is blunt that **mounting height and angle decide accuracy more than the
sensor choice does**. Counting wants near-vertical at 2.5–4.5 m; security cameras sit at 3–5 m
tilted 30–45° to capture faces, and that tilt causes perspective distortion and missed distant
people.

`Camera` has `dir_deg` and `fov_deg` but **no height or tilt**. Reusing existing CCTV without
that field means no way to predict whether a given camera will count well. This is the single
biggest gap in the current model.

### 4.3 Per-zone sensor choice

A realistic venue mixes them:

- **Entrance / passage** — needs zone occupancy and positions → ToF, 60 GHz radar or stereo
- **Queue area** — same requirement
- **Staff room, prayer room, washroom** — camera unacceptable → thermal or 60 GHz radar
- **Open atrium** — wide area → 60 GHz radar (cheap per m²) or LiDAR (accurate, expensive)

### 4.4 Privacy tiering

Beam, PIR, ToF, thermal, radar and LiDAR produce no identifiable image *by design*, so in
principle they fall outside personal-data scope (GDPR Recital 26; the EDPB places simple counting
at the least-intrusive end). 3D stereo is still an optical system and needs a DPO/works-council
conversation even when it anonymises on device.

That difference is the main reason a venue would choose a sensor over a camera — so it should be
a first-class property in the model, not a footnote.

---

## 5. What no sensor fixes

1. **Nobody can tell staff from customers.** No sensor in this list distinguishes an employee
   from a shopper. Every non-camera option also loses demographics and shelf interaction. If
   conversion analysis is ever wanted, that needs vision or POS data.
2. **Accuracy figures are not comparable across vendors.** The same technology is published as
   70–85% (side-by-side, cluttered) and 95–98% (single file, ideal). Ask for the *guaranteed
   floor*, not the best case, and validate with a 30-day manual comparison on site.
3. **Wi-Fi / Bluetooth counting is effectively dead** for this purpose: MAC randomisation since
   iOS 14 / Android 10 cut capture to roughly 6–12% of visitors, and hashed MACs are still
   personal data under GDPR. Do not offer it.
4. **Installation beats technology.** A sensor that does not cover the full doorway width, is
   not perpendicular to flow, or is blocked by a column will under-count systematically —
   whatever it cost.

---

## 6. Suggested order of work (post-submission)

1. Add `height_m` and `tilt_deg` to the camera/sensor model — small, closes the biggest gap.
2. Rename the concept from `Camera` to `Sensor` with a `kind`, keeping a `Camera` variant so
   nothing breaks.
3. Draw coverage on the floor plan per sensor kind (wedge for cameras, cone/circle for radar and
   ToF) and show a degraded state when the link loses priority.
4. Only then evaluate real hardware, with a 30-day manual count comparison before trusting any
   published accuracy figure.

## 7. Open questions

- Does a queue need *positions*, or is "N people in this zone" enough? If the latter, radar and
  ToF become much more attractive and the heat grid could be dropped for sensor-only sites.
- Is a mixed-sensor site worth supporting, or should one site be one sensor kind?
- Who pays for the 30-day validation, and what accuracy floor is acceptable before a site is
  allowed to raise alerts that move staff?

---

# Part 2 — Decisions reached (9 Dec 2026)

## 8. The conclusion

**Flowline should be sensor-agnostic. The venue chooses how to sense; Flowline guarantees what
happens next.**

The owner's decision is driven by budget, privacy and site constraints — cameras they already
own, a prayer room where no lens is acceptable, an atrium where one radar beats six cameras.
None of that should be Flowline's opinion. The product scales by accepting whatever the venue
can install.

### Why this is cheap, not a rewrite

**The abstraction already exists.** The `proto` record is the boundary:

```
{ window, zone, waiting_est, arrivals_per_min, passing_per_min,
  passage_overlap_s, frame_ts, confidence, status }
```

Nothing in it says "camera". The boundary is already proven: `sim` and `scripts/vision/pipeline.py`
emit identical records, and everything downstream (rules, LOS, forecast, what-if, dispatch,
verification) consumes them unchanged. **Scaling to sensors means changing the source, not the
logic.**

### What must change (all small, all additive)

1. `Camera` → `Sensor` with a `kind` — `Camera | ToF | Radar | Thermal | Stereo | Beam`. Keep a
   `Camera` variant so nothing breaks.
2. Add `height_m` and `tilt_deg` — the biggest real gap (§4.2).
3. Add `label` — see §9.
4. Add `source` to the record — with two sensors on one zone you cannot tell a disagreement
   from a fault.
5. Zone binding + capability declaration — see §10.

### What does not change

- **5G is transport, not architecture.** Many inputs → one gateway → one SIM, whether the inputs
  are cameras or sensors. See §13.
- **Privacy is already correct.** Counts only, no video. See §12.
- **Degradation logic is the reliability mechanism**, not the network. `uncertain` +
  `last_obs_age_s` + Review-before-red works on any transport, including a dead link.

### The one real architectural question left

Today `Inner.sim` **is** the floor. With real sensors the floor is real and `Sim` becomes a model
*of* it:

- Live reads sensor records
- What-if still forks a `Sim`, but from state reconstructed from sensors
- Forecast reads arrivals and service time from real records

This reframes Flowline from "simulator with a sensor front-end" to **"sensor platform with a
simulator for what-if."** The second is the real product and a bigger build. Decide deliberately
rather than drifting into it.

---

## 9. Naming: two keys, not one

The existing convention is `id` + `label`:

```rust
Zone         { id, kind, label, poly }
ServicePoint { id, label, lanes }
Camera       { id, pos, dir_deg, fov_deg, range_m }   // no label — the odd one out
```

`cam1` is a machine name; a supervisor cannot act on it.

| Key | Owner | Changes? |
|---|---|---|
| **Hardware id** — MAC, serial, cert thumbprint | the device | never |
| **Site label** — "Entrance left", "Checkout A queue" | the operator | whenever they rename |

The binding between them is the **registration** step, and it is also the security boundary: an
unregistered device cannot push records.

Keep `id` opaque. Do **not** encode kind or position, because a camera will eventually be swapped
for a radar in the same spot and the id would then lie.

**Display rule:** `label · kind · state · age` — "Entrance left · ToF · stale · 40 s".
Never bake state into the name.

---

## 10. "Connected" is four states, not one

| State | Question | Source |
|---|---|---|
| **Registered** | Is it in the site config? | config |
| **Reporting** | Did it send recently? | last-seen timestamp |
| **Fresh** | Is the data current? | `last_obs_age_s` |
| **Trusted** | Is the quality usable? | `confidence` + `status` |

Three already exist in the record. `status: ok \| uncertain \| unknown`, `confidence` and
`last_obs_age_s` are exactly "fresh" and "trusted". The rule *"missing count → `unknown`, never 0"*
is the correct behaviour for a sensor that cannot measure something.

The phone `Device` in `crates/cloud/src/auth.rs` already has `is_online()` and `idle_s()` —
sensor liveness should reuse that vocabulary, not invent a second one.

### Zone binding and capability declaration

A sensor declares **which zones it can speak for**; that is the join key, because the record
already carries `zone`.

```
sensor "Entrance left" → zones: [entry, passage]
                       → records arrive tagged zone=entry
                       → rules grade entry LOS
```

Each kind also declares **which of the five measures it can produce**. A beam-counter site reports
`waiting_est: unknown`, not `0`. This keeps the system honest automatically — a cheap-sensor site
visibly shows "walkway overlap: unknown" rather than pretending the passage is clear.

---

## 11. Floor plan, editor and a Sensors page

### 11.1 Floor plan — data exists, nothing draws it

`space.cameras` is populated (2 in `demo_concourse`, 2 in the supermarket) and `space/check.rs:244`
warns when a camera sits outside the plan, but `web/src/components/FloorPlan.tsx` never renders
them — the only `camera` hits there are three.js's render camera. Drawing them is additive.

Coverage shape differs by kind, which is the practical reason to generalise:

| Kind | Coverage shape |
|---|---|
| Camera | wedge — `dir_deg` ± `fov_deg`, length `range_m` |
| ToF | narrow cone, 1–5 m |
| 60 GHz radar | wide cone or circle, 6–8 m |
| Thermal | small footprint, ~10 m² |
| Beam | a line across a doorway |
| LiDAR | large circle |

It rhymes with what is already drawn: team markers are lettered circles, task pins are dashed
rings. Sensor markers sit alongside, with a **degraded style (grey/dashed)** when stale or when
the link loses priority.

### 11.2 The editor needs a placement tool

If `Sensor` joins `Space`, the floor-plan editor must place them. Today it draws walls, doors,
shelves, walkway, queue area and checkouts — no camera tool. `space/check.rs` already validates
cameras, so the validation side extends naturally.

### 11.3 A Sensors page — Team is the precedent

The Team page already solved this for humans: roster, status (free / on task / offline), location,
last seen, QR join, shifts. A **Sensors** page rhymes with it — devices instead of people.

- **Per sensor** — label, kind, zones covered, state chip, last seen, confidence, which measures
  it can produce
- **Per site** — gateway, SIM, uplink, data used this month (relevant to U Mobile pooling)
- **Registration** — which hardware ids are bound; add/remove

**Open decision:** separate page, or chips on the floor plan? Argument for separate: the audience
differs. The supervisor watching queues does not need a device inventory; whoever installed the
system does. It also keeps the Live page from getting denser.

**Scope note:** this is four pieces of work, not three — model, floor-plan rendering, editor tool,
Sensors page. A coherent post-submission chunk.

---

## 12. Video handling: RAM buffer vs dashcam loop

Two different things get called "rollover":

**A. Frame buffer in RAM** — a few frames to a few seconds, held only long enough to detect and
track. Unavoidable: you cannot analyse a frame you do not have. Not storage in any meaningful
sense. **This is what Flowline does.**

**B. Dashcam loop on disk** — hours of footage, continuously overwritten. This *is* storage:
retention with a short TTL. A judge, works council or DPO will call it recorded video of staff and
shoppers.

B contradicts `AGENTS.md:67` (*"No video or images are stored or sent off the edge"*) and the
in-app data-kept panel, which tells judges plainly `never_stored: "Video or camera images"`.

### What B would buy

1. **Debugging** — "why did the count jump to 40?" Replay the clip.
2. **Evidence** — "the queue blocked the passage at 12:05." A clip settles a dispute.
3. **Calibration** — verify the 4-point homography maps pixels to metres correctly.

The **event-lock** variant is the interesting one: roll continuously, but preserve the ~30 s
around an alert. Dashcams do this on impact.

### What B costs

- A box holding hours of shop footage is a theft target and a staff-relations problem.
- Short retention is still processing under GDPR; the "anonymous counts" argument survives only
  if no footage exists.
- The privacy story is currently the cleanest differentiator — "no video ever leaves, we only keep
  numbers." Trading it for debuggability is a bad trade for a hackathon and probably for a first
  customer.

### Decision

**Keep A. Do not build B.** Suggested wording for judges:

> "Frames are analysed in memory and discarded. We never write video to disk, so there is nothing
> to subpoena, leak or steal. If a site wants an evidence clip, that is a deliberate opt-in we
> have not built."

### One item to re-examine

The data-kept panel says the system stores **"Anonymous positions (x, y in metres) and track ids"**.
Honest, but a track id with positions over time *is* a trajectory — someone could reconstruct
"the person who stood at Checkout 2 for five minutes". Not a problem at this scale, and
counts-only sites avoid it entirely, but it is the item to scrutinise if a privacy-minded judge
pushes. Not the video, which is already handled correctly.

### Where sensors change this

If a venue goes radar or ToF there is **no video at all** and the question disappears. That is a
real argument for sensors in privacy-sensitive spaces: "no camera, no footage, no question" beats
"camera with a short loop."

---

# Part 3 — U Mobile ULTRA5G research (9 Dec 2026)

The repo is `ai-nxt-umobile`, so **U Mobile is the sponsor**: Malaysia's third telco, appointed by
MCMC as the second 5G network provider (Nov 2024), launched "Ultra 5G" commercially Aug 2025.

## 13. What U Mobile actually sells

### 13.1 ULTRA5G Reserve — the enterprise prioritisation product

Launched **7 April 2026** (T&C version date), marketed as Malaysia's first enterprise dedicated
network priority service.

| Plan | Price | Data | Reserve? |
|---|---|---|---|
| ULTRA Business 45 | RM45/mo | 500 GB | no |
| ULTRA Business 68 | RM68/mo | 1,000 GB | no |
| **Reserve Pro** | **RM108/mo** | 1,500 GB | **yes** |
| **Reserve Elite** | **RM138/mo** | 2,000 GB | **yes** |

Real prioritisation on their 5G SA network, "up to 4× faster during peak hours". Compatible
devices display **"ULTRA5G RESERVE"** as the network identifier. Requires a 5G SA device (iPhone 15+
on iOS 26.4+) and a 5G SUCI SIM or eSIM activated after Mar 2025.

### 13.2 The T&C is the decisive document

From `u.com.my/en/business/support/terms-conditions/postpaid/ultra5g-reserve`:

> **1.3** "The Service does **not** provide a dedicated private network, leased line, **guaranteed
> bandwidth service**, or service level agreement (SLA)-based offering."

> **3.4** "up to four (4) times higher" vs non-subscribers during high usage, but "actual speeds,
> latency, and overall performance may vary".

> **6.1** provided "as-is" and "as-available" **without any service level assurance**, all
> liability disclaimed.

> **3.3** prioritisation **vanishes entirely** if the device drops to 4G or 5G NSA.

**So Reserve is relative prioritisation, not a slice with guarantees.**

### 13.3 The network underneath

- 5G SA from day one, slicing-capable, 3.5 GHz (100 MHz) + 26 GHz (800 MHz)
- Design: 1.5 Gbps down, 200 Mbps up, <10 ms, ≥50 virtual network instances
- Huawei for Peninsular Malaysia, ZTE for East Malaysia
- Measured at Berjaya Times Square (Sep 2025): ~1.5 Gbps down, **~147 Mbps up**, 15 ms, 64T64R
- **80% population coverage by end March 2026** — three months early, ~6,737 sites
- Ookla: fastest 5G in Malaysia (H2 2025)

### 13.4 ULTRA IoT — the connectivity product

5G/4G **SIM** connectivity, per-SIM (50 MB–30 GB) or **pooled data** (25 GB–4 TB, **max 2,000 SIMs
per pool**), **Fixed Public IP**, **Private APN** ("Dedicated APN Access"), and **Private APN +
Fixed Private IP + IPsec** — the last still marked **"Coming Soon"**. Voice/SMS add-ons, roaming
(SG/ID/TH). Named industries: retail, agriculture, logistics, manufacturing.

Case studies: Qualcomm + City-Link Express (air-cargo tracking), Linux Power Buddy (kiosk
monitoring), ConnecticaZEN (health/safety), OxPay (retail + mobile food trucks).

**No enterprise network slicing, no QoS, no guaranteed uplink, no MQTT, no eSIM, and no
camera/venue/smart-building use case** is named anywhere in the IoT or Private Network material.
API Services = "Coming Soon". DIA is the only product with multi-level SLAs, and that is
fixed/wireline access, not 5G uplink.

### 13.5 Real venue deployments worth citing

- **Berjaya Times Square** — Malaysia's first fully 5G-covered mall; their demo used slicing for
  merchants' e-payments, online ordering and real-time monitoring. **This is Flowline's demo
  scenario with a real reference.**
- **Exchange 106 (TRX)** — 454 m tower, 453,885 m² in-building coverage, 900+ antennas, phased
  from Q4 2026, for smart parking, access control and IoT
- **Asia OneHealthcare** — 15 hospitals, IBC (1 Jul 2026)
- **Pavilion REIT malls**
- **HLGY Energy** private-5G MoU (12 Oct 2026; solar farm, drones, AI, smart CCTV) — **exploration
  stage, no KPIs disclosed**

Also unexplored for this project: an **Open API Solution** page and an **Enterprise Innovation
Platform (EIP)**.

## 14. How 5G integrates — and what it is actually for

### 14.1 The slice is bought, not built

There is no API, SDK or config file. Reserve is a plan on a SIM. **The "slice" is carrier-side
configuration.** What Flowline builds is everything around it:

| Stage | Status |
|---|---|
| Camera positions in the floor plan | exists (`space.cameras`, 2 in demo) |
| Camera **drawn** on the floor plan | **missing** |
| Camera → edge box (video in) | no edge hardware |
| Edge box: detect + track | `scripts/vision/` Python, 2.7 s/frame — too slow for live |
| Edge box → network (MQTT) | **no MQTT dependency in the workspace** |
| Network → API (ingest) | **no ingest endpoint** |
| Records → alerts → dashboard | built and working |

### 14.2 Bandwidth: not the constraint

Per sensor, counts only: 3 zones / 5 s + heat grid / 10 s ≈ **906 B/s ≈ 7.2 kbps**.

| Sensors | Uplink | Per day |
|---|---|---|
| 1 | 0.01 Mbps | 0.08 GB |
| 10 | 0.07 Mbps | 0.78 GB |
| 100 | 0.72 Mbps | 7.8 GB |
| 1,000 | **7.25 Mbps** | 78 GB |

Against **147 Mbps measured uplink**, 1,000 sensors is ~5% of capacity.

If raw 1080p were sent instead (~3 Mbps each), 100 cameras would need **300 Mbps** — double what
the network delivers. **The privacy design is also the bandwidth design.** Worth saying in the
pitch: it is an engineering consequence, not a slogan.

### 14.3 Storage, not bandwidth, is the scaling cost

| | Per sensor/day | 100 sensors/day |
|---|---|---|
| Heat grid | 67.7 MB | **6.8 GB** |
| Zone records | 10.5 MB | 1.05 GB |

100 sensors ≈ 8 GB/day ≈ **240 GB/month** at 30-day retention. `docs/decisions.md` already
anticipated this ("per-cell rows would be ~11k rows/s at 100 sites"), which is why the grid is
stored as one array per site per 10 s.

Consequences: retention must be short and rollups kept; the heat grid is optional (dropping it for
sensor-only sites cuts volume ~6×); compute scales linearly per zone, so 100 sensors is 100× the
CPU — fine on a server, not on a Raspberry Pi.

### 14.4 One SIM per site, either way

```
cameras ──RTSP──▶ edge box ──┐
                             ├──▶ ONE SIM ──▶ Flowline server
sensors ──PoE───▶ gateway ───┘
```

Many inputs, one gateway, one SIM. **Sensor-only does not complicate connectivity at all**, and it
removes the GPU box — the expensive part.

The gateway matters more than it looks: it buffers if 5G drops, so no data is lost. "Edge keeps
counting, data goes uncertain" is already the design (`AGENTS.md`, link-drop behaviour).

### 14.5 What 5G is actually for

With on-device sensors the stream drops to a few hundred bytes per second per sensor.
**Bandwidth was never the constraint — reliability is.** A dropped reading matters; a slow one does
not. And that is exactly where Reserve is weakest: clause 6.1 disclaims availability, not just
bandwidth.

**Flowline's reliability mechanism is its own degradation logic, not 5G.** `status: uncertain` with
`last_obs_age_s`, `unknown` for missing counts, amber Review before red, and built-in simulator
advice when the link drops — all transport-independent, all working on a dead link.

So the honest claim is narrower and more defensible than "reserved capacity":

> "Coverage where there is no wired network — events, pop-ups, kiosk fields — and it does not
> compete with shoppers' Wi-Fi. If the link dies anyway, the data goes stale on screen and we say
> so."

### 14.6 Wording that must change in the running code

The overclaim is not only on the slide — it is in the UI and the event log:

- `crates/sim/src/engine/controls.rs:100` logs `"Link: 5G slice (simulated), ~20 ms"`
- `web/src/pages/Now.tsx:449` renders `'5G slice'` in the Link tile

Per T&C 1.3, Reserve is explicitly *not* a dedicated slice and guarantees no bandwidth. Accurate
wording: "5G prioritised (simulated)" or simply "5G (simulated)". **This is a two-line fix and a
genuine correctness issue in the demo.**

## 15. The edge box, stated plainly

Not a hotspot, router or base station. It **consumes** network; it does not supply it. Shoppers'
phones have nothing to do with it.

```
┌─────────────────────────────┐
│  Edge box                   │
│  camera → detector (RF-DETR)│  runs locally
│        ↓                    │
│  counts, positions, times   │  ← only this leaves
│        ↓                    │
│  U Mobile SIM               │  ~1.2 GB/month
└─────────────────────────────┘
```

Two reasons it exists: **privacy** (raw footage stays on site) and **bandwidth** (a 1080p stream is
~2–4 Mbps continuous; counts are ~900 B/s — roughly 3,000× smaller).

**One box per site, not per camera.** Capacity is 8–30 concurrent streams, sized by
*streams × analysis FPS × model cost*. A Jetson Orin NX 16GB handles ~12 concurrent 1080p streams;
a 40-camera store typically needs 2–4 edge nodes. Existing CCTV reuse over **RTSP/ONVIF** is the
mainstream retrofit path.

**The honest catch:** `docs/vision.md:94` says CPU detection is ~2.7 s/frame, far too slow for
live alerting. Real edge hardware has a GPU or NPU. For the demo, `Sim` generates the records and
the edge box is a *design* answer, not a running one — `crates/edge/` does not exist and there is
no MQTT dependency.

Suggested one-liner for judges:

> "A small compute unit at each camera site. It runs person detection locally, discards the video,
> and sends only counts and positions over a U Mobile SIM — about 1.2 GB a month. The 5G is its
> uplink, not a service for shoppers. Today the simulator produces those records; the edge unit is
> the next phase."

## 16. Industry standard, and where Flowline sits

### 16.1 The standard architecture: hybrid edge + central

Consistent across vendors and independent sources — **edge inference, central aggregation**.
Pure-cloud is now the minority for real-time alerting.

| Layer | Where | Why |
|---|---|---|
| Frame-by-frame detection + tracking | edge (on camera or on-site box) | bandwidth, privacy, latency |
| Alert triggers, local actions | edge | sub-second alerts do not survive a cloud round trip |
| Cross-site dashboards, retraining, history | central / cloud | batch-shaped, consolidates well |

> "Time-critical work stays near the camera; aggregation and training go central."

### 16.2 Flowline already matches the standard pipeline

The documented industry chain for queue analytics:

```
camera → person detection (YOLO-class)
       → multi-object tracking (ByteTrack)
       → homography: map foot points to floor plan
       → point-in-polygon: which zone / queue
       → structured JSON events
       → API → dashboard + threshold alerts
```

`scripts/vision/pipeline.py` does **detect → track → metres (4-point calibration) → records**.
Same pipeline, including the homography step. The design was arrived at independently and matches.

The privacy model is the standard one *and* the endorsed one: the EDPB places simple counting at
the least-intrusive end of video analytics, and under GDPR Recital 26 anonymous aggregates fall
outside data-protection scope.

### 16.3 Where Flowline falls short

1. **Accuracy is below commercial grade.** Published CCTV-based counting is **82–90% in dense
   crowds** (error 10–18%); dedicated 3D stereo is 95–98%. The Mall result is **MAPE 30.5%** —
   roughly twice the error of a typical commercial CCTV deployment. It was RF-DETR nano on CPU with
   an assumed calibration, and `docs/challenge-coverage.md` already labels it "a baseline that
   undercounts dense crowds". Know the gap if a judge compares to vendor claims.
2. **No mounting height in the model** (§4.2) — the field that decides whether an existing camera
   will count well.

### 16.4 A line worth using

> "An alert nobody acts on within 60 seconds is a report, not a prevention."

This is why the Team flow — dispatch → Accept → On the way → Done → verify passage *and* entrance —
is the right shape. The loop closes on human action, not on a notification.

---

## 17. What slicing would actually do for Flowline

**The counterintuitive conclusion: slicing helps least where Flowline's design is strongest.**

Telemetry is ~906 B/s per sensor. Even congested Wi-Fi carries that. And the app is deliberately
built to survive a bad link — `uncertain` with `last_obs_age_s`, `unknown` for missing counts,
amber Review before red, built-in simulator advice when the link drops. That is a system
engineered to be robust to exactly what a slice protects against.

So "we need a slice so our counts get through" is a weak argument. The counts do not need it, and
when they fail the app already says so honestly.

### 17.1 Telemetry path vs control path

| Path | Traffic | Latency-sensitive? | Slice value |
|---|---|---|---|
| Telemetry — counts, heat grids | ~900 B/s | **No** — a queue forms over minutes | Low |
| **Dispatch → phone** | tiny | **Yes** — human action loop | **High** |
| **Phone → ack / done** | tiny | **Yes** — staff confirmation | **High** |
| **Post-action verify** | tiny | **Yes** — needs *fresh* data to prove the passage cleared | **High** |

**The post-action verify is the strongest case.** Verification re-grades the passage and entrance
*after* staff act. If the link delivers 2.5-second-old frames, the system is verifying against
stale state — which undermines the claim the product is built on.

### 17.2 Link lag has a measurable cost

The committed evaluation baseline (`docs/specs/eval-baseline-w0.txt`, 20 seeded runs per policy)
reports **obs→alert = 10 s** for Flowline, and the brief explicitly asks for "time from obstruction
to alert". `crates/cloud/src/link.rs` models crowded Wi-Fi as **2.5–3.2 s stale with 8% loss**
(asserted in its own test at line 126).

A degraded link would therefore push that headline metric from **10 s to roughly 12.5–13.2 s** —
a **25–30% degradation on a number judges are told to look at.**

**This is the honest business case, and it is Flowline's own, not U Mobile's marketing.**

> **Corrected 9 Dec:** this section previously said "obs→alert = 8 s" and "~10.5 s". Those figures
> were from an earlier build. The current baseline is **10 s**, so the degraded figure is
> **~12.5–13.2 s**. Live single-run numbers drift by a few seconds between runs, so quote the
> committed baseline, not a one-off run.

### 17.3 Where slicing becomes essential later

If video ever leaves the edge — HY4 drafting a floor plan from a frame, or Snap & suggest — uplink
jumps from ~1 kbps to ~3 Mbps per stream. **Then** a slice stops being nice and becomes necessary.

The current "no video ever leaves" stance is precisely what keeps 5G cheap and optional. Worth
stating explicitly, because it links the privacy decision to the connectivity cost.

**Update 9 Dec (built):** "New from video" uploads a clip to the owner's own Flowline server (the
edge in this design), analyses it there and deletes it. The only picture that leaves is ONE still
frame with every person blurred, sent to HY4 through the CodeBuddy CLI to name the place and
objects — the same rule as Snap & suggest (faces blurred at the edge, photo discarded). That is
one image per setup, not a stream, so it does not change the uplink sizing above.

### 17.4 The catch that limits all of this

Reserve's T&C disclaims **availability** (clause 6.1), not just bandwidth. Slicing is normally sold
on isolation and predictability, but no availability commitment is available on the 5G uplink. So
even with Reserve, **the degradation logic stays the real reliability mechanism.**

### 17.5 Where 5G actually helps — and how it accompanies Flowline

**The framing that matters: 5G accompanies Flowline. It is not part of it.**

Nothing in the application changes when a site moves from Wi-Fi to 5G. Same records, same rules,
same alerts, same dashboard. 5G is a **deployment choice the owner makes**, exactly like choosing
cameras or sensors (§8). Flowline's job is to behave correctly on whatever link it is given — and
it already does, because the degradation logic is transport-independent.

That is why this section produces no build items. It is positioning, not architecture.

#### Three different problems, and 5G solves one outright

| Situation | What 5G does | Needs Reserve? |
|---|---|---|
| **Venue Wi-Fi congested** | Bypasses it entirely — you are not on their Wi-Fi at all | **No** |
| **Cellular congested** (packed venue) | Reserve gives relative priority | Yes, best-effort |
| **No wired network at all** | It is the only option | Bonus, not essential |

**The first row is the big win and costs nothing extra.** In a packed mall the venue's Wi-Fi is
congested by shoppers — exactly when the alert matters. A U Mobile SIM never touches that Wi-Fi.
`crates/cloud/src/link.rs` already models the difference: crowded Wi-Fi = 2.2–3.0 s stale with 8%
loss, versus 5G at 18–25 ms.

#### The strongest case is event spaces, not congestion

Pop-ups, kiosk fields, event grounds, temporary installations: **there is no wired network.** 5G is
not a performance upgrade there — it is the only option. That is also where Reserve is easiest to
justify, because there is no free alternative to compare against.

This matches the argument already on `docs/5g-architecture-slide.html`: *"Crowds congest mall Wi-Fi
exactly when the alert matters"* and *"Many spaces have no wired network: events, kiosk fields,
pop-ups."*

#### The honest limit

In a genuinely packed stadium the **cellular network is congested too**. Reserve is relative
priority with no bandwidth guarantee and no SLA, and it vanishes if the device drops off 5G SA.
So "5G solves congestion" is too strong.

Accurate version:

> "5G avoids the venue's congested Wi-Fi, and Reserve gives best-effort priority on the cellular
> side. If the link still degrades, the data goes stale on screen and we say so."

That last clause is the degradation logic doing the work — and it is the part most competitors will
not have.

#### Precedent

**Berjaya Times Square** — Malaysia's first fully 5G-covered mall. U Mobile's own demo there used
slicing for merchants' e-payments, online ordering and real-time monitoring. That is Flowline's
scenario with a real customer reference.

#### The caveat to check before claiming it

**Is Reserve available on an IoT SIM?** It is currently sold as mobile postpaid (RM108/RM138), and
the ULTRA IoT portfolio does not mention Reserve. If IoT SIMs cannot get it, the "edge box on
Reserve" story needs rethinking — the box would have plain ULTRA5G, which still solves the
Wi-Fi-congestion and no-wired-network cases, just without the priority. See §19.

**Summary:** the understanding is right, but the order of strength is — **event spaces (5G is the
only option) > congested venue Wi-Fi (5G bypasses it, free) > congested cellular (Reserve,
best-effort).** Reserve's priority is the cherry on top, not the foundation.

### 17.6 Why U Mobile ULTRA5G — the justification

The sections above describe what Reserve *is*. This one makes the case, because the honest
argument is strong and does not need inflating.

**The one-sentence case:** a U Mobile SIM gives Flowline a link that does not depend on the venue's
own network, is available where no wired network exists, and — with Reserve — keeps the human action
loop responsive at the moment it matters. Flowline behaves correctly on any of them; this one is
simply the best transport to recommend.

#### Reason 1 — It bypasses the venue's Wi-Fi, which fails exactly when the alert matters

This is the strongest reason and it costs nothing extra. In a packed mall the venue's Wi-Fi is
congested by shoppers' phones — which is precisely the moment a spillover alert is worth having. A
U Mobile SIM never touches that Wi-Fi at all.

`crates/cloud/src/link.rs` already models the gap: crowded Wi-Fi is **2.2–3.0 s stale with 8% loss**,
against 5G at **18–25 ms**. That is not a marketing comparison; it is the simulator's own model of
the two links.

**This reason needs plain ULTRA5G, not Reserve.** Remember that — it matters at the end.

#### Reason 2 — In event spaces it is not an upgrade, it is the only option

Pop-ups, kiosk fields, event grounds, temporary installations: there is no wired network to plug
into. 5G is not a performance improvement there — it is the only way the system gets a link at all.

This is also where Reserve is easiest to justify, because there is no free alternative to compare
against. A site that has no network does not ask whether the priority is guaranteed; it asks
whether anything works.

#### Reason 3 — Reserve protects the control path, which is where latency actually hurts

Telemetry does not need a slice. The **human action loop** does (§17.1):

| Step | Why a stale link hurts it |
|---|---|
| Dispatch → phone | The instruction arrives late, after the floor has already moved |
| Phone → ack / done | The supervisor cannot tell who is already acting |
| **Post-action verify** | **The strongest case — see below** |

**The post-action verify is the real argument.** Verification re-grades the passage *after* staff
act, to prove the walkway cleared. If the link delivers 2.5-second-old frames, the system is
verifying against stale state — which quietly undermines the exact claim the product is built on.

#### Reason 4 — The cost of a bad link lands on a metric the brief asks for

The committed evaluation baseline reports **obs→alert = 10 s**, and the challenge brief explicitly
asks for "time from obstruction to alert". A degraded link pushes that to **~12.5–13.2 s** (§17.2)
— a **25–30% degradation on a number judges are told to look at.**

That is Flowline's own measurement, not U Mobile's marketing. It is the cleanest way to explain why
the link is worth paying attention to.

#### Why U Mobile specifically, and not any 5G SIM

Any 5G SIM bypasses venue Wi-Fi. These are the reasons the choice is not arbitrary:

| Reason | Evidence |
|---|---|
| **5G SA from day one** | Reserve *requires* SA, and clause 3.3 removes priority entirely if the device drops to 4G or 5G NSA. An operator without broad SA cannot deliver the product at all. |
| **Coverage already there** | 80% population coverage by end March 2026 — three months early, ~6,737 sites |
| **Uplink is the number that matters** | Measured **147 Mbps up** at Berjaya Times Square. 1,000 sensors need 7.25 Mbps — about **5% of it** (§14.2). Uplink is what an edge box needs, and public material is mostly downlink. |
| **Fastest 5G in Malaysia** | Ookla, H2 2025 |
| **The enterprise plumbing exists** | ULTRA IoT: pooled data to 4 TB across **2,000 SIMs**, Fixed Public IP, Private APN — the things a site gateway actually needs (§13.4) |
| **A real reference in our exact scenario** | **Berjaya Times Square** — Malaysia's first fully 5G-covered mall. U Mobile's own demo there used slicing for merchants' e-payments, online ordering and **real-time monitoring**. |
| **Venue-scale precedent** | Exchange 106 (TRX, 454 m tower, 900+ antennas), Pavilion REIT malls, Asia OneHealthcare (15 hospitals) |

#### What it does **not** buy you — say this before a judge does

- **No SLA, no guaranteed bandwidth, no availability commitment.** Clause 1.3 excludes a dedicated
  network, leased line, guaranteed bandwidth and SLA; clause 6.1 provides the service "as-is" and
  "as-available" with all liability disclaimed.
- **Priority vanishes off 5G SA** (clause 3.3). In a packed stadium the cellular network is
  congested too, so "5G solves congestion" is too strong.
- **Reserve may not be available on IoT SIMs at all** — it is sold as mobile postpaid today (§19).

#### Why the case survives the open question

This is the part worth remembering. **The two strongest reasons — Wi-Fi bypass and no-wired-network
— need only plain ULTRA5G, not Reserve.** If U Mobile confirms that Reserve is unavailable on IoT
SIMs, the justification loses its third tier and **nothing else changes**. The site still avoids the
venue's congested Wi-Fi; the event space still gets a link.

A recommendation that does not collapse when one feature turns out to be unavailable is a better
recommendation than one that depends on it.

#### The cost, stated plainly

Reserve Pro **RM108/month**, Reserve Elite **RM138/month**. Against a product whose measured effect
on the committed baseline is **892 s of blocked walkway with no system down to 133 s with
Flowline** — and 31.2 customers abandoning versus 7.4 — a single avoided spillover period is
plausibly worth more than a month of the plan.

**But we have no venue revenue data, so that comparison is the owner's to make, not ours to
invent.** Do not put a ringgit figure on a blocked walkway in the pitch unless the owner supplies
one. Quote the seconds, which are measured, not the ringgit, which is not.

#### The pitch version

> "We recommend deploying Flowline on U Mobile ULTRA5G for three reasons. First, it bypasses the
> venue's own Wi-Fi — which is congested by shoppers exactly when a spillover alert matters — and
> our simulator models that gap: 2.2 to 3 seconds stale with 8% loss on crowded Wi-Fi, against 18 to
> 25 milliseconds on 5G. Second, in event spaces and pop-ups there is no wired network, so 5G is not
> an upgrade, it is the only option. Third, Reserve keeps the human loop responsive: dispatch to
> phone, the acknowledgement back, and the post-action check that proves the walkway actually
> cleared — a check that is meaningless if it runs on 2.5-second-old data. U Mobile is the specific
> choice because their network is 5G SA from day one, which Reserve requires, with 80% population
> coverage reached three months early and 147 Mbps of measured uplink. We are not claiming a
> guaranteed slice — their terms exclude that, and we say so. Flowline's reliability comes from its
> own degradation logic: when data goes stale, the screen says so. That works on any link, and it is
> the part most competitors will not have."

---

## 18. Showing connectivity in the app

The mechanism already exists: the Link tile reports `mode`, `latency_ms`, `dropped_pct`,
`frame_age_s`. This is extension, not invention.

### 18.1 Per-sensor, not global

Each sensor has its own link. One site-level "link status" hides the sensor that is failing.
Connectivity belongs on the Sensors page (§11.3) **per device**, with a site-level rollup.

### 18.2 "Connected" and "prioritised" are different states

T&C clause 3.3: prioritisation **vanishes** if the device drops to 4G or 5G NSA. So a sensor can be
perfectly connected and receiving zero priority.

If link quality is ever displayed, that distinction matters — otherwise "5G" reads as yes/no when
it is not. This adds a fifth state to §10:

| State | Question | Source |
|---|---|---|
| **Prioritised** | Is Reserve actually applying? | network type = 5G SA |

### 18.3 The honest version of the nudge

Putting "upgrade to ULTRA5G" in an operations tool is a sales prompt, and owners distrust that.

The legitimate version is to **show the consequence, not the product**:

> "This alert was raised 2.5 s late — the link delivered a stale frame."

That is a fact about their operation, it connects to a metric the brief already asks for, and it
lets the owner draw their own conclusion. If their Wi-Fi is bad, the numbers say so. No vendor is
ever named.

It also doubles as pitch evidence: *link quality shows up in the evaluation metric* is a strong
argument, demonstrable with the existing simulated link.

---

## 19. Questions to put to U Mobile

- Is Reserve's priority **5QI scheduling** or a genuine RAN+core slice instance?
- Is there any **minimum uplink bitrate or MCS floor**? Public material is downlink/peak only, and
  uplink is what an edge box needs.
- Can DIA's SLA tiers combine with 5G radio for an end-to-end commitment?
- GA date for the encrypted **Private APN + IPsec** option?
- What is the **guaranteed floor** accuracy for counting, not the best case?
- Is Reserve available on **IoT SIMs**, or only on the mobile plans (RM108/RM138)?

---

## 20. What needs building, and in what order

**Nothing here is needed for the 10 Dec submission.** The simulator already emits exactly what a
sensor would, the SCENARIO badge is honest, and the brief allows synthetic data.

### 20.1 One genuine defect in the running code

The overclaim is not only on the slide — it is in the UI and the event log:

- `crates/sim/src/engine/controls.rs:100` logs `"Link: 5G slice (simulated), ~20 ms"`
- `web/src/pages/Now.tsx:449` renders `'5G slice'` in the Link tile

Per T&C 1.3, Reserve is explicitly *not* a dedicated slice and guarantees no bandwidth. Accurate
wording: `"5G prioritised (simulated)"` or simply `"5G (simulated)"`.

**Two lines, near-zero risk, and a real correctness issue in the demo.** Everything else below is
post-submission. **Done 9 Dec (`c35b9d6`): now reads "5G (simulated)".**

### 20.2 Post-submission order

| # | Item | Why this position |
|---|---|---|
| 1 | Fix the "5G slice" wording (§20.1) | 2 lines; a U Mobile judge could catch it |
| 2 | Add `height_m` + `tilt_deg` (§4.2) | biggest model gap; decides whether existing CCTV will count well |
| 3 | Add `label` to the sensor model (§9) | `Zone` and `ServicePoint` already have it; `Camera` is the odd one out |
| 4 | `Camera` → `Sensor` with `kind` (§4.1) | keep a `Camera` variant so nothing breaks |
| 5 | Draw coverage on the floor plan (§11.1) | data already exists and is validated; ~20–30 lines |
| 6 | Zone binding + capability declaration (§10) | makes `unknown` structural rather than accidental |
| 7 | Add `source` to the record (§8) | only matters with 2+ sensors per zone |
| 8 | Editor placement tool (§11.2) | real chunk; needs 2–7 first |
| 9 | Sensors page with per-sensor link state (§11.3, §18) | needs the model settled |
| 10 | Ingest endpoint + MQTT + `crates/edge/` | no hardware to test against until then |
| 11 | Evaluate real hardware | only after a 30-day manual count comparison (§5.2) |

### 20.3 The decision that shapes everything after step 7

With real sensors, `Inner.sim` stops being the floor and becomes a model *of* it (§8). Decide
deliberately:

**Is Flowline a simulator with a sensor front-end, or a sensor platform with a simulator for
what-if?**

The second is the real product and the bigger build. The answer determines whether steps 8–11 are
a feature or a rewrite.

---

## 21. Sources — 5G and industry architecture

Researched 9 Dec 2026. U Mobile figures are from U Mobile's own pages unless noted; accuracy and
cost figures elsewhere are published vendor ranges, not verified for any specific product.

**U Mobile (primary):**
- ULTRA5G Reserve T&C, version 7 April 2026 — `u.com.my/en/business/support/terms-conditions/postpaid/ultra5g-reserve`
- ULTRA5G Reserve product and FAQ pages; ULTRA Business postpaid plan page (RM45/68/108/138)
- ULTRA IoT / U Biz IoT enterprise page — SIM, pools, Private APN, IPsec "Coming Soon"
- Private Network enterprise page — no SLA, no architecture stated
- U Mobile newsroom: Berjaya Times Square launch (Sep 2025), Exchange 106 TRX, Asia OneHealthcare,
  Pavilion REIT, HLGY Energy MoU, City-Link Express × Qualcomm
- Open API Solution and Enterprise Innovation Platform (EIP) pages

**Industry architecture:**
- Glenn Fiedler, *Floating Point Determinism* (gafferongames.com) — IEEE 754 guarantees `+ - * / sqrt`
  but **not** transcendentals; also FMA contraction, x87 extended precision, reduction order
- FoundationDB, *Simulation and Testing* — "Determinism is crucial in that it allows perfect
  repeatability of a simulated run"
- Retail video-analytics deployment guides — hybrid edge/central, 8–30 streams per edge node,
  RTSP/ONVIF retrofit, accuracy bands by technology
- EDPB guidance on video analytics; GDPR Recital 26 (anonymous data)
- Retail analytics field guide — "An alert nobody acts on within 60 seconds is a report, not a
  prevention"


