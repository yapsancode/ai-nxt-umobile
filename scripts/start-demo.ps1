# Start a public Flowline demo: server + free Cloudflare quick tunnel, and publish the tunnel link to
# https://tuandev.app/flowline/ (flowline/live.json on the gh-pages branch of the portfolio repo).
# Stop with Ctrl+C: the page is set back to "Demo offline". Closing the window also works; the page
# then notices the dead link on its own.
$ErrorActionPreference = 'Continue'
$repo = 'tuancookiez-hub/tuandev-portfolio'
$page = 'https://tuandev.app/flowline/'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

function Publish([string]$url) {
    $body = @{ url = $url; since = (Get-Date).ToUniversalTime().ToString('o') } | ConvertTo-Json -Compress
    $b64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($body))
    $sha = gh api "repos/$repo/contents/flowline/live.json?ref=gh-pages" --jq .sha 2>$null
    $state = if ($url) { 'online' } else { 'offline' }
    $a = @('api', '-X', 'PUT', "repos/$repo/contents/flowline/live.json",
        '-f', "message=Flowline demo $state", '-f', "content=$b64", '-f', 'branch=gh-pages')
    if ($LASTEXITCODE -eq 0 -and $sha) { $a += @('-f', "sha=$sha") }
    gh @a | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Warning "Could not update $page (is 'gh auth status' logged in?)" }
}

# Always build, so the demo never runs yesterday's server. Cargo is quick when nothing changed.
# With CARGO_TARGET_DIR set (the dev PC), cargo writes there, not to .\target.
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$exe = Join-Path $targetDir 'release\cloud.exe'
Write-Host 'Building the server...'
cargo build --release -p cloud
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $exe)) { throw 'The server did not build. Fix the build, then start again.' }
Write-Host 'Building the dashboard...'
Push-Location web
if (-not (Test-Path 'node_modules')) { npm install }
npm run build
$webOk = $LASTEXITCODE -eq 0
Pop-Location
if (-not $webOk -or -not (Test-Path 'web\dist\index.html')) { throw 'The dashboard did not build. Fix the build, then start again.' }

# Never tunnel to some other server that happens to be on the port.
if (Get-NetTCPConnection -LocalPort 8080 -State Listen -ErrorAction SilentlyContinue) {
    throw 'Port 8080 is already in use (another Flowline server?). Stop it, then start again.'
}

$room = Get-Random -Minimum 1000 -Maximum 10000
$env:FLOWLINE_ROOM = "$room"
$env:FLOWLINE_PUBLIC = '1'
$env:PORT = '8080'
if (-not $env:FLOWLINE_ADMIN_PIN) { $env:FLOWLINE_ADMIN_PIN = Read-Host 'Admin PIN for the Settings page (keep it to yourself)' }

$log = Join-Path $env:TEMP 'flowline-tunnel.log'
$server = $null
$tunnel = $null
function StopBoth { foreach ($p in @($tunnel, $server)) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force } } }

# Runs unattended: if the server or the tunnel stops, both are started again with the same room code
# and the new link is published to the page (a quick tunnel gets a new address each time).
try {
    while ($true) {
        Remove-Item $log -ErrorAction SilentlyContinue
        $server = Start-Process -FilePath $exe -NoNewWindow -PassThru
        $tunnel = Start-Process -FilePath 'cloudflared' -ArgumentList 'tunnel', '--url', 'http://localhost:8080', '--no-autoupdate' `
            -NoNewWindow -PassThru -RedirectStandardError $log

        Write-Host 'Waiting for the tunnel link...'
        $url = $null
        for ($i = 0; $i -lt 60 -and -not $url; $i++) {
            Start-Sleep 1
            $m = Select-String -Path $log -Pattern 'https://[a-z0-9-]+\.trycloudflare\.com' -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($m) { $url = $m.Matches[0].Value }
        }
        if ($url) {
            Publish $url
            Write-Host ''
            Write-Host '=============================================='
            Write-Host "  Flowline demo is live   ($(Get-Date -Format 'HH:mm'))"
            Write-Host "  Page:       $page   (updates in about a minute)"
            Write-Host "  Direct:     $url/?room=$room"
            Write-Host "  Room code:  $room"
            Write-Host '  Stop:       Ctrl+C'
            Write-Host '=============================================='
            while (-not $server.HasExited -and -not $tunnel.HasExited) { Start-Sleep 2 }
            Write-Warning "The server or the tunnel stopped at $(Get-Date -Format 'HH:mm:ss'). Starting again in 5 s (same room code)..."
        }
        else {
            Write-Warning "No tunnel link after 60 s (see $log). Trying again in 5 s..."
        }
        Publish ''
        StopBoth
        Start-Sleep 5
    }
}
finally {
    Write-Host 'Stopping the demo...'
    Publish ''
    StopBoth
}
