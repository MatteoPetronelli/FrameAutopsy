# Task 1.0 measurement spike: overhead budget of the future collector (< 1 % of one logical CPU on average,
# < 50 MB private working set). Run from an ELEVATED terminal (ETW needs admin):
#   powershell -File scripts\collector-overhead.ps1 <run-name> [-Minutes 5]
# NOTE: this measures `fa capture` as the proxy of the future collector (same ETW session and pipeline), not the
# collector itself. Only our own child process is sampled; no handle is ever opened on a game process.
# Writes measurements\collector\<run-name>\ (gitignored): samples.csv (t_s,cpu_pct_of_one_logical_cpu,private_mb),
# capture.log / capture.err.log (fa capture output), summary.txt (transcript, read it instead of the console).
# `fa capture` refuses to run during a game (exit code 3): that code is reported as is.
param(
    [Parameter(Mandatory = $true)][string]$Run,
    [int]$Minutes = 5
)
$ErrorActionPreference = 'Stop'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Write-Error 'Terminal non eleve : relancez dans un PowerShell ouvert en administrateur.'; exit 2 }
Set-Location (Split-Path $PSScriptRoot)
$root = (Get-Location).Path -replace '\\', '/'
$dir = "$root/measurements/collector/$Run"
$fa = 'target\release\fa.exe'
if (-not (Test-Path $fa)) { Write-Error 'Compilez d abord : cargo build --release -p fa'; exit 2 }
New-Item -ItemType Directory -Force $dir | Out-Null
$samples = "$dir/samples.csv"
$capLog = "$dir/capture.log"
$capErr = "$dir/capture.err.log"
$summary = "$dir/summary.txt"
Start-Transcript -Path $summary -Force | Out-Null
try {
    $cap = Start-Process (Resolve-Path $fa).Path -ArgumentList 'capture', '--seconds', ($Minutes * 60) -NoNewWindow -PassThru -RedirectStandardOutput $capLog -RedirectStandardError $capErr
    $null = $cap.Handle # cache the handle so ExitCode stays readable after exit
    'offset_s,cpu_pct_of_one_logical_cpu,private_mb' | Set-Content $samples -Encoding ascii
    $cpu = New-Object System.Collections.Generic.List[double]
    $mem = New-Object System.Collections.Generic.List[double]
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $prevT = 0.0
    $prevCpu = 0.0
    $first = $true
    while (-not $cap.HasExited) {
        Start-Sleep -Seconds 1
        $p = Get-Process -Id $cap.Id -ErrorAction SilentlyContinue
        if (-not $p) { break }
        $t = $sw.Elapsed.TotalSeconds
        $c = $p.TotalProcessorTime.TotalSeconds
        $m = $p.PrivateMemorySize64 / 1MB
        if (-not $first -and $t -gt $prevT) {
            $pct = ($c - $prevCpu) / ($t - $prevT) * 100
            $cpu.Add($pct)
            $mem.Add($m)
            ('{0:F1},{1:F3},{2:F1}' -f $t, $pct, $m) | Add-Content $samples -Encoding ascii
        }
        $first = $false
        $prevT = $t
        $prevCpu = $c
    }
    $cap.WaitForExit()
    Write-Host '--- fa capture ---'
    Get-Content $capLog, $capErr -ErrorAction SilentlyContinue | Out-Host
    if ($cap.ExitCode -ne 0) { Write-Host "fa capture exit code : $($cap.ExitCode) (3 = a game is running)"; Write-Host "Resume : $summary"; exit $cap.ExitCode }
    if ($cpu.Count -eq 0) { Write-Host 'no sample collected'; Write-Host "Resume : $summary"; exit 1 }
    $sorted = $cpu | Sort-Object
    $p99 = $sorted[[math]::Min($sorted.Count - 1, [int][math]::Ceiling(0.99 * $sorted.Count) - 1)]
    $meanCpu = ($cpu | Measure-Object -Average).Average
    $maxCpu = ($cpu | Measure-Object -Maximum).Maximum
    $meanMem = ($mem | Measure-Object -Average).Average
    $peakMem = ($mem | Measure-Object -Maximum).Maximum
    Write-Host ('samples          : {0}' -f $cpu.Count)
    Write-Host ('cpu mean / p99 / max (% of one logical CPU) : {0:F3} / {1:F3} / {2:F3}' -f $meanCpu, $p99, $maxCpu)
    Write-Host ('private MB mean / peak : {0:F1} / {1:F1}' -f $meanMem, $peakMem)
    Write-Host ('budget cpu < 1 % : {0} (mean)' -f $(if ($meanCpu -lt 1) { 'OK' } else { 'FAIL' }))
    Write-Host ('budget memory < 50 MB : {0} (peak)' -f $(if ($peakMem -lt 50) { 'OK' } else { 'FAIL' }))
    Write-Host "Resume : $summary"
}
finally { Stop-Transcript | Out-Null }
