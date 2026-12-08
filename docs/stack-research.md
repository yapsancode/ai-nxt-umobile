# Visitor Flow: tech stack research (7 Dec 2026)

Criteria per option: **Newness**, **Quality/maturity**, **Speed/feel**, **Ecosystem & long-term fit**, plus layer-specific (licence, scalability, pitch). Scores 1-5, 5 = best. No time limit applied.
Versions were read from GitHub release pages / crates.io unless marked; items marked *unverified* were not confirmed from a primary source.

## 1. App shell, UI, 3D

| Option | Version seen | New | Quality | Feel | Dashboard/3D | Ecosystem |
|---|---|---|---|---|---|---|
| **Tauri v2 + React/Vite** | 2.13.0 | 4 | 5 | 4 | 5 | 5 |
| **three.js / react-three-fiber** | r187 / R3F v10 beta (pin v9) | 4 | 5 | 4 | 5 | 5 |
| GPUI (Zed) | crate version unverified | 5 | 3 | 5 | 2 | 2 |
| Bevy | 0.20.1 | 5 | 3 | 5 | 4 (3D) / 2 (UI) | 3 |
| wgpu | 31.0.1 | 4 | 5 | 5 | 3 | 4 |
| egui/eframe | 0.38.0 | 3 | 4 | 4 | 4 | 4 |
| Slint | 1.19.1 (24 Nov) | 3 | 4 | 4 | 3 | 4 |
| Leptos | 0.9.0-rc2 | 3 | 4 | 3 | 3 | 4 |
| Dioxus | 0.8.0-alpha.4 (27 Nov) | 4 | 3 | 3 | 3 | 3 |
| Iced | 0.14.0 (Dec 2025) | 2 | 3 | 4 | 3 | 3 |
| Makepad | no useful release tag | 4 | 2 | 5 | 3 | 2 |

**Best:** Tauri v2 + React/Vite, three.js/R3F for the 3D floor view. Rust does the pipeline; the web layer has the charting and 3D ecosystem nothing native matches. Same pattern as monocode and chimera.
**Newest-Rust alternative:** Tauri v2 + Bevy (wasm) for the 3D view: more Rust showcase, heavier and rougher integration.
**Watch:** GPUI has the best raw feel but no chart/3D ecosystem; keep as an experiment.

## 2. AI / computer vision

Runtimes:

| Runtime | Version | New | Quality | Speed | Ecosystem | Notes |
|---|---|---|---|---|---|---|
| **ort** (ONNX Runtime) | 2.0.0-rc.15 (19 Oct), ORT 1.31 | 4 | 5 | 5 | 4 | CUDA, TensorRT, DirectML; base of every Rust vision stack |
| ultralytics-inference | official, on ort | 5 | 4 | 4 | 3 | YOLO only, AGPL models |
| usls | 0.1.11 / 0.2.0-alpha.3 | 3 | 4 | 4 | 2 | one maintainer |
| burn + burn-onnx | 0.22.1 / 0.23.0-pre.3 (30 Nov) | 5 | 3 | 3 | 3 | DETR op coverage unverified |
| candle | 0.11.1 (31 Oct) | 4 | 3 | 3 | 3 | no DirectML |
| tract | 0.23.11 (27 Nov) | 3 | 3 | 2 | 3 | CPU only |

Detectors (COCO AP / T4 TensorRT FP16 latency; third-party tables, not directly comparable across publishers):

| Model | AP / latency | Licence | Notes |
|---|---|---|---|
| **RF-DETR S / M** | 53.0 / 3.5 ms, 54.7 / 4.4 ms | **Apache-2.0** (Nano, Small, Medium, Large; verified on the rf-detr README 7 Dec; Atto/Femto/Pico/XL/2XL are PML 1.0) | NMS-free; best accuracy per ms |
| YOLO26 s / m | 48.6 / 2.5 ms, 53.1 / 4.7 ms | AGPL-3.0 or paid | Jan 2026, NMS-free, fastest CPU path |
| YOLO11 / YOLO12 | YOLO12-M 52.5 / 4.86 ms | AGPL | needs NMS |
| DEIMv2 | S 50.9 AP | unverified | DINOv3 backbone, Rust path untested |
| D-FINE | S 48.5 / 3.66 ms | Apache-2.0 | |

Trackers: **jamtrack-rs** (ByteTrack, OC-SORT, BoT-SORT, BoostTrack++; MIT; git dependency, not on crates.io).
Video: video-rs 0.13.0 / ffmpeg-next 9.1.0 (both need FFmpeg libs on Windows).
GPU: CUDA/TensorRT via ort. DirectML is in sustained engineering (Microsoft moving to WinML), so not a long-term bet.
Wait forecast: Erlang-C (M/M/c) queueing model as the explainable baseline, small ML correction on top.

