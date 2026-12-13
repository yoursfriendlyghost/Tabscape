# Tabscape updater (run by update.bat). Your settings live in %AppData%\Tabscape and are
# never touched.
param([string]$Zip)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
Set-Location $here
$Host.UI.RawUI.WindowTitle = 'Update Tabscape'

# 1. Which zip: the one dropped on update.bat, or the newest Tabscape*.zip in Downloads / here
if (-not $Zip) {
    $downloads = Join-Path $env:USERPROFILE 'Downloads'
    $Zip = Get-ChildItem -Path @($downloads, $here) -Filter 'Tabscape*.zip' -File -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1 -ExpandProperty FullName
}
if (-not $Zip -or -not (Test-Path $Zip)) {
    Write-Host "No update zip found. Drop the zip on update.bat, or put it in Downloads." -ForegroundColor Yellow
    exit 1
}
$zipItem = Get-Item $Zip
Write-Host ""
Write-Host "  Update from: $($zipItem.Name)  ($($zipItem.LastWriteTime))"
Write-Host "  Into:        $here"
Write-Host ""

# 2. Unpack to a temp folder (a zip with one top folder, like GitHub's, works too)
$tmp = Join-Path $env:TEMP ("Tabscape-update-" + [guid]::NewGuid().ToString('N'))
Expand-Archive -Path $Zip -DestinationPath $tmp -Force
$src = $tmp
$top = @(Get-ChildItem $tmp)
if ($top.Count -eq 1 -and $top[0].PSIsContainer -and -not (Test-Path (Join-Path $tmp 'Cargo.toml'))) { $src = $top[0].FullName }
$files = Get-ChildItem $src -Recurse -File | Where-Object { $_.FullName -notmatch '\\(target|dist|\.git)\\' }
if ($files.Count -eq 0) { Write-Host "The zip is empty." -ForegroundColor Yellow; exit 1 }

# Show what changes
$new = 0; $changed = 0; $same = 0
$plan = foreach ($f in $files) {
    $rel = $f.FullName.Substring($src.Length + 1)
    $dest = Join-Path $here $rel
    if (-not (Test-Path $dest)) { $new++; [pscustomobject]@{ Rel = $rel; Src = $f.FullName; Dest = $dest; Kind = 'new' } }
    elseif ((Get-FileHash $dest).Hash -ne (Get-FileHash $f.FullName).Hash) { $changed++; [pscustomobject]@{ Rel = $rel; Src = $f.FullName; Dest = $dest; Kind = 'changed' } }
    else { $same++ }
}
if (-not $plan) {
    Write-Host "  Nothing new: every file is already up to date." -ForegroundColor Green
    $ans = Read-Host "  Build anyway? (y/N)"
    if ($ans -notmatch '^[yY]') { Remove-Item $tmp -Recurse -Force; exit 0 }
} else {
    foreach ($p in $plan) { Write-Host ("    {0,-8} {1}" -f $p.Kind, $p.Rel) }
    Write-Host ""
    Write-Host "  $changed changed, $new new, $same unchanged"
    $ans = Read-Host "  Update now? (Y/n)"
    if ($ans -match '^[nN]') { Remove-Item $tmp -Recurse -Force; exit 0 }
}

# 3. Back up what gets replaced: backup\<date-time>\...
if ($plan) {
    $stamp = Get-Date -Format 'yyyy-MM-dd_HH-mm-ss'
    $backup = Join-Path $here "backup\$stamp"
    foreach ($p in $plan | Where-Object Kind -eq 'changed') {
        $b = Join-Path $backup $p.Rel
        New-Item -ItemType Directory -Force -Path (Split-Path $b) | Out-Null
        Copy-Item $p.Dest $b -Force
    }
    # 4. Copy the new files in
    foreach ($p in $plan) {
        New-Item -ItemType Directory -Force -Path (Split-Path $p.Dest) | Out-Null
        Copy-Item $p.Src $p.Dest -Force
    }
    if ($changed) { Write-Host "  Old files saved in backup\$stamp" }
}
Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue

# 5. Close Tabscape so its exe can be replaced
$running = Get-Process -Name 'Tabscape', 'Tabscape-small' -ErrorAction SilentlyContinue
$wasRunning = ($running | Select-Object -First 1 -ExpandProperty Path -ErrorAction SilentlyContinue)
if ($running) { Write-Host "  Closing Tabscape..."; $running | Stop-Process -Force; Start-Sleep -Milliseconds 700 }

# 6. Build
Write-Host ""
& cmd /c "`"$here\build.bat`" nopause"
if ($LASTEXITCODE -ne 0) {
    Write-Host ""
    Write-Host "  The build failed. Your old files are in the backup folder above." -ForegroundColor Red
    exit 1
}

# 7. Start the new one (the same exe that was running, or dist\Tabscape.exe)
$exe = if ($wasRunning -and (Test-Path $wasRunning)) { $wasRunning } else { Join-Path $here 'dist\Tabscape.exe' }
if ($wasRunning -and $wasRunning -notlike "$here\dist\*") {
    # it was running from somewhere else (e.g. copied out of dist): put the new build there too
    $built = if ($wasRunning -like '*-small.exe' -and (Test-Path "$here\dist\Tabscape-small.exe")) { "$here\dist\Tabscape-small.exe" } else { "$here\dist\Tabscape.exe" }
    Copy-Item $built $wasRunning -Force
}
Write-Host ""
Write-Host "  Updated. Starting $exe" -ForegroundColor Green
Start-Process $exe
Start-Sleep -Seconds 2
