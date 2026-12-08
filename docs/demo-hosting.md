# Hosting a live demo

The Flowline server runs on the host's laptop **only while a demo is on**. A Cloudflare named tunnel
gives it a fixed https address; an always-on static landing page shows whether the demo is live.

```
landing page (static, always on)  ->  https://live.<domain>  ->  Cloudflare tunnel  ->  laptop :8080
yourdomain.com                        (only while start-demo runs)                     server + web app
```

## One-time setup

1. Add your domain to a Cloudflare account (free plan) and switch its nameservers to Cloudflare.
2. `cloudflared` is installed (`winget install Cloudflare.cloudflared` if not).
3. Run `scripts\setup-tunnel.bat live.<domain>`: logs in, creates the tunnel `flowline`, points
   `live.<domain>` at it and writes `%USERPROFILE%\.cloudflared\flowline.yml`. The hostname is saved in
   `data\public-host.txt`.
4. Landing page: set `LIVE_HOST` in `site/index.html` and deploy the `site/` folder to Cloudflare Pages
   (Pages > Create > Upload assets) on the root domain.

## Every demo

- **Connect:** double-click `scripts\start-demo.bat`. It prints a fresh 4-digit **room code** and the
  join link, asks for an admin PIN (needed to change Settings), starts the server and the tunnel.
- **People join:** open the link or scan the manager's Invite QR, enter the room code and a name, and
  pick Manager (tablet) or Floor staff (phone).
- **Disconnect:** close the window. Pages show "Demo offline"; the landing page says so too.
- Without step 3, the script falls back to a temporary `trycloudflare.com` link printed in the window.

## What is and isn't kept

- Sessions, tasks and history live in the server's memory and end with the session.
- No database is needed for a demo. When one is added it is optional and switched on by a connection
  setting, the same way.
- Environment: `FLOWLINE_ROOM` (room code), `FLOWLINE_PUBLIC=1`, `FLOWLINE_ADMIN_PIN`, `PORT`.
