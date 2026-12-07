# FLOWLINE: design brief (mock storyboards)

Working name: **Flowline**. AI NXT 2026, Challenge 01: Intelligent Visitor Flow and Space Utilisation.
Product: a browser dashboard (Rust axum server on localhost) where a mall operations supervisor watches a live 3D scene of a concourse, gets an explained alert when the checkout queue blocks the through-passage, and **tests responses in a what-if simulator** before acting (open/close a checkout, split into 2 lines, express lane, reroute arrivals). Floor staff get the chosen action on their phones.

## Art direction v2 (7 Dec, replaces the anime direction below)

Professional operations software: the feel of an airport/mall operations centre, a building digital twin, Palantir / Linear / Stripe-dashboard polish. Calm, precise, trustworthy; built for a supervisor making real decisions.

- **Scene layout follows the organisers' sample** (`design/reference/challenge-scene.png`): an indoor shop interior as an isometric cutaway diorama (two walls removed, back wall with windows), shelving units and a display table in the middle, a checkout counter with stanchion queue barriers at the right, the **entry at the front-left corner**, and the **passage as a dashed strip along the front edge** from the entry. The queue spills out of its barriers into the passage. Zone labels sit outside the model with leader lines: 01 ENTRY, 02 QUEUE, 03 PASSAGE. A subtle dithered texture on walls and floor is welcome (it matches the Ultramarine dots).
- Scene rendering: an architectural **digital twin**: clean isometric 3D of the concourse in soft matte "clay" materials (light warm greys on dark, or white model on dark ground), subtle ambient occlusion and soft shadows, accurate floor plan proportions, thin precise lines. No cel shading, no ink outlines, no film grain, no scanlines, no anime.
- People: small neutral pins/dots with soft glow, density heat as a subtle gradient on the floor, never faces.
- Zones: crisp translucent floor overlays with thin borders and small labels (Entry, Queue: Checkout A, Passage).
- Alerts: restrained: a red border and hatch on the overlap area only; no pulsing glow.
- Simulation ghosts: translucent ultramarine outlines/paths, dashed.
- UI: Hermes Ultramarine palette kept (warm near-black, one ultramarine accent, red/amber/green only as status), Inter for UI and numbers (tabular figures), IBM Plex Mono only for small data labels and timestamps, 8 px grid, 1 px borders, generous spacing, real data-viz conventions (axes, units, legends).

## Art direction v1 (superseded): the scene

Reference: Hollowcore (github.com/kevintngo/hollowcore), a three.js browser game "seen from above and drawn like a 1990s anime science-fiction film" (think Patlabor, Ghost in the Shell 1995, Evangelion operator screens).

- Camera: top-down to 3/4 isometric over a mall concourse at night-shift quiet. Orthographic feel.
- Rendering: flat cel-shaded geometry, two-tone shading, hard ink outlines, no glossy PBR.
- Film treatment: subtle grain, faint scanlines, slight chromatic offset on bright edges, vignette. Restrained, never noisy.
- Space: low-poly concourse: entrance doors, Checkout A / B counters, shelving blocks, pillars, a marked through-passage as a dashed floor lane.
- People: small capsule figures or dots, not faces (privacy). Moving people leave short motion trails.
- Zones drawn on the floor as outlined polygons with mono labels: `01 ENTRY`, `02 QUEUE`, `03 PASSAGE`.
- Signals: when the queue outline crosses the passage, the overlap area pulses in signal red with hatching; a timer counts overlap seconds.
- Simulation "ghosts": predicted futures render as translucent ultramarine wireframe figures and outlines over the live scene.
- Operator-radio feel: the alert and recommendation read like terse operator comms ("PASSAGE OBSTRUCTED 00:24 / CHECKOUT A / CONF 0.87 / FRAME AGE 0.4s").

## Theme: Hermes Ultramarine

Palette (from the Hermes Ultramarine desktop theme):

