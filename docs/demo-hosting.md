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

- `cargo run -p cloud` creates `data/flowline.sqlite3` on the host by itself; no database service or
  Docker is needed. `FLOWLINE_DB=<file>` moves it and `FLOWLINE_DB=off` runs in memory only. If
  `FLOWLINE_DB` is set and cannot be used, the server refuses to start. If it is not set and the
  default file cannot be used, the server logs one warning and runs without the archive.
- The server archives incident events, zone counts (every 5 simulated seconds) and heat grids (every
  10). Counts and grids are deleted after 30 real days, checked at startup and while sampling. No
  video, images or individual tracks are stored. Writes go through a queue to a separate task; if
  the disk falls behind, samples are dropped and a warning is logged, the floor keeps running.
  `GET /api/archive` shows what the file holds.
- The local dashboard restores up to 500 recent events from earlier local runs at startup. Reset starts
  a fresh visible list without deleting the archive. Each hosted room (`FLOWLINE_ROOM`) starts its own
  timeline, so visitors cannot read another room's history. The active floor, unfinished tasks and
  sign-ins are not restored. The in-browser solo demo and Simulate comparisons never write to it.
- Tasks, sessions and the live floor itself live in memory and end with the session.
- Environment: `FLOWLINE_ROOM` (room code), `FLOWLINE_PUBLIC=1`, `FLOWLINE_ADMIN_PIN`, `PORT`.
