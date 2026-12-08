@echo off
rem One-time setup: give this laptop a fixed public address through a Cloudflare named tunnel.
rem Usage: scripts\setup-tunnel.bat live.yourdomain.com
rem Needs: the domain added to your Cloudflare account (free plan is fine) and cloudflared installed
rem (winget install Cloudflare.cloudflared).
setlocal
if "%~1"=="" (
  echo Usage: scripts\setup-tunnel.bat live.yourdomain.com
  exit /b 1
)
set HOST=%~1

echo [1/4] Log in to Cloudflare in the browser window that opens, and pick your domain.
cloudflared tunnel login || exit /b 1

echo [2/4] Creating the tunnel "flowline" (skipped if it exists).
cloudflared tunnel info flowline >nul 2>&1 || cloudflared tunnel create flowline || exit /b 1

echo [3/4] Pointing %HOST% at the tunnel.
cloudflared tunnel route dns flowline %HOST% || exit /b 1

echo [4/4] Writing %USERPROFILE%\.cloudflared\flowline.yml
(
  echo tunnel: flowline
  echo ingress:
  echo   - hostname: %HOST%
  echo     service: http://localhost:8080
  echo   - service: http_status:404
) > "%USERPROFILE%\.cloudflared\flowline.yml"
echo %HOST%> "%~dp0..\data\public-host.txt"

echo.
echo Done. Start a demo any time with: scripts\start-demo.bat
endlocal
