# Hosting a live demo

The Flowline server runs on the host's laptop **only while a demo is on**, reached through a free
Cloudflare quick tunnel (random `*.trycloudflare.com` link, no account, DNS stays at Porkbun). The
always-on page **https://tuandev.app/flowline/** (GitHub Pages, repo `tuancookiez-hub/tuandev-portfolio`)
shows whether a demo is live and links to it.

```
tuandev.app/flowline/ (always on)  --reads-->  flowline/live.json {url}  --Join-->  https://xyz.trycloudflare.com  ->  laptop :8080
```

## Every demo

- **Connect:** double-click `scripts\start-demo.bat`. It asks for an admin PIN (needed to change
  Settings), starts the server and the tunnel, waits for the tunnel link and writes it to
  `flowline/live.json` on the portfolio's `gh-pages` branch (one commit; Pages updates in ~1 min). It
  prints a fresh 4-digit **room code**.
- **People join:** open tuandev.app/flowline, press Join (or scan the manager's Invite QR), enter the
  room code and a name, pick Manager (tablet) or Floor staff (phone).
- **Disconnect:** Ctrl+C. The script writes `{url: null}` and the page shows "Demo offline". If the
  window is just closed, the page still shows offline because the old link stops answering.

## Where the page lives

- tuandev.app/flowline/ is the full dashboard (the `web/dist` build). With no server it runs **solo**:
  the simulator runs in the visitor's browser (WebAssembly). When `live.json` points at a running
  session it shows "Live session running · Join"; joining opens the tunnel link (shared floor).
- Publish a new build with `scripts\publish-site.ps1`: copies `web/dist` to `flowline/` on the
  portfolio's `gh-pages` branch (live) and `public/flowline/` on its `main` branch (kept by portfolio
  rebuilds), preserving `live.json`.
- Needs `gh` logged in (`gh auth status`) and `cloudflared` installed.

## What is and isn't kept

- `cargo run -p cloud` automatically creates `data/flowline.sqlite3` on the host. No database service or Docker needed. `FLOWLINE_DB` overrides the file path; `FLOWLINE_DB=off` runs in memory. A configured but unwritable database fails startup rather than silently losing history.
- The live UI sends controls and staff actions to the Rust API. The engine advances the shared floor; `/api/stream` sends live frames directly to the UI. The API archives incident events, zone observations (5 simulation seconds) and heat grids (10 simulation seconds). Counts and grids expire after 30 real days, checked at startup and on sampling. No video, images or individual tracks go into SQLite.
- The local dashboard restores up to 500 recent events from local runs at startup. Reset starts a fresh visible timeline without deleting the archive. Each hosted room starts a separate timeline so visitors cannot read another room's history. The active floor, unfinished tasks and logins are not restored. The browser-only solo demo and hypothetical Simulate comparisons do not write to the host database.
- Environment: `FLOWLINE_ROOM` (room code), `FLOWLINE_PUBLIC=1`, `FLOWLINE_ADMIN_PIN`, `PORT`.