**Best:** RF-DETR S/M (ONNX) → ort with TensorRT/CUDA → jamtrack-rs OC-SORT/BoostTrack++ → zone polygons + dwell time → Erlang-C wait forecast.
**Alternative:** YOLO26 via ultralytics-inference: most mature tooling, but AGPL means open-sourcing or a paid licence.
**Test first:** RF-DETR ONNX export running on ort's TensorRT EP.

## 3. Data, streaming, backend

| Database | Version | Licence | New | Quality | Scale | Ecosystem | Pitch |
|---|---|---|---|---|---|---|---|
| **PostgreSQL + TimescaleDB** | 2.32.1 (19 Nov) | Apache core + TSL | 3 | 5 | 4 | 5 | 3 |
| **GreptimeDB** (Rust) | 1.3.2 (30 Nov) | Apache-2.0 | 5 | 4 | 5 | 3 | 5 |
| ClickHouse | 26.11.7 | Apache-2.0 | 3 | 5 | 5 | 4 | 3 |
| QuestDB | 10.2.0 | Apache-2.0 | 4 | 4 | 4 | 3 | 3 |
| InfluxDB 3 Core (Rust) | 3.12.3 | MIT/Apache | 4 | 3 | 3 | 3 | 3 |
| DuckDB | 2.0.0 | MIT | 4 | 4 | 2 | 3 | 2 |
| SurrealDB | 3.3.0 | BSL 1.1 | 4 | 3 | 3 | 2 | 3 |
| Turso (SQLite in Rust) | 0.9.0-pre.6 | MIT | 5 | 2 | 2 | 2 | 3 |

| Transport | Version | New | Quality | Scale | Ecosystem | Pitch |
|---|---|---|---|---|---|---|
| **MQTT 5** (rumqttc 0.25.1; EMQX broker) | | 2 | 5 | 4 | 5 | 4 |
| **Zenoh** (Rust) | 1.10.2 | 5 | 4 | 4 | 3 | 5 |
| NATS (async-nats) | 0.53.0 | 4 | 4 | 5 | 4 | 3 |
| QUIC (quinn) | 0.11.x | 4 | 4 | 4 | 3 | 4 |

Rust access: **sqlx 0.9.1** (async, compile-checked; repo moved to transact-rs/sqlx). SeaORM 2.0.4 if an ORM is wanted.
Web: **axum 0.8.9** + **SSE** for dashboard pushes.
Load: zone counts ≈ 200 rows/s at 100 sites (10 zones, every 5 s). The 0.5 m grid is stored as one compressed array row per site per 10 s (10 rows/s), not one row per cell (which would be ~11k rows/s). See `docs/ai-data-design.md`.

**Best (operable):** EMQX MQTT 5 → Rust ingest → TimescaleDB (TencentDB for PostgreSQL in production) → axum + sqlx + SSE.
**Best (newest, Rust end to end):** Zenoh edge mesh + GreptimeDB, Postgres kept for relational data.
**Unverified:** TencentDB's TimescaleDB version and whether compression/continuous aggregates are enabled (search snippets only).

## Open decisions
1. Database: **DECIDED 7 Dec: PostgreSQL + TimescaleDB + PostGIS via sqlx.** Chosen over MariaDB/MySQL for hypertables, continuous aggregates, compression, retention policies, PostGIS zone polygons and LISTEN/NOTIFY; over GreptimeDB for maturity.
1b. Delivery: **DECIDED 7 Dec: browser on localhost.** Rust axum server serves the web dashboard; any device on the network (control room, floor staff phones). Native later via Tauri wrap or a GPUI control-room app on the same Rust core.
1c. LLM: **DECIDED 7 Dec: Tencent HY4 via TokenHub** (OpenAI/Anthropic-compatible API). `hy4-flash` (224B total / 12B active MoE, 1M context, image input, `reasoning_effort: no_think` for fast replies) for the fast path; `hy4` (GA 4 Nov 2026, deep reasoning, 64K output) for recommendations. Rust backend calls the API over the 5G link. CodeBuddy CLI (`codebuddy -p --output-format json --model ...`) for development and headless ops tasks.
1d. 3D: **DECIDED 7 Dec: three.js r187 (latest, 30 Oct 2026) with the WebGPURenderer + TSL node materials** (falls back to WebGL2 automatically), via @react-three/fiber **v10 beta** (renders with WebGPU by default; beta.1 out 5 Dec 2026) + drei. Pin exact versions in package.json. Fallback if the beta bites: R3F v9 stable on WebGL2. Heatmaps as GPU shaders (TSL) over the PostGIS floor grid.
1e. Status of 2 and 3 below: **current picks** (MQTT 5, RF-DETR), to be confirmed by the Phase 0 spikes.
2. Edge transport: MQTT 5 (standard) or Zenoh (newer, Rust, strongest 5G/edge story)?
3. Detector: RF-DETR (Apache) or YOLO26 (AGPL)?
4. 3D view: **closed**, see 1d (three.js r187). Bevy dropped.
