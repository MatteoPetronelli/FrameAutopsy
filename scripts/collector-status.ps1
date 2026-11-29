# Writes the collector status (shared memory + pipe) and the end of its log to measurements\collector\<Run>\status.txt.
# No admin needed. Usage: powershell -File scripts\collector-status.ps1 <Run>
param([Parameter(Mandatory = $true)][string]$Run)
$ErrorActionPreference = 'Continue'
$root = Split-Path $PSScriptRoot -Parent
$out = Join-Path $root "measurements\collector\$Run"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$file = Join-Path $out 'status.txt'
$fa = Join-Path $root 'target\release\fa.exe'
if (-not (Test-Path $fa)) { $fa = Join-Path $env:ProgramFiles 'FrameAutopsy\fa.exe' }
$lines = @("run: $Run", "time: $(Get-Date -Format s)")
$lines += (& $fa collector status 2>&1 | ForEach-Object { "$_" })
$lines += "--- log tail ---"
$log = Join-Path $env:ProgramData 'FrameAutopsy\logs\collector.log'
if (Test-Path $log) { $lines += (Get-Content $log -Tail 20) } else { $lines += "no log at $log" }
$lines | Out-File -Encoding utf8 $file
Write-Host "Resume : $file"
