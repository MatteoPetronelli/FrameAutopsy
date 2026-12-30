# Start-up time and memory of `fa-ui` (budget: docs/architecture.md section 6). No admin. Opens and closes the window -Runs times.
#   powershell -File scripts\ui-timing.ps1 [-Exe target\release\fa-ui.exe] [-Data <folder that holds FrameAutopsy\store.db>]
param([string]$Exe = "target\release\fa-ui.exe", [string]$Data = $env:ProgramData, [int]$Runs = 7)
$ErrorActionPreference = "Stop"
# Never open a window while a game runs. Image names come from compliance.toml; processes are only listed by name.
$toml = Get-Content -Raw (Join-Path $PSScriptRoot '..\compliance.toml')
$games = @([regex]::Matches($toml, '(?ms)^\s*detect\s*=\s*\[(.*?)\]') | ForEach-Object { [regex]::Matches($_.Groups[1].Value, '"([^"]+)"') } |
  ForEach-Object { $_.Groups[1].Value -replace '\.exe$', '' })
if (-not $games) { Write-Host "Refusing to start: no detect = [...] names found in compliance.toml."; exit 1 }
$running = @(Get-Process -Name $games -ErrorAction SilentlyContinue)
# Minecraft is detected by window: conservatively refuse for any java/javaw process that has a main window.
$running += @(Get-Process -Name java, javaw -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 })
if ($running) { Write-Host "Refusing to open a window while a game runs: $(($running.ProcessName | Sort-Object -Unique) -join ', '). Close it and retry."; exit 1 }
$Exe = (Resolve-Path $Exe).Path
$first = @(); $ws = @(); $priv = @(); $gpu = ''
for ($i = 0; $i -lt $Runs; $i++) {
  $si = New-Object Diagnostics.ProcessStartInfo $Exe
  $si.UseShellExecute = $false; $si.RedirectStandardOutput = $true
  $si.EnvironmentVariables['ProgramData'] = $Data; $si.EnvironmentVariables['FA_UI_TIMING'] = '1'
  $t0 = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $p = [Diagnostics.Process]::Start($si)
  $line = $p.StandardOutput.ReadLine()
  $first += [long]$line - $t0
  Start-Sleep -Milliseconds 2500
  $p.Refresh(); $ws += [math]::Round($p.WorkingSet64 / 1MB, 1); $priv += [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
  $gpu = ($p.Modules | Where-Object { $_.ModuleName -match '^(nv|ig|intel|vulkan|d3d1|opengl)' } | ForEach-Object ModuleName | Sort-Object -Unique) -join ' '
  $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(3000)) { $p.Kill() }
}
"$Exe"
"first frame ms: $($first -join ' ') | median $(($first | Sort-Object)[[int][math]::Floor($Runs/2)])"
"working set MiB: $($ws -join ' ') | private MiB: $($priv -join ' ')"
"modules: $gpu"
