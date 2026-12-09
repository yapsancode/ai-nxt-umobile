# Spec: Checkout wording, simulation control panel, sidebar + legend, floor-plan editor

Owner request (8 Dec 2026): "lets not name it Till, lets name it Checkout; change how the simulation is
controlled because it's not user friendly; the legend overlaps things, make it collapsible, bottom left,
not overlapping; move the floor-plan selection to the left sidebar; make it customisable/scalable and
practical as per the challenge." The owner chose a **full drag-and-drop floor-plan editor** and a
**single control panel that replaces the Demo controls drawer**.

The API contract is fixed in `web/src/api/types.ts` (search "Control panel mode", `CheckoutState`,
`CheckoutPatch`, `LineMode`, `PlanEvent`, `CheckoutPlan`, `PlanStart`, `SpaceCheck`, `SiteInfo.custom`,
the endpoint list) and `web/src/api/client.ts` (`api.siteSpace/checkSpace/saveSpace/deleteSpace`,
`ScenarioPatch.checkouts/line`). `web/src/engine/local.ts` + `worker.ts` already call the wasm methods
`site_space`, `check_space`, `save_space`, `delete_space`. Do not change these files; if the contract is
wrong, say exactly what to change in your final report.

Read first: `AGENTS.md` (rules, palette, units), the `crowd-queue-simulation` lessons summarised below.

Owner-UI lessons that apply to all UI work:
- Target device: iPad landscape, **1180 × 820, no page scroll**. 13–14 px body text, numbers ≤ ~22 px,
  status colours only as small dots/chips, no banners or giant cards. Use theme CSS variables
  (`--line`, `--text`, `--sub`, `--blue`, `--link`, `--amber`, `--red`, `--green`, …); both dark and
  light themes must work.
- Plain owner words. Label every control by what it does ("Open at 12:36", "Show the next 15 min").
  No ids (`open_lane_2`), no LOS letters, no "till".

---

## Part 1 — "Till" → "Checkout" (every user-visible string)

Rename in UI text, server labels, verdicts, task titles, notes, alert reasons, AI prompt, floor labels:
- "Till 1" → "Checkout 1"; "till 2 · closed" → "Checkout 2 · closed"; "Line for till 1" → "Line for checkout 1".
- "Open another till" → "Open another checkout"; "Staffed tills open" → "Checkouts open";
  "tills" in counts → "checkouts"; "self-checkout" stays.
- Keep API field names and ids unchanged (`tills`, `lane2`, `open_lane_2`, `lanes`): only words people read.
Tests that assert old wording are updated, not deleted.

## Part 2 — Engine + server (Rust: crates/*)

### 2a. Per-checkout control (live and plans)
- Each checkout has its own `service_s` (default = site default, e.g. 10 s staffed, slower for
  self-checkout as today). The existing global `service_s` control sets ALL checkouts.
- `ScenarioControls.checkouts: CheckoutState[]` on GET; POST /api/scenario accepts
  `checkouts: CheckoutPatch[]` (open/close a staffed checkout by id, set its service_s) and
  `line: LineMode` (normal = straight + no reroute + no shared; folded; into_aisle = reroute;
  shared = single_line, only when the site has 3+ checkouts, else 400 with a plain message).
  `tills` stays the count of open staffed checkouts and stays in sync.
- `Frame.lanes[]` gains `id`, `label`, `service_s`.
- Opening a specific checkout id opens THAT checkout (cashier walks to it), not "the next one".

### 2b. Plan panel mode (POST /api/plan), see the comment block in types.ts
- Panel mode when `checkouts` or `line` is present. Two futures with common random numbers:
  "Do nothing" (copied/starting state) and "Your change" (`checkouts` applied at each `at_s`,
  `line` at `line_at_s`). `service_s` in `checkouts` applies to both. `customers_per_min`,
  `passers_per_min` (absolute; default = copied live value or site default) and `events`
  (`tour_group`, `lunch_rush`, `cashier_break`, `group_in_walkway` at `at_s`) apply to both.
- `PlanResult.baseline` = Do nothing, `PlanResult.suggested` = Your change (label like
  "Open Checkout 2 at 12:36 · fold the line"), `others` = the stock responses as today,
  `verdict` compares Your change vs Do nothing in one plain sentence (real gains only).
- `PlanResult.start: PlanStart` is ALWAYS returned (both modes): clock, customers/passers per min,
  every checkout's state, line mode, so the panel can show the starting values.
