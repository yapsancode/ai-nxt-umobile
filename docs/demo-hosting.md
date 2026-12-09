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

## Telegram notifications for floor staff

For the hackathon, open **Settings → Team AI connection → Configure team connection**, choose **Gemini 4 Hydrogen**, **Tencent HY4 Flash**, or **DeepSeek V4.1 Flash**, enter that provider’s API key, and click **Save for team**. Open the same live host on each device. The host saves the key and model IDs in its git-ignored `data/settings.json` (`FLOWLINE_DATA_DIR` overrides the directory). Keep this directory across restarts. The saved key is available in plaintext to anyone with access to that file. Managers in a PIN-protected room can see the selected model IDs and use the shared connection. Editing the connection requires the host PIN.

Each preset uses one model for supervisor recommendations and Telegram briefs. Choose the direct provider for its own key, or choose **OpenRouter** to switch between all three models with one OpenRouter key. The picker fills in the model ID expected by the key issuer. Changing to a different issuer requires its own key. **Custom configuration** also accepts separate model IDs. **Test saved Telegram model** checks the provider without dispatching a task. For this demo, set the single `TELEGRAM_CHAT_ID` to the staff group. Every approved dispatch posts once to that group, regardless of the manager’s AI provider.

Signed-in managers and local host users can open **Settings → My AI connection**, pick a provider, enter a model ID and personal API key, and select **Test and connect**. The test makes one short provider request. Recommendations and Telegram briefs requested from that tab use its model and quota. Disconnecting, reloading the page or leaving the room clears the key. The browser keeps it in memory and sends it through the Flowline host for each request. Personal keys are never written to host settings or incident history. Enter a key over HTTPS or localhost.

For OpenRouter or OpenAI, enter its supported base URL and model ID under **Custom configuration**. For another OpenAI-compatible Chat Completions service, configure its base URL on the host first. Models used for advice must produce text and follow JSON instructions. A personal connection overrides the shared model only for that tab.

On the shared server, **Send** creates a floor task and sends its details to the configured Telegram chat. Each message includes the site, simulated time, task number, approved action and queue forecast. When the queue observation is stale or missing, the message asks staff to check the floor. Staff use **Got it** and **Done** in the Flowline floor team view.

The selected model can highlight walkway spillover or checkout capacity. The server supplies the approved action and inserts the figures from the moment of dispatch. The message credits the model when its wording is used. With AI off for the selected connection, missing credentials, stale data, an invalid reply or a draft taking more than four seconds, the message reads **Queue brief · built-in**. The floor team can see and acknowledge the task while the briefing is being written.

To preview a staff message, set `TOKENHUB_API_KEY` in the host environment or the repo’s ignored `.env` and run `cargo test -p cloud live_tokenhub_staff_brief -- --ignored --nocapture`. This calls TokenHub with a simulated checkout and prints the briefing in the terminal.

1. Create the bot with BotFather. Tap **Start** in the bot’s private chat, or add it to the intended staff group and send `/start@your_bot_username` there.
2. Add these two entries to the git-ignored `.env` at the repository root. Use the numeric ID of the chosen chat, including the minus sign for a group. For a new bot, its pending start message contains the ID in `message.chat.id`. [Telegram getUpdates](https://core.telegram.org/bots/api#getupdates)

   ```dotenv
   TELEGRAM_BOT_TOKEN=
   TELEGRAM_CHAT_ID=
   ```

3. Restart the Rust server with `cargo run -p cloud`. If you use the public demo launcher with a previously built release, run `cargo build --release -p cloud` first. The server reads the credentials at startup. The browser-only solo demo keeps its tasks local.
4. Send a task from **Live** or **Simulate**. Under **Team**, *Sent to Telegram* means the Bot API accepted the message. *Telegram delivery unconfirmed* means staff should check their in-app task. The server makes one delivery attempt per dispatch. [Telegram sendMessage](https://core.telegram.org/bots/api#sendmessage)
