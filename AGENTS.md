# AGENTS.md: Flowline

Instructions for coding agents working in this repo. Read this first, then `PLAN.md`.

## What this is

**Flowline**: resource utilisation for shared spaces (checkouts and staff matched to demand, both ways; reframed 9 Dec from "queue spillover management"). AI NXT 2026 hackathon, Challenge 01 "Intelligent Visitor Flow and Space Utilisation" (https://krackeddevs.com/ainxt/challenges/visitor-flow). Submission: **Thu 10 Dec 2026, 12:00**.

It spots when a service queue starts blocking a through-passage, forecasts it before it happens, simulates responses (open lane 2, split line, reroute), recommends one with Tencent HY4, dispatches it to floor staff, and verifies the passage and entrance cleared. Users: a property operations supervisor (decides) and the floor team (acts). Any space: the owner sets up their own floor plan or event space.

## Source of truth

| File | Holds |
|---|---|
| `PLAN.md` | scope, build order, demo script; **follow its phase order** |
| `docs/challenge-coverage.md` | every requirement from the challenge page and its status |
| `docs/ai-data-design.md` | data model, heatmap layers, HY4 tools, Snap & suggest |
| `docs/scenario-lab.md` | simulated floor controls, events, presets |
| `docs/industry-research.md` | LOS standards, simulator model, evaluation metrics |
| `docs/stack-research.md` | decided stack and versions |
| `design/DESIGN-BRIEF.md` | look and feel (use **Art direction v2** only) |
| `design/ui/*.png`, `design/floorplan-2d.html` | mockups to match |

If code and these docs disagree, ask; don't silently change the plan.

## Stack (decided; don't swap without asking)

- **Rust** (stable, edition 2024) workspace: tokio, axum (REST + SSE), serde, sqlx, thiserror.
- **Storage (status 9 Dec)**: two layers. (1) Live session archive in **SQLite** (`crates/store`, sqlx with bundled SQLite, schema embedded and applied at startup; no service): incident events, zone counts every 5 simulated s, heat grids every 10 simulated s; counts and grids expire after 30 real days. Written by one writer task through a bounded queue, never from the sim tick. `FLOWLINE_DB=<file>` moves it (unusable explicit path: startup fails), `FLOWLINE_DB=off` disables it; with nothing set and `data/flowline.sqlite3` unusable, the server logs one warning and runs without it. `GET /api/archive` reports it. (2) Daily history summaries for the staffing plan, Ask and Results are JSON day files in `data/history/` (28 days per site). PostgreSQL + TimescaleDB + PostGIS for many sites is planned, not built. `crates/wasm` must never depend on `store` (sqlx does not build for wasm32).
- **Web**: React + TypeScript + Vite in `web/`; three.js **r187** (WebGPURenderer + TSL), @react-three/fiber **v10 beta** (fallback v9), drei. Pin exact versions.
- **AI**: AI is switchable in Settings: own API key (BYOK, OpenAI-compatible presets) or the WorkBuddy/CodeBuddy CLI (signed-in account or CODEBUDDY_API_KEY); built-in text is always the fallback. One dispatcher (`ai::complete`, `ai::describe_image`) picks API (`ai::chat`) or CLI (`ai/cli.rs`). Default API preset **Tencent HY4 Flash** via TokenHub (`https://tokenhub.tencentmaas.com/v1`, `hy4-flash`, key in `.env` as `TOKENHUB_API_KEY` or pasted in Settings); other presets: Gemini 4 Hydrogen, OpenRouter, DeepSeek V4.1 Flash, OpenAI, or Custom (`GET /api/ai/providers`).
  - Used for: recommendation card, Ask, staff brief, Telegram alert wording, and the one blurred video still (as an `image_url` message). Numbers never come from the model; always keep the built-in (simulator) text as the fallback when AI is off, there is no key or the call fails.
  - CodeBuddy / WorkBuddy is used **at runtime** as one of the two AI engines (how, and what we measured, is in `docs/CODEBUDDY.md`). It did not write Flowline's code. Read-only MCP tools for the model are still planned, not built.
- **Edge link**: MQTT 5 (rumqttc). Detection: RF-DETR on `ort` + jamtrack-rs (Phase 3). These two are current picks, not final.

## Layout

```
crates/
  proto/   record types shared by everything (serde)
  space/   generic layout: walls, fixtures, typed zones, service points (metres); JSON import/export
  sim/     simulated floor (Scenario Lab) + what-if engine; collision-free speed model; runs on any space
  cloud/   ingest, rules, LOS, alerts, forecast, axum API + SSE
  wasm/    the same engine compiled for the browser (solo mode, tuandev.app/flowline)
  store/   SQLite session archive (sqlx, bundled SQLite; server only, never linked into wasm)
  mcp/     (planned) read-only MCP server for HY4/CodeBuddy tools
  edge/    (planned) live detector + tracker → records
web/       dashboard (React + Vite + three.js)
scripts/vision/  offline Python video pipeline (uv): count accuracy, clip → tracks → floor plan
docs/  design/  (see docs/README.md)
```

## Domain rules (get these right)

- **Units are metres and seconds.** Floor grid cell = 0.5 m. Never store pixels.
- **Three separate measures** per zone: arrivals/min, people waiting, people passing/min.
- **Record format** (from the challenge's sample record):
  `{window, zone, waiting_est, arrivals_per_min, passing_per_min, passage_overlap_s, frame_ts, confidence, status: ok|uncertain|unknown}`
- **Passage LOS (Fruin, people/m²)**: A <0.31 · B 0.31–0.43 · C 0.43–0.72 · D 0.72–1.08 · E 1.08–2.15 · F >2.15.
  Watch at C, alert at D, critical at E. Compute on density smoothed over a 2 × 2 m window and 15–30 s, **never raw 0.5 m cells** (one person = 4 p/m²).
- **Review, not alert**: a stationary group is judged by position and duration; show amber Review before red.
- **Uncertain data**: stale zone → `uncertain` with "last observation N s ago"; missing count → `unknown`, never 0.
- **After an intervention**, check both the passage *and* the entrance.
- **Simulator**: checkouts are service stations (service time distribution, default 10 s); sanity-check against Erlang C and Little's law.
- **HY4 recommends, the supervisor decides.** Every recommendation carries move, reason, evidence (numbers), confidence, caveats.

## Privacy (non-negotiable)

- No video or images are stored or sent off the edge. Only counts, grid values, positions and timestamps.
- Snap & suggest: faces blurred at the edge, photo discarded after processing.
- MCP tools exposed to HY4/CodeBuddy are **read-only**.
- Never commit secrets. TokenHub key lives in `.env` (`TOKENHUB_API_KEY`), which is git-ignored.

## Demo honesty

- Simulated data shows a **SCENARIO** badge. Simulated 5G is labelled "simulated".
- Floor dimensions in the demo (20 × 14 m, 2.00 m passage) are **assumed**; label them.
- Evaluation numbers must come from actual runs, never typed in.

## UI

Hermes Ultramarine: ground `#141412`, card `#1B1B19`, border `#2F2F2C`, text `#F3F3EE` / `#A6A69E`, primary `#0000F2`, strokes/charts `#7FA2FF`. Status colours only for status: amber = watch/review/setup, red `#FF6B5E` = alert, green `#7ED79B` = cleared. Inter for UI and numbers (tabular), IBM Plex Mono for small labels/timestamps. 8 px grid, 6–8 px corners, 1 px borders, no heavy shadows. Professional digital-twin look; no anime/cel shading. Charts need axes and units. Match `design/ui/` mockups.

## Commands

```
# Rust (on Windows the build folder is set by CARGO_TARGET_DIR=D:/flowline-rust-target)
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                                  # includes crates/store and crates/cloud/tests/sqlite_restart.rs (real server processes, temp files)
cargo test -p cloud --test sqlite_restart               # events survive a restart; Reset starts a fresh list
FLOWLINE_DB=off cargo run --release -p cloud            # no archive; FLOWLINE_DB=<file> picks the file (default data/flowline.sqlite3)
cargo run --release -p cloud                            # API + SSE on http://localhost:8080
PORT=8091 cargo run --release -p cloud                  # a second server on another port
cargo run --release -p cloud -- gen-history --site demo-concourse --days 28 --seed 1
cargo run --release -p sim -- --preset spot-a-queue --seed 42
cargo run --release -p sim -- --eval                    # seeded evaluation table (docs/specs/eval-baseline-w0.txt)
cargo run --release -p sim -- --site mall-supermarket --eval    # --site <id>: demo-concourse (default), mall-supermarket, restaurant-qsr, clinic-outpatient, kiosk-hall, event-entry
cd web && npm install && npm run dev                    # dashboard (proxies /api to :8080)
cd web && npm run typecheck && npm run build            # web/dist, served by cloud
cd scripts/vision && uv sync                           # Python 3.12 vision pipeline
cd scripts/vision && bash run_count_accuracy.sh small 0.3 4   # all 2,000 Mall frames -> docs/results/
cd scripts/vision && uv run python pipeline.py --video <clip.mp4> --calib calib-meva.json --out ../../docs/results/pipeline-demo
powershell -File scripts/publish-site.ps1              # republish tuandev.app/flowline
```

Not built yet (leave out of the list until they exist): `docker compose up -d db`, `sqlx migrate run`.
The PostgreSQL/TimescaleDB/PostGIS store is still on the plan; the session archive is SQLite and daily history summaries are JSON day files in `data/history/`.
See `docs/CHECKLIST.md` for what is done and what is missing.

## Working rules

- Small, focused changes; one concern per commit with a clear message. Keep `git status` clean.
- Every crate gets unit tests; `sim` and `cloud` rules get deterministic tests with a fixed seed.
- Run fmt, clippy and tests before saying something is done, and report what you actually ran.
- Don't add dependencies casually; say why in the commit.
- Windows is the dev machine: use paths and scripts that work there.
- Log CodeBuddy usage (what it generated, what was changed) in `docs/CODEBUDDY.md`; judges ask for it.
- If a step needs a decision (open choices above, anything that changes scope), stop and ask.