- Non-panel requests keep working exactly as now (existing tests must still pass).
- Same in the wasm engine (`crates/wasm`): `plan`, `scenario`, `set_scenario` accept/return the new fields.

### 2c. Custom floor plans (any space the owner draws)
- `space::check(&Space) -> SpaceCheck` (serde shape in types.ts) with plain-English errors. Required:
  at least one checkout (a service point lane), one walkway (`passage` zone), one queue area
  (`queue` zone), an entrance (an `entry` zone or a door opening), plan inside 4–200 m each side,
  every point inside the plan, checkouts not inside solid fixtures/walls, zones with ≥ 3 points and
  area > 0.5 m². Warnings for odd-but-runnable cases. Also check the simulator can actually build
  lines: any failure there becomes an error message, never a panic.
- **The simulator must run any plan that passes `check`**: `SimLayout::generated` currently assumes
  lines run along y and doors are labelled "Entry"/"Exit" (`expect`s). Generalise: line direction from
  each checkout toward the queue area's centre (snap to the dominant axis), entrance = door labelled
  Entry, else the door/opening nearest the entry zone, else the entry zone centre; exit = door labelled
  Exit, else the entrance. No `expect`/`unwrap`/index panics on editor input. Keep the two built-in
  sites' behaviour and numbers unchanged (their tests/eval must not move).
- Robustness test: a deterministic generator of ≥ 200 random editor-like plans (random size, 1–12
  checkouts in a row or column on any side, queue area, walkway across or along, shelves, doors):
  for each, if `check(...).ok` then building the sim and running 120 simulated seconds must not panic,
  and people must get served. Plus hand-written tests: a plan with the line running left→right, one
  with the walkway along the left wall, one 60 × 40 m hall with 12 checkouts.
- Registry: built-in sites stay templates; custom spaces get ids `custom-<n>` (`n` increasing).
  `Space::by_id` (or a registry beside it) must find custom ones; `GET /api/sites` lists built-ins then
  customs with `custom: true`. Server persists each custom space to `data/spaces/<id>.json`
  (create dir; load all at start; skip unreadable files with a log line). Endpoints exactly as in the
  types.ts comment; manager-only like other write routes; editing the ACTIVE custom site re-applies
  it to the live floor (same as switching to it).
- wasm: `site_space(id)`, `check_space(json)`, `save_space(json) -> SiteInfo`, `delete_space(id)`
  (in memory; the browser keeps them in localStorage via local.ts), and `sites()` includes customs.
- Space JSON: lanes carry optional `kind` and `label` (serde default; built-ins set them).

## Part 3 — Web: control panel, sidebar, legend (web/src, except the editor files)

### 3a. Left sidebar (replaces the 56 px icon rail and the top-bar site picker)
~200 px wide panel, top to bottom:
1. **Floor plans**: list of `api.sites()` (name + "N checkouts · W×D m"), active one marked; click to
   switch (`api.setSite`), keep the existing confirm if it resets the floor. Under the list:
   "+ New floor plan" → `#/floors`, and an "Edit" link on each row (custom AND built-in; built-in opens
   as a copy) → `#/floors?edit=<id>`. Custom rows also get Delete (confirm; not the active one).
2. **Pages**: Live, Simulate, Floor team, Results, Settings (icons + words).
Remove the site picker from the top bar. Must still fit 1180 × 820 with no page scroll; collapse to the
icon rail below 900 px wide.
Add the route `#/floors` → `import { FloorEditor } from './pages/FloorEditor'` (manager only).

### 3b. Legend
Collapsible, **bottom-left of each floor view, never covering the floor drawing**: reserve a thin
bar along the bottom of the floor card (the floor SVG / 3D canvas is laid out above it, not under it).
Collapsed (default): a small "Key" chip in that bar. Expanded: a compact 2–3 row key in the same bar,
the floor area shrinks to make room (no overlay). Remembers open/closed. Same for Live, Simulate and the
3D view. Also fix the other overlay collisions seen on 8 Dec: on Simulate the "View in 3D" button sat on
top of the status strip and the "SIMULATED" badge on the legend — no floor overlay may overlap another.

