# Flowline storyboard concept

Current: `flowline-storyboard-v2.png`. The first version, `flowline-storyboard.png`, is superseded and lives in `design/archive/` (its anime-style direction was dropped).

`flowline-storyboard.png` was generated with the built-in GPT image generation tool after reading `design/DESIGN-BRIEF.md`.

## Prompt used

Create ONE single landscape storyboard sheet image, a precise 3 columns by 2 rows grid of 6 equal panels, with thin hairline dividers and a small IBM Plex Mono-style label above each panel. Put the sheet title `FLOWLINE` at the top. Create a high-fidelity visual concept board for Flowline, a mall visitor-flow operations dashboard.

Use a 1990s anime science-fiction operator-screen style inspired by Patlabor and Ghost in the Shell 1995: cel-shaded low-poly 3D isometric mall-concourse scenes, hard ink outlines, two-tone shading, subtle grain and faint scanlines, slight chromatic offset on bright edges, restrained vignette, small faceless capsule people, and privacy-safe silhouettes. Use the Hermes Ultramarine UI palette: warm near-black `#141412`, flat cards, tight corners, 1px hairlines, light Inter-like headlines, IBM Plex Mono-like uppercase labels, ultramarine `#0000F2` and `#7FA2FF`, red only for alerts, light grey text, and restrained dithered dot texture.

Panel labels and content:

1. `CALM FLOOR`: live 3D isometric mall concourse, queue inside its zone, passage clear, side rail of zone cards, and floor labels `01 ENTRY`, `02 QUEUE`, `03 PASSAGE`.
2. `ALERT`: queue crosses the passage with a red hatched overlap; show `PASSAGE OBSTRUCTED 00:24`, `CONF 0.87`, and `FRAME AGE 0.4s`.
3. `WHAT-IF SIMULATOR`: four mini futures — `Do nothing`, `Open Checkout B`, `Split into 2 lines`, `Reroute` — with ultramarine wireframe ghosts, a `RECOMMENDED` badge on Open Checkout B, and `HY4 recommends`.
4. `STAFF PHONE`: phone UI with the task `Open Checkout B now` and an `Accept` button.
5. `INTERVENTION`: second lane open, passage clearing green, both queues visible, and timeline marker `12:07 Checkout B opened`.
6. `5G LINK`: edge device to network edge to cloud diagram with `5G slice 20 ms` versus `Crowded Wi-Fi 2.5 s`, and zones marked `FRESH` versus `UNCERTAIN`.

Keep the grid clean, text short and legible, preserve the six panel identities, avoid faces, logos, watermarks, glossy PBR, long paragraphs, collage chaos, and extra panels. Use red only in the alert panel and green only for the successful intervention/clearing state.

## v2 prompt used

Create ONE single landscape storyboard sheet titled `FLOWLINE / CHALLENGE 01 VISITOR FLOW`. Use a precise 4 columns by 2 rows grid of 8 equal panels, with thin hairline dividers and a small IBM Plex Mono-style uppercase label above each panel. The panels must appear in exactly this order:

1. `NORMAL FLOW`: a mall concourse at night with a clearly visible `POP-UP COUNTER NEAR THE ENTRANCE`; zones labeled exactly `01 ENTRY`, `02 QUEUE`, `03 PASSAGE`; queue stays inside its zone and the marked through-route is clear. Show three separate measures exactly: `ARRIVALS 12/min`, `WAITING 3`, `PASSING 18/min`.
2. `REVIEW, NOT ALERT`: a brief stationary group near the passage, outlined amber, with exact label `STATIONARY 0:08, REVIEW?`; no red.
3. `QUEUE CROSSES PASSAGE`: queue outline crosses the passage boundary, overlap area hatched red, with alert card exact text `ZONE CHECKOUT A, 12:05-12:06, ~7 WAITING, OVERLAP 20 s, FRAME 12:05:58, CONF 0.87` and short reason `QUEUE OUTLINE OVERLAPS THROUGH-ROUTE`.
4. `WHAT-IF (HY4)`: four mini futures labeled exactly `Do nothing`, `Open lane 2`, `Split line`, `Reroute`, rendered as ultramarine wireframe ghosts; `RECOMMENDED` badge on `Open lane 2`; caption `HY4 recommends, supervisor decides`.
5. `FLOOR TEAM`: phone screen with exact text `Open lane 2 now`, `Accept`, `Confirm on site`, and a camera icon.
6. `SECOND LANE OPEN`: arrivals split between two counters, passage clearing green; show both exact statuses `PASSAGE: CLEAR` and `ENTRANCE: OK`.
7. `BEFORE / AFTER + UNCERTAIN`: event history timeline with `12:07 lane 2 opened`; before `210 s` versus after `0 s`; one zone greyed `UNCERTAIN, last obs 32 s ago`; count `UNKNOWN`; footer `Kept: zone counts + timestamps only. No video.`
8. `EVALUATION + 5G`: metric tiles `COUNT ACCURACY vs hand labels 94%`, `MISSED ALERTS 0 / FALSE 1`, `OBSTRUCTION -> ALERT 6 s`, `DECISION TIME 41 s`, plus link strip `5G slice 20 ms vs crowded Wi-Fi 2.5 s (simulated)`.

Style for every panel: 1990s anime science-fiction operator screens inspired by Patlabor and Ghost in the Shell 1995; strongly cel-shaded with visible black ink outlines, flat two-tone shading, restrained film grain, scanlines, slight chromatic offset, vignette, small faceless capsule people, isometric 3/4 view. Hermes Ultramarine UI: warm near-black `#141412` panels, one loud ultramarine `#0000F2` / `#7FA2FF`, amber only for review, red only for the alert, green only for cleared, light Inter headlines, IBM Plex Mono labels, tight corners, flat panels, dithered dot texture. Keep text short and legible, preserve exact wording and panel order, avoid large faces, generic headings, logos, watermarks, glossy PBR, extra panels, and collage chaos.
