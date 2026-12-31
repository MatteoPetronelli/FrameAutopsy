# Fast inner-loop check (fmt, clippy, test on chosen crates). The full gate (scripts/gate.ps1) stays mandatory at the end of each group.
param(
    [Parameter(Mandatory)][string[]]$Crate,
    [string]$Test
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

function Step($name, [scriptblock]$cmd) {
    Write-Host "== $name"
    & $cmd
    if ($LASTEXITCODE -ne 0) { Write-Host "CHECK FAILED at: $name"; exit $LASTEXITCODE }
}

# -Crate fa,fa-win -> -p fa -p fa-win (`powershell -File` passes the list as one string)
$pkgs = $Crate -split ',' | ForEach-Object { '-p'; $_ }
$filter = @(); if ($Test) { $filter = @($Test) }

Step 'fmt'    { cargo fmt --all -- --check }
Step 'clippy' { cargo clippy @pkgs --all-targets --all-features -- -D warnings }
Step 'test'   { cargo test @pkgs --all-features @filter }
Write-Host 'CHECK OK'
