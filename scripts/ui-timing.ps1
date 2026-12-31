# Start-up time and memory of `fa-ui` (budget: docs/architecture.md section 6). No admin. Opens and closes the window -Runs times.
#   powershell -File scripts\ui-timing.ps1 [-Exe target\release\fa-ui.exe] [-Data <folder that holds FrameAutopsy\store.db>]
param([string]$Exe = "target\release\fa-ui.exe", [string]$Data = $env:ProgramData, [int]$Runs = 7)
$ErrorActionPreference = "Stop"
. "$PSScriptRoot\games.ps1"
$running = @(Get-RunningGame)
if ($running) { Write-Host "Refusing to open a window while a game runs: $($running -join ', '). Close it and retry."; exit 1 }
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