### 3c. Simulation control panel (Simulate page right column; also the Live demo feed)
One reusable component `web/src/components/ControlPanel.tsx`, top to bottom, compact:
1. **Starting point**: "Copied from live at 12:34" + "Copy live again" / "Empty shop" (as today).
2. **Customers**: "Customers to checkout" stepper/slider in per minute (shows the copied value as
   "now 6/min"), "People walking past" per minute. Events as chips: Tour group · Lunch rush ·
   Cashier break · Group stops in walkway, each with "at +N min" (default +2) — tap to add/remove.
3. **Checkouts**: one compact row per checkout from `start.checkouts`: label, Open/Closed switch
   (self-checkouts show "always open"), seconds per customer (− 10 s +), and when the switch differs
   from the starting state an "at: now / +1 / +2 / +5 min" chooser. Supermarket (10 checkouts) must fit
   without page scroll (the panel itself may scroll inside if needed, rows ≤ 30 px).
4. **Line**: Normal · Folded · Into aisle · Shared (Shared only when 3+ checkouts) + the same "at".
5. **Show the next**: 10 / 15 / 20 min. Re-run automatically ~400 ms after the last change (debounce),
   keep the current result visible while running, show a small spinner.
Result area below stays (headline vs doing nothing, the table, other changes), worded with "checkout".
Send to floor team: keep the existing behaviour.
Requests use panel mode (`customers_per_min`, `passers_per_min`, `events`, `checkouts`, `line`, …).
Until the server supports panel mode the response lacks `start`; fall back to `frame.lanes` for the
checkout rows so the page never crashes.

**Live demo feed**: delete `DemoControls.tsx`'s drawer; the top-bar button "Demo controls" becomes
"Demo feed" and opens a popover with the SAME sections 2–4 applied live through `api.setScenario`
(`checkout_per_min`, `passers_per_min`, `checkouts` patches, `line`, `event`), plus a "Demo only"
footer: preset (Normal day / Line starts to grow / Busy then another checkout), speed (Pause 1× 2× 5×),
camera link 5G / Wi-Fi (simulated), Start over. One look, one set of words, two uses.

## Part 4 — Web: floor-plan editor (web/src/pages/FloorEditor.tsx + web/src/components/editor/*)

A drag-and-drop editor that produces a `Space` (metres; origin top-left inside corner; y down).
- **Start**: from a template (any site via `api.siteSpace(id)`, saved as a copy) or blank (set width ×
  depth). `#/floors?edit=<id>` opens that plan (custom: edit in place; built-in: as a copy named
  "Copy of …").
- **Canvas**: SVG, pan (drag empty space / middle mouse / two-finger), zoom (wheel / pinch, buttons),
  0.5 m grid with snapping (toggle), metre ruler, live dimensions while drawing. Touch-friendly (iPad).
- **Tools** (toolbar with icons + words): Select · Wall · Door · Shelf · Counter · Table · Barrier ·
  Entrance area · Walkway · Queue area · Checkout · Self-checkout. Rect tools drag a rectangle; Wall
  draws segments (double-click/Enter ends); Door snaps onto the nearest wall segment (label Entry/Exit
  choosable); Checkout/Self-checkout click to place (customer stand point; numbered automatically
  "Checkout 1…"; all go into one service point "Checkouts").
- **Select**: click to select, drag to move, corner handles to resize rects, vertex handles for polygons,
  Delete key / button, duplicate, arrow keys nudge 0.1 m (0.5 m with Shift). Properties panel: label,
  kind, exact x/y/w/h in metres, door label Entry/Exit, checkout kind staffed/self.
- **Undo/redo** (Ctrl+Z / Ctrl+Shift+Z and buttons), at least 100 steps.
- **Check**: debounced `api.checkSpace` as you edit → a checklist ("✓ Walkway", "✗ Add a queue area …")
  and warnings; clicking a message selects the related item where possible.
- **Save**: name field; `api.saveSpace` (disabled while errors); then "Use this floor plan now"
  (`api.setSite`) and back to Live. Also Export JSON / Import JSON (file), with validation.
- Looks like the rest of the app (theme vars, Inter / IBM Plex Mono, 1 px borders, 6–8 px corners);
  fits 1180 × 820 without page scroll: toolbar left or top, canvas centre, properties + checklist right.
- Keep code split into small files under `web/src/components/editor/` (geometry helpers pure and unit-
  testable; no new npm dependencies). Styles in `web/src/components/editor/editor.css` imported by the
  page (do not edit `web/src/styles.css`).
