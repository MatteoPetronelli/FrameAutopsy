# Lot 8 verification (tasks 5.3 and 6.3): incidents reach the store, and the probe duty cycle. ELEVATED PowerShell:
#   powershell -File scripts\store-verify.ps1 <run-name>
# Build first: cargo build --release -p fa -p fa-collector -p fa-ui. Close every game. A Lab window shows for about 40 s: leave it
# visible and do not touch anything. The collector stays installed; the in-game probes are turned off again at the end.
# Writes measurements\store\<run-name>\summary.txt.
param(
    [Parameter(Mandatory = $true)][string]$Run
)
$ErrorActionPreference = 'Stop'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Write-Error 'Terminal non eleve : relancez dans un PowerShell ouvert en administrateur.'; exit 2 }
Set-Location (Split-Path $PSScriptRoot)
$fa = (Resolve-Path 'target\release\fa.exe').Path
$dir = "measurements\store\$Run"
New-Item -ItemType Directory -Force $dir | Out-Null
$task = 'FrameAutopsy Collector'
$data = Join-Path $env:ProgramData 'FrameAutopsy'
$config = Join-Path $data 'config'
$log = Join-Path $data 'logs\collector.log'

function Restart-Collector {
    $ErrorActionPreference = 'Continue'
    & schtasks /End /TN $task 2>$null | Out-Null
    Start-Sleep -Seconds 2
    & schtasks /Run /TN $task 2>$null | Out-Null
    Start-Sleep -Seconds 5
}
function Fa { $ErrorActionPreference = 'Continue'; & $fa @args 2>&1 | ForEach-Object { "$_" } | Out-Host }

Start-Transcript -Path "$dir\summary.txt" -Force | Out-Null
try {
    Fa install
    Add-Content $config 'probes=on' -Encoding ascii
    Restart-Collector
    $from = @(Get-Content $log).Count
    Fa lab run lab\scenarios\frame-stall.toml --journal "$dir\journal.jsonl"
    Write-Host 'Attente du rapport des sondes (75 s)...'
    Start-Sleep -Seconds 75
    Write-Host '--- status ---'
    Fa collector status
    Write-Host '--- store ---'
    Fa collector store
    Write-Host '--- log ---'
    Get-Content $log | Select-Object -Skip $from | Out-Host
}
finally {
    if (Test-Path $config) {
        $keep = Get-Content $config | Where-Object { $_ -ne 'probes=on' }
        Set-Content $config $keep -Encoding ascii
        Restart-Collector
        Write-Host 'Sondes desactivees, collecteur relance.'
    }
    Stop-Transcript | Out-Null
}
