# Lot 7 verification: `fa install` / collector task / `fa uninstall`. Run from an ELEVATED PowerShell:
#   powershell -File scripts\install-verify.ps1 <run-name>
# Build first: cargo build --release -p fa -p fa-collector -p fa-ui
# Writes measurements\collector\<run-name>\summary.txt (transcript): lines `PASS <check>` / `FAIL <check>: <reason>`,
# then `RESULT: ALL PASS` or `RESULT: n FAILED`. Uninstall always runs at the end. No handle is ever opened on a game process.
# Non-elevated children use `runas /trustlevel:0x20000`; when one cannot be started the check is SKIPPED (not a failure).
# ACLs are checked through SIDs (Get-Acl) so the result does not depend on the Windows language; icacls output is dumped too.
param(
    [Parameter(Mandatory = $true)][string]$Run
)
$ErrorActionPreference = 'Stop'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Write-Error 'Terminal non eleve : relancez dans un PowerShell ouvert en administrateur.'; exit 2 }
Set-Location (Split-Path $PSScriptRoot)
$repo = (Get-Location).Path
$fa = Join-Path $repo 'target\release\fa.exe'
$col = Join-Path $repo 'target\release\fa-collector.exe'
if (-not ((Test-Path $fa) -and (Test-Path $col))) { Write-Error 'Compilez d abord : cargo build --release -p fa -p fa-collector -p fa-ui'; exit 2 }
$dir = Join-Path $repo "measurements\collector\$Run"
New-Item -ItemType Directory -Force $dir | Out-Null
$task = 'FrameAutopsy Collector'
$inst = Join-Path $env:ProgramFiles 'FrameAutopsy'
$data = Join-Path $env:ProgramData 'FrameAutopsy'
$instExe = Join-Path $inst 'fa-collector.exe'
$script:fail = 0

