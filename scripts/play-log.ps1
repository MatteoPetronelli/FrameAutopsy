# Logs of a play session, no admin: start it before the game, stop it (Ctrl+C) after.
#   powershell -File scripts\play-log.ps1 [-Minutes 720]
# Writes measurements\play\<start>\: load.csv (each CPU, disk, affinity, frequency; every 5 s), programs.csv (the 12 busiest,
# % of one logical CPU; every 30 s), status.log (collector; every minute). System counters only: no handle on a game.
param([double]$Minutes = 720)
$ErrorActionPreference = 'Stop'
$dir = Join-Path (Split-Path $PSScriptRoot -Parent) "measurements\play\$(Get-Date -Format yyyyMMdd-HHmmss)"
$null = New-Item -ItemType Directory $dir
$fa = Join-Path $env:ProgramFiles 'FrameAutopsy\fa.exe'
if (-not (Test-Path $fa)) { Write-Host "The collector is not installed: $fa not found."; exit 1 }
function Add-Line($file, $text) { [IO.File]::AppendAllText("$dir\$file", "$text`n") }

$counters = @(0..11 | ForEach-Object { New-Object Diagnostics.PerformanceCounter('Processor', '% Processor Time', "$_") })
$counters += New-Object Diagnostics.PerformanceCounter('PhysicalDisk', 'Disk Read Bytes/sec', '_Total')
$counters += New-Object Diagnostics.PerformanceCounter('PhysicalDisk', 'Disk Write Bytes/sec', '_Total')
$counters += New-Object Diagnostics.PerformanceCounter('Processor Information', '% Processor Performance', '_Total')
$counters | ForEach-Object { $null = $_.NextValue() }
# OMEN AI limits background programs, this one included, to CPUs 0 to 3: affinity 15 instead of 4095.
$me = [Diagnostics.Process]::GetCurrentProcess()
$processes = New-Object Diagnostics.PerformanceCounterCategory('Process')
$old = $null
Add-Line 'load.csv' "time;$((0..11 | ForEach-Object { "cpu$_" }) -join ';');read_MB;write_MB;affinity;perf_pct"
Write-Host "Logging to $dir"

$end = (Get-Date).AddMinutes($Minutes)
for ($i = 0; (Get-Date) -lt $end; $i++) {
    if ($i % 12 -eq 0) {
        Add-Line 'status.log' "== $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')`n$((& $fa collector status) -join "`n")`nexit code $LASTEXITCODE"
    }
    Start-Sleep -Seconds 5
    $time = Get-Date -Format HH:mm:ss
    $v = @($counters | ForEach-Object { $_.NextValue() }); $me.Refresh()
    $row = @($v[0..11] | ForEach-Object { [int]$_ }) + @([int]($v[12] / 1e6), [int]($v[13] / 1e6), [int64]$me.ProcessorAffinity, [int]$v[14])
    Add-Line 'load.csv' "$time;$($row -join ';')"
    if ($i % 6 -ne 0) { continue }
    $new = @{}; $at = [Diagnostics.Stopwatch]::GetTimestamp()
    foreach ($x in $processes.ReadCategory()['% Processor Time'].Values) {
        $name = $x.InstanceName -replace '#\d+$'
        if ($name -notin '_total', 'idle') { $new[$name] += $x.RawValue }
    }
    if ($old) {
        $sec = ($at - $then) / [Diagnostics.Stopwatch]::Frequency
        $top = $new.Keys | Where-Object { $old.ContainsKey($_) } |
            ForEach-Object { [pscustomobject]@{ Name = $_; Pct = [int](($new[$_] - $old[$_]) / 1e5 / $sec) } } |
            Sort-Object Pct -Descending | Select-Object -First 12
        Add-Line 'programs.csv' "$time;$(($top | ForEach-Object { "$($_.Name)=$($_.Pct)" }) -join ';')"
    }
    $old = $new; $then = $at
}
