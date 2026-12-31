# Dot-source it. Names of the matrix games running now. Processes are only listed by name: no handle on a game.
function Get-RunningGame([string]$Matrix = (Join-Path $PSScriptRoot '..\compliance.toml')) {
    $toml = Get-Content -Raw $Matrix
    $names = @([regex]::Matches($toml, '(?ms)^\s*detect\s*=\s*\[(.*?)\]') | ForEach-Object { [regex]::Matches($_.Groups[1].Value, '"([^"]+)"') } |
        ForEach-Object { $_.Groups[1].Value -replace '\.exe$', '' })
    if (-not $names) { throw "no detect = [...] names found in $Matrix" }
    $running = @(Get-Process -Name $names -ErrorAction SilentlyContinue)
    # Minecraft is detected by window: conservatively count any java/javaw process that has a main window.
    $running += @(Get-Process -Name java, javaw -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 })
    $running.ProcessName | Sort-Object -Unique
}
