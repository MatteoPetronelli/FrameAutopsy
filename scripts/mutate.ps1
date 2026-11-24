# One mutation: replace a literal text once, run the crate tests, always restore the file.
param(
    [Parameter(Mandatory)][string]$File,
    [Parameter(Mandatory)][string]$Find,
    [Parameter(Mandatory)][string]$Replace,
    [Parameter(Mandatory)][string]$Crate,
    [string]$Test
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

$path = (Resolve-Path $File).Path
$utf8 = New-Object System.Text.UTF8Encoding($false)
# ReadAllText/WriteAllText keep the line endings untouched (no normalization).
$orig = [IO.File]::ReadAllText($path, $utf8)

# Count literal (non-overlapping) occurrences.
$count = 0; $i = 0
while (($i = $orig.IndexOf($Find, $i, [StringComparison]::Ordinal)) -ge 0) { $count++; $i += $Find.Length }
if ($count -ne 1) { Write-Host "Find must match exactly once, found $count"; exit 2 }

$bak = Join-Path $env:TEMP ("fa-mutate-" + (Split-Path $path -Leaf) + ".bak")
[IO.File]::WriteAllText($bak, $orig, $utf8)

$filter = @(); if ($Test) { $filter = @($Test) }
$code = 1
try {
    $idx = $orig.IndexOf($Find, [StringComparison]::Ordinal)
    $mutant = $orig.Substring(0, $idx) + $Replace + $orig.Substring($idx + $Find.Length)
    [IO.File]::WriteAllText($path, $mutant, $utf8)
    cargo test -p $Crate --all-features @filter
    $code = $LASTEXITCODE
}
finally {
    [IO.File]::WriteAllText($path, $orig, $utf8)
    Remove-Item $bak -ErrorAction SilentlyContinue
}
Remove-Item (Join-Path $env:TEMP 'fa-lab-*.tmp') -ErrorAction SilentlyContinue

if ($code -ne 0) { Write-Host 'KILLED (the test failed on the mutant: good)'; exit 0 }
Write-Host 'SURVIVED (no test caught the mutant)'; exit 1