function Check($name, $ok, $why = '') {
    if ($ok) { Write-Host "PASS $name" } else { $script:fail++; Write-Host "FAIL ${name}: $why" }
}
function Invoke-Sch { $ErrorActionPreference = 'Continue'; $o = & schtasks @args 2>$null; $script:rc = $LASTEXITCODE; $o }
function Invoke-Fa($a) {
    $o = Join-Path $dir "fa-$($a -join '-').log"
    $p = Start-Process $fa -ArgumentList $a -NoNewWindow -PassThru -Wait -RedirectStandardOutput $o -RedirectStandardError "$o.err"
    Get-Content $o, "$o.err" -ErrorAction SilentlyContinue | Out-Host
    $p.ExitCode
}
function Get-SidOf($ref) {
    try { $ref.Translate([Security.Principal.SecurityIdentifier]).Value } catch { [string]$ref }
}
function Get-Rules($p) {
    (Get-Acl $p).Access | ForEach-Object {
        [pscustomobject]@{ Sid = (Get-SidOf $_.IdentityReference); Rights = [long]$_.FileSystemRights
            Allow = ($_.AccessControlType -eq 'Allow'); Inh = [int]$_.InheritanceFlags }
    }
}
# Rights that let a non-admin group modify: WriteData/AppendData/DeleteChild, Delete, ChangePermissions, TakeOwnership, GenericAll/Write.
function Test-NoWrite($rules, $who) {
    -not ($rules | Where-Object { $who -contains $_.Sid -and $_.Allow -and ($_.Rights -band 0x500D0046) })
}
function Test-Grant($rules, $sid, $mask, $inherit) {
    [bool]($rules | Where-Object { $_.Sid -eq $sid -and $_.Allow -and (($_.Rights -band $mask) -eq $mask) -and (-not $inherit -or ($_.Inh -band 3) -eq 3) })
}
# Runs a script as a medium-integrity child; returns the content of $out once it matches $pattern, else $null.
function Invoke-Unelevated($body, $out, $pattern) {
    $ps1 = Join-Path $env:TEMP "fa-verify-$Run.ps1"
    Remove-Item $out -ErrorAction SilentlyContinue
    $body.Replace('@OUT@', $out) | Set-Content $ps1 -Encoding ascii
    try { Start-Process runas.exe -ArgumentList '/trustlevel:0x20000', "`"powershell -NoProfile -ExecutionPolicy Bypass -File $ps1`"" -WindowStyle Hidden } catch { return $null }
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 500
        $t = Get-Content $out -Raw -ErrorAction SilentlyContinue
        if ($t -and $t -match $pattern) { return $t }
    }
    $null
}
function Wait-Collector($want, $sec) {
    for ($i = 0; $i -lt $sec * 2; $i++) {
        if ((@(Get-Process fa-collector -ErrorAction SilentlyContinue).Count -gt 0) -eq $want) { return $true }
        Start-Sleep -Milliseconds 500
    }
    $false
}

Start-Transcript -Path (Join-Path $dir 'summary.txt') -Force | Out-Null
try {
    try {
        # 2. install
        Check 'install-exit-0' ((Invoke-Fa @('install')) -eq 0) 'fa install returned a non-zero exit code'

        # 3. scheduled task
        $x = $null
        try { $x = [xml]((Invoke-Sch /Query /TN $task /XML) -join "`n") } catch { }
        Check 'task-exists' ($null -ne $x -and $script:rc -eq 0) "schtasks /Query failed (rc=$script:rc)"
        if ($x) {
            $cmd = ([string]$x.Task.Actions.Exec.Command).Trim('"')
            Check 'task-runlevel-highest' ($x.Task.Principals.Principal.RunLevel -eq 'HighestAvailable') "RunLevel=$($x.Task.Principals.Principal.RunLevel)"
            Check 'task-logon-trigger' ($null -ne $x.Task.Triggers.LogonTrigger) 'no LogonTrigger'
            Check 'task-command-installed' ($cmd -ieq $instExe) "Command=$cmd expected=$instExe"
            Check 'task-command-outside-repo' (-not $cmd.StartsWith($repo, [StringComparison]::OrdinalIgnoreCase)) "Command=$cmd is under $repo"
        }

        # 4. files and ACLs
        Check 'installed-exe-exists' (Test-Path $instExe) "missing $instExe"
        Check 'data-dir-exists' (Test-Path $data) "missing $data"
        $ri = Get-Rules $inst
        $rd = Get-Rules $data
        $users = 'S-1-5-32-545', 'S-1-5-11', 'S-1-1-0'
        Check 'install-dir-users-no-write' (Test-NoWrite $ri $users) 'Users/Authenticated Users/Everyone have write rights on the install dir'
        Check 'data-dir-users-no-write' (Test-NoWrite $rd $users) 'Users/Authenticated Users/Everyone have write rights on the data dir'
        Check 'data-dir-system-full' (Test-Grant $rd 'S-1-5-18' 0x1F01FF $true) 'SYSTEM lacks (OI)(CI)(F)'
        Check 'data-dir-admins-full' (Test-Grant $rd 'S-1-5-32-544' 0x1F01FF $true) 'Administrators lack (OI)(CI)(F)'
        Check 'data-dir-users-rx' (Test-Grant $rd 'S-1-5-32-545' 0x1200A9 $false) 'Users lack (RX)'
        Write-Host '--- icacls ---'
        icacls $inst | Out-Host
        icacls $data | Out-Host

        # 5. replaced binary / data dir tampering from a non-elevated child
        $outA = Join-Path $env:TEMP "fa-verify-$Run.txt"
        $bodyA = @'
$r = @()
try { $f = [IO.File]::Open('@EXE@', 'Open', 'Write', 'ReadWrite'); $f.Close(); $r += 'exe=WRITTEN' } catch { $r += 'exe=DENIED' }
try { $p = '@DATA@\fa-verify-probe.tmp'; New-Item -ItemType File -Path $p -ErrorAction Stop | Out-Null; Remove-Item $p -ErrorAction SilentlyContinue; $r += 'data=WRITTEN' } catch { $r += 'data=DENIED' }
Set-Content '@OUT@' $r
'@
        $bodyA = $bodyA.Replace('@EXE@', $instExe).Replace('@DATA@', $data)
        $t = Invoke-Unelevated $bodyA $outA 'data='
        if ($null -eq $t) { Write-Host 'SKIP replaced-binary check (could not start a non-elevated child)' }
        else {
            Check 'replaced-binary-denied' ($t -match 'exe=DENIED') 'non-elevated child could open the installed exe for writing'
            Check 'data-dir-write-denied' ($t -match 'data=DENIED') 'non-elevated child could create a file in the data dir'
        }

        # 6. start the task, query status from a non-elevated child
        $null = Invoke-Sch /Run /TN $task
        Check 'task-run-ok' ($script:rc -eq 0) "schtasks /Run rc=$script:rc"
        Check 'collector-started' (Wait-Collector $true 20) 'no fa-collector process within 20 s'
        Start-Sleep -Seconds 2
        $outS = Join-Path $env:TEMP "fa-status-$Run.txt"
        $bodyS = @'
$o = (& '@FA@' collector status 2>&1 | Out-String)
Set-Content '@OUT@' ($o + 'EXIT=' + $LASTEXITCODE)
'@
        $t = Invoke-Unelevated $bodyS.Replace('@FA@', $fa) $outS 'EXIT='
        $label = 'collector-status'
        if ($null -eq $t) {
            $label = 'collector-status (elevated fallback)'
            $o = (& $fa collector status 2>&1 | Out-String)
            $t = $o + 'EXIT=' + $LASTEXITCODE
        }
        Write-Host $t
        Check $label (($t -match 'frames') -and ($t -match 'EXIT=0\s*$')) 'output lacks "frames" or exit code is not 0'

        # 7. single instance
        $null = Invoke-Sch /Run /TN $task
        Start-Sleep -Seconds 5
        $n = @(Get-Process fa-collector -ErrorAction SilentlyContinue).Count
        Check 'single-instance' ($n -eq 1) "$n fa-collector processes after a second run"
    }
    catch { $script:fail++; Write-Host "FAIL script-error: $($_.Exception.Message)" }
    finally {
        # 8. uninstall (always)
        try {
            Check 'uninstall-exit-0' ((Invoke-Fa @('uninstall')) -eq 0) 'fa uninstall returned a non-zero exit code'
            $null = Invoke-Sch /Query /TN $task
            Check 'uninstall-task-removed' ($script:rc -ne 0) 'scheduled task still exists'
            Check 'uninstall-install-dir-removed' (-not (Test-Path $inst)) "$inst still exists"
            Check 'uninstall-no-collector-process' (Wait-Collector $false 10) 'fa-collector still running'
            Check 'uninstall-data-dir-kept' (Test-Path $data) "$data was removed without --purge-data"
        }
        catch { $script:fail++; Write-Host "FAIL uninstall-error: $($_.Exception.Message)" }
    }
    if ($script:fail -eq 0) { Write-Host 'RESULT: ALL PASS' } else { Write-Host "RESULT: $script:fail FAILED" }
    Write-Host "Resume : $dir\summary.txt"
}
finally { Stop-Transcript | Out-Null }
if ($script:fail -ne 0) { exit 1 }
