# Flowline dashboard

React 19 + TypeScript + Vite. No UI libraries; plain CSS with the Hermes Ultramarine tokens. The API contract is `src/api/types.ts` (fixed, served by `crates/cloud` on port 8080).

```
cd web
npm install
npm run dev        # http://localhost:5173, /api proxied to http://localhost:8080
npm run typecheck  # tsc --noEmit
npm run build      # production bundle in dist/
```

Start the Rust server first (`cargo run -p cloud`). If it is down the UI shows a "Server offline" banner and reconnects every 3 s.

Routes (hash router): `#/live` (floor plan + Scenario Lab), `#/simulate`, `#/floor` (mobile-first), `#/evaluation`, `#/settings`.

Layout: `src/api` (types + client + SSE hook), `src/components` (FloorPlan, ScenarioLab, widgets), `src/pages`.
