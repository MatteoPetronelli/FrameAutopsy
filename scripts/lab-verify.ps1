# Dev check of the Lab against the lot 5 capture (tasks 4.2 and 4.3): run from an ELEVATED terminal (ETW needs admin).
#   powershell -File scripts\lab-verify.ps1 <run-name> [scenario.toml] [-PresentMon]
# Writes everything into measurements\lab-runs\<run-name>\ (gitignored): ours.csv (capture), journal.jsonl (journal),
# capture.log (fa capture output), summary.txt (full transcript of this run, read it instead of the console),
# then compares them with `fa lab verify`. Use a new run name each time: an existing name is overwritten.
# With -PresentMon, PresentMon 2.6.0 records fa.exe at the same time (pm.csv) and the
# frametime parity of the lot 5 (`fa capture compare`, 0.1 ms) is replayed on the Lab loop.
param(
    [Parameter(Mandatory = $true)][string]$Run,
    [string]$Scenario = 'lab\scenarios\frame-stall.toml',
    [switch]$PresentMon
)
$ErrorActionPreference = 'Stop'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Write-Error 'Terminal non eleve : relancez dans un PowerShell ouvert en administrateur.'; exit 2 }
Set-Location (Split-Path $PSScriptRoot)
$root = (Get-Location).Path -replace '\\', '/'
$dir = "$root/measurements/lab-runs/$Run"
New-Item -ItemType Directory -Force $dir | Out-Null
$csv = "$dir/ours.csv"
$journal = "$dir/journal.jsonl"
$pmCsv = "$dir/pm.csv"
$capLog = "$dir/capture.log"
$capErr = "$dir/capture.err.log"
$summary = "$dir/summary.txt"
$pmExe = 'C:\Program Files\Intel\PresentMon\PresentMonConsoleApplication\PresentMon-2.6.0-x64.exe'
$fa = 'target\release\fa.exe'
# Native output only reaches the transcript through the pipeline, hence `| Out-Host` on every native call.
Start-Transcript -Path $summary -Force | Out-Null
try {
    if (-not (Test-Path $fa)) { Write-Error 'Compilez d abord : cargo build -p fa --release'; exit 2 }

    if ($PresentMon) {
        if (-not (Test-Path $pmExe)) { Write-Error 'PresentMon 2.6.0 introuvable'; exit 2 }
        $pm = Start-Process $pmExe -ArgumentList '--process_name', 'fa.exe', '--output_file', $pmCsv, '--timed', '32', '--terminate_after_timed', '--stop_existing_session' -NoNewWindow -PassThru
    }
    # The capture starts first and outlives the scenario (3 s baseline + scenario + margin).
    # Its console output goes to files (Start-Process bypasses the pipeline) and is replayed below.
    $cap = Start-Process $fa -ArgumentList 'capture', '--seconds', '45', '--frames-csv', $csv -NoNewWindow -PassThru -RedirectStandardOutput $capLog -RedirectStandardError $capErr
    Start-Sleep -Seconds 3
    & $fa lab run $Scenario --journal $journal | Out-Host
    if ($LASTEXITCODE -ne 0) { $code = $LASTEXITCODE; $cap.Kill(); exit $code }
    $cap.WaitForExit()
    Write-Host '--- fa capture ---'
    Get-Content $capLog, $capErr -ErrorAction SilentlyContinue | Out-Host
    & $fa lab verify $journal $csv | Out-Host
    $code = $LASTEXITCODE
    & $fa lab effect $journal $csv | Out-Host
    if ($PresentMon) {
        $pm.WaitForExit()
        & $fa capture compare $csv $pmCsv | Out-Host
    }
    Write-Host "Resume : $summary"
    exit $code
}
finally { Stop-Transcript | Out-Null }
