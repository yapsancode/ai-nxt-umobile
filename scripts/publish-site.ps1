# Publish the dashboard (solo-capable static build) to https://tuandev.app/flowline/.
# Copies web/dist into flowline/ on the portfolio's gh-pages branch (served now) and
# public/flowline/ on its main branch (kept by future portfolio builds). live.json is preserved.
$ErrorActionPreference = 'Stop'
$repo = 'https://github.com/tuancookiez-hub/tuandev-portfolio.git'
$root = Split-Path $PSScriptRoot -Parent
Set-Location (Join-Path $root 'web')
npm run build:engine
if ($LASTEXITCODE -ne 0) { throw 'engine build failed' }
npm run build
if ($LASTEXITCODE -ne 0) { throw 'web build failed' }
$dist = Join-Path $root 'web\dist'

$work = Join-Path $env:TEMP 'flowline-publish'
foreach ($b in @(@{ branch = 'gh-pages'; dir = 'flowline' }, @{ branch = 'main'; dir = 'public\flowline' })) {
    if (Test-Path $work) { Remove-Item $work -Recurse -Force }
    git clone --depth 1 --branch $b.branch $repo $work
    if ($LASTEXITCODE -ne 0) { throw "clone $($b.branch) failed" }
    $target = Join-Path $work $b.dir
    $keep = $null
    if (Test-Path (Join-Path $target 'live.json')) { $keep = Get-Content (Join-Path $target 'live.json') -Raw }
    if (Test-Path $target) { Remove-Item $target -Recurse -Force }
    New-Item -ItemType Directory -Force $target | Out-Null
    Copy-Item (Join-Path $dist '*') $target -Recurse -Force
    if ($keep) { Set-Content (Join-Path $target 'live.json') $keep -NoNewline }
    elseif ($b.branch -eq 'gh-pages') { Set-Content (Join-Path $target 'live.json') '{"url":null}' -NoNewline }
    Push-Location $work
    git add -A
    git commit -q -m "Flowline: publish dashboard build"
    if ($LASTEXITCODE -eq 0) { git push -q origin $b.branch }
    Pop-Location
}
Remove-Item $work -Recurse -Force
Write-Host 'Published. https://tuandev.app/flowline/ updates in about a minute.'
