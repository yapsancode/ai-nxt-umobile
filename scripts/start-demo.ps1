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

if (-not (Test-Path 'target\release\cloud.exe')) {
    Write-Host 'Building the server once...'; cargo build --release -p cloud
}
if (-not (Test-Path 'web\dist\index.html')) {
    Write-Host 'Building the dashboard once...'; Push-Location web; npm install; npm run build; Pop-Location
}

$room = Get-Random -Minimum 1000 -Maximum 10000
$env:FLOWLINE_ROOM = "$room"
$env:FLOWLINE_PUBLIC = '1'
$env:PORT = '8080'
if (-not $env:FLOWLINE_ADMIN_PIN) { $env:FLOWLINE_ADMIN_PIN = Read-Host 'Admin PIN for the Settings page (keep it to yourself)' }

$log = Join-Path $env:TEMP 'flowline-tunnel.log'
Remove-Item $log -ErrorAction SilentlyContinue
$server = Start-Process -FilePath 'target\release\cloud.exe' -NoNewWindow -PassThru
$tunnel = Start-Process -FilePath 'cloudflared' -ArgumentList 'tunnel', '--url', 'http://localhost:8080', '--no-autoupdate' `
    -NoNewWindow -PassThru -RedirectStandardError $log

try {
    Write-Host 'Waiting for the tunnel link...'
    $url = $null
    for ($i = 0; $i -lt 60 -and -not $url; $i++) {
        Start-Sleep 1
        $m = Select-String -Path $log -Pattern 'https://[a-z0-9-]+\.trycloudflare\.com' -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($m) { $url = $m.Matches[0].Value }
    }
    if (-not $url) { throw "No tunnel link after 60 s. See $log" }
    Publish $url

    Write-Host ''
    Write-Host '=============================================='
    Write-Host '  Flowline demo is live'
    Write-Host "  Page:       $page   (updates in about a minute)"
    Write-Host "  Direct:     $url/?room=$room"
    Write-Host "  Room code:  $room"
    Write-Host '  Stop:       Ctrl+C'
    Write-Host '=============================================='
    while (-not $server.HasExited -and -not $tunnel.HasExited) { Start-Sleep 2 }
    Write-Warning 'The server or the tunnel stopped.'
}
finally {
    Write-Host 'Stopping the demo...'
    Publish ''
    foreach ($p in @($tunnel, $server)) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force } }
}
