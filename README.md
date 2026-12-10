# Flowline

[Open the Flowline demo](https://flowline-99y.pages.dev/) · No login or room code required.

**Resource utilisation for shared spaces.** Flowline opens a checkout or counter when a line is about to block the walkway, and closes one (freeing the staff member) when it is quiet. It tests the options in a simulator on the same customers before anyone acts, sends the task to a named person's phone, then verifies that the walkway **and** the entrance cleared. AI recommends; the supervisor decides.

Built for [AI NXT 2026](https://krackeddevs.com/ainxt/challenges/visitor-flow), Challenge 01: Intelligent Visitor Flow and Space Utilisation.

The public dashboard runs the simulator in your browser on Cloudflare Pages. Open **Live** to watch the queues, then **Simulate** to compare what happens when another checkout opens. The demo works while the live server is offline.

![Flowline live floor: 3D view, zones, forecast and recommendation](docs/pitch-assets/app-live.png)

## What we learned at AI NXT 2026

We didn’t make the top 10. We also made a rookie mistake with our submission. The link we gave the judges opened a room-code prompt, and we’d forgotten to include the code. They couldn’t get past the join screen to see the floor simulation.

The demo linked above now opens without a code. Next time we’ll open the exact submission link in a fresh browser and try the demo using only what we’ve given the judges.

## Run a shared session locally

Run the Rust server for a shared floor, staff dispatch, customer QR check-in and the SQLite archive. The local dashboard opens at `http://localhost:8080`.

```bash
npm install --global wasm-pack@0.15.1             # once, to build the browser engine
rustup target add wasm32-unknown-unknown
cd web && npm ci && npm run build:engine && npm run build && cd ..
cargo run --release -p cloud                       # API + dashboard on http://localhost:8080
cd web && npm run dev                              # optional: dev server (proxies /api to :8080)
```

Needs stable Rust and Node 22. Optional: an AI key (`TOKENHUB_API_KEY` in `.env`, or paste one in Settings).

## Real vs simulated

| Part | Status |
|---|---|
| Floor, people, queues, counts, alerts, forecast | **Simulated** (seeded; SCENARIO badge on screen) |
| Floor sizes in the demo (20 x 14 m, 2.00 m passage) | **Assumed**, labelled |
| 5G link, cameras, edge box in the network layer | **Simulated**, labelled |
| Video clip -> tracks -> floor plan (`scripts/vision`) | Real, offline pipeline; not a live camera feed |
| Count accuracy on the CUHK Mall dataset | Real: MAE 10.02 over 2,000 frames (undercounts dense crowds) |
| History | 28 days per site of **synthetic** data, JSON day files |
| Live session archive | Real, in SQLite on the server: events, zone counts and heat grids (counts and grids kept 30 days). The values stored are simulated. Daily history summaries for the staffing plan are still files. Postgres/Timescale for many sites is planned. |
| MCP tools, live camera ingest | **Not built** |

## Evaluation (simulated)

Concourse pop-up, 20 seeded runs per policy (`cargo run --release -p sim -- --eval`; output in [`docs/specs/eval-baseline-w0.txt`](docs/specs/eval-baseline-w0.txt)):

| Policy | Walkway blocked | Average wait | Walk-aways |
|---|---|---|---|
| No system | 892 s | 181 s | 31.2 % |
| Simple rule (open at queue > 8) | 258 s | 65 s | 11.8 % |
| **Flowline** | **133 s** | **51 s** | **7.4 %** |

Walkway blocked in seconds (none / simple rule / Flowline) on the other sites: supermarket 335 / 38 / 55 (the simple rule blocks less there; Flowline's waits are shorter), restaurant 397 / 92 / 39, clinic 122 / 17 / 10, kiosk hall 59 / 51 / 4, event entry 346 / 162 / 146. All simulated.

## What it does

- Live floor (3D and 2D) with zones, Fruin level-of-service grades, and a forecast before the line spills
- Recommendation card; **Simulate** shows before/after on the same customers
- Team page: join by QR, roster, tasks on phones (accept / done / can't)
- Telegram alerts (optional); staffing plan per 15 min (Erlang C); space-use card
- Floor-plan editor; six built-in templates (concourse pop-up, supermarket, restaurant, clinic, kiosk hall, event entry), each with a sensor + network layout
- Video clip -> draft floor plan (clip analysed on the server and deleted; one blurred still goes to the AI)
- Guided demo run; same simulation results on Windows, Linux and WebAssembly

## Repo layout

```
crates/proto   record types shared by everything
crates/space   floor-plan model, templates, network layout (metres)
crates/sim     simulated floor + what-if engine
crates/cloud   REST + SSE server, rules, forecast, AI, team, history
crates/wasm    the same engine for the browser
web/           dashboard (React + TypeScript + Vite + three.js)
scripts/vision offline Python video pipeline (uv)
docs/  design/ plans, research, results, mockups
```

## AI and 5G

**AI.** Settings switches between your own API key (presets; default Tencent HY4 Flash via TokenHub), the WorkBuddy/CodeBuddy CLI, or off. The model words the recommendation, Ask answers, staff briefs and Telegram alerts, and reads one blurred video still. Numbers never come from the model; the built-in text is always the fallback.

**5G.** The link is simulated and labelled as such; we have no real 5G measurements. The recommendation is deployment: cameras on Ethernet to an edge box that sends counts only, uplink over wired, 5G, or wired with 5G backup, staff phones on 5G. U Mobile ULTRA5G Reserve is best-effort priority, not a network slice.

**Privacy.** No video or images are stored or sent off the edge; only counts, positions and timestamps.

## Checks

```bash
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace      # 228 tests
cd web && npm run typecheck
```

CI (`.github/workflows/ci.yml`): fmt, clippy and tests on Windows and Linux, a WebAssembly build, and the web typecheck.

## Docs

All documents are indexed in [`docs/README.md`](docs/README.md). Start with [`docs/challenge-coverage.md`](docs/challenge-coverage.md) (every requirement and its status), [`docs/CHECKLIST.md`](docs/CHECKLIST.md), [`docs/how-the-simulation-works.md`](docs/how-the-simulation-works.md), [`docs/vision.md`](docs/vision.md), [`PLAN.md`](PLAN.md) and [`AGENTS.md`](AGENTS.md).

## Team

Team / credits: _to be added_.

## Licence

[MIT](LICENSE)
