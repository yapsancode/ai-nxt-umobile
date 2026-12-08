@echo off
rem Start a public Flowline demo: server + Cloudflare tunnel. Close this window (or press Ctrl+C)
rem to stop; everyone's page then shows "Demo offline". Run scripts\setup-tunnel.bat once first.
setlocal
cd /d "%~dp0.."

if not exist "target\release\cloud.exe" (
  echo Building the server once, this takes a minute...
  cargo build --release -p cloud || exit /b 1
)
if not exist "web\dist\index.html" (
  echo Building the dashboard once...
  pushd web && call npm install && call npm run build && popd
)

set HOST=
if exist "data\public-host.txt" set /p HOST=<"data\public-host.txt"

rem a fresh 4-digit room code for every session
set /a FLOWLINE_ROOM=1000 + %RANDOM% %% 9000
set FLOWLINE_PUBLIC=1
set PORT=8080
if "%FLOWLINE_ADMIN_PIN%"=="" set /p FLOWLINE_ADMIN_PIN=Admin PIN for the Settings page (keep it to yourself): 

echo.
echo ==============================================
echo   Flowline demo is starting
echo   Room code:  %FLOWLINE_ROOM%
if not "%HOST%"=="" echo   Link:       https://%HOST%/?room=%FLOWLINE_ROOM%
echo   Stop:       close this window
echo ==============================================
echo.

start "Flowline server" /b target\release\cloud.exe
if "%HOST%"=="" (
  echo No fixed address set up; using a temporary trycloudflare.com link instead.
  cloudflared tunnel --url http://localhost:8080
) else (
  cloudflared tunnel --config "%USERPROFILE%\.cloudflared\flowline.yml" run flowline
)

rem tunnel ended: stop the server too
taskkill /im cloud.exe /f >nul 2>&1
endlocal
