# Install, reinstall and uninstall the collector (lot 7)

All three commands need an **elevated PowerShell** (right-click, Run as administrator). Build first:

```powershell
cargo build --release -p fa -p fa-collector
```

| Action | Command | What it does |
|---|---|---|
| Install / reinstall | `target\release\fa.exe install` | Stops the running collector, copies `fa-collector.exe` and `fa.exe` to `%ProgramFiles%\FrameAutopsy`, hardens `%ProgramData%\FrameAutopsy` (owner Administrators; SYSTEM and Administrators full; Users read and execute), writes your SID in its `config`, registers the task **FrameAutopsy Collector** (at your logon, highest privileges, action = the Program Files copy only) and starts it. |
| Status (no admin) | `target\release\fa.exe collector status` | Reads the shared memory read-only and asks `GetStatus` over the pipe. |
| Uninstall | `target\release\fa.exe uninstall` | Ends and deletes the task, deletes `%ProgramFiles%\FrameAutopsy`. Data (logs, config) stays. |
| Uninstall and wipe data | `target\release\fa.exe uninstall --purge-data` | Same, plus deletes `%ProgramData%\FrameAutopsy`. |

- Windows locks running executables: after a rebuild, run `fa install` again so the scheduled task runs the new copy
  (the task never points at `target\`).
- Logs: `%ProgramData%\FrameAutopsy\logs\collector.log` (rotated at 1 MiB, one `.1` backup).
- The collector does not refuse to run during a game: the compliance matrix decides. If a running game forbids a
  baseline observer (O1, O2, O4, O5), observation stops until it exits.
- Checks by script: `powershell -File scripts\install-verify.ps1 <run>` (elevated) installs, checks the task, ACLs, the
  replaced-binary scenario, single instance and uninstall, and writes `measurements\collector\<run>\summary.txt`.