| Token | Dark (primary) | Light |
|---|---|---|
| ground | #141412 | #F4F4EF |
| card | #1B1B19 | #FBFBF8 |
| muted | #232321 | #EAEAE4 |
| border | #2F2F2C | #DCDCD5 |
| text | #F3F3EE | #141412 |
| text secondary | #A6A69E | #5E5E57 |
| brand ultramarine (fills, ghosts) | #0000F2 | #0000F2 |
| link / bright ultramarine (strokes on dark) | #7FA2FF | #0000F2 |
| attention (sparingly: live markers) | #EDFF45 | |
| alert red | #FF6B5E | #C8322F |
| ok green | #7ED79B | |

- Type: light **Inter** 300 for big headlines, **Mona Sans** (fallback Inter) for body/controls, **IBM Plex Mono** for labels, numbers, timestamps, zone tags. Uppercase mono micro-labels with letter-spacing.
- Shape: tight corners (3/5/6/8 px), flat panels, 1px hairlines, no drop shadows beyond a faint one on floating panels.
- Texture: dithered / halftone dot fields in ultramarine (as in the Hermes "wing"), used for backgrounds of the hero and empty states only.
- One loud colour: ultramarine. Everything else is warm greys. Red only for real alerts.

## Storyboard frames (each a full-screen UI mock, 1440x900 desktop unless noted)

1. **Calm floor**: live 3D concourse, queue inside its zone, passage clear. Right rail: zone cards (Entry 6/min, Queue 3 waiting est. 40s, Passage clear), queue-length sparkline, 5G link status (latency 18 ms, frame age 0.4 s, all zones fresh). Top bar: site "Mid Valley Concourse L1", clock, live dot.
2. **Rising queue**: arrivals 12/min, queue outline growing toward the passage, forecast line on the trend chart shows predicted crossing in ~90 s, an amber "watch" chip.
3. **Alert**: queue crosses passage; overlap hatched red; alert panel slides in: zone, reason, overlap timer 00:24, confidence 0.87, frame age 0.4 s, "Simulate responses" primary button.
4. **What-if simulator**: scene splits into 4 mini-viewports (or a grid of scenario cards), each showing ghost futures 10 min ahead: Do nothing / Open Checkout B / Split into 2 lines / Reroute via signage. Each card: avg wait, peak queue, passage blocked seconds, staff needed; a recommended badge on the best one with a one-line reason. Time scrubber 0-15 min.
5. **Compare and decide**: two scenarios side by side with KPI deltas (wait -58%, passage blocked 0 s vs 210 s, +1 staff) and a trap callout ("Split lines clears checkout but pushes queue toward the entrance"). "Dispatch: Open Checkout B" button.
6. **Floor staff phone** (390x844): incoming task card "Open Checkout B now", zone mini-map, ETA, Accept / Can't, a "confirm with photo" action.
7. **Intervention live**: second lane open in the 3D scene, both queues visible, passage clearing (green), event marker on the timeline "12:07 Checkout B opened by Aina".
8. **Before / after review**: event history timeline, before vs after metrics (passage overlap, wait, throughput), sparkline comparison, export to report. Also shows a degraded-data state: one zone greyed "UNCERTAIN / last observation 32 s ago", missing count shown as "unknown".
9. **5G link panel** (overlay): edge to network-edge to cloud diagram, latency slider "5G 20 ms vs congested Wi-Fi 2.5 s", and what happens to freshness and alert timing. Label: "Simulated link".
10. **Title / pitch cover**: Flowline wordmark in light Inter over the dithered ultramarine field and a quiet isometric render of the concourse.

## Delivery for the mocks

- `design/storyboard/index.html`: one self-contained page presenting all frames in order (scroll or arrow keys), frame number and title in mono above each, short caption of what the user sees and does.
- Each frame is real HTML/CSS (not images), with the 3D concourse drawn either with three.js from a CDN (importmap) or with SVG isometric drawing; the film treatment as CSS overlays.
- Also `design/storyboard/frames/NN-name.html` per frame is welcome but optional.
- No external images; everything drawn in code. Fonts from Google Fonts with system fallbacks.
