# Design

## Context

Lot 5 provides the ETW capture (`etw-capture`) and the hot-path ring; lots 0 to 4 provide the matrix, `TargetProcess`,
`read_baseline` (`crates/fa-probe/src/store.rs`) and `Matrix::with_override` (`crates/fa-core/src/matrix.rs`, 16 KiB
cap). This lot adds the process and privilege structure of `docs/architecture.md` sections 3, 6 and 7. Target machine:
Windows 11 build 26300, i5-11400H. See `proposal.md` for motivation and compliance effect.

## Goals / Non-Goals

**Goals:**
- A boundary a medium-integrity process cannot use to run code or act as admin.
- Torn-read-free live data from collector to UI, provable under Miri and across processes.
- Overhead under budget during real play, measured by the user.

**Non-Goals:**
- No action, governor, journal or watchdog. The command schema is fixed now, but only `GetStatus` and `EmergencyStop`
  have an effect; the other commands are schema-valid and answered "not available" (no id can exist yet), so the
  forged-id path is testable. (Claude's call.)
- No process handle of any kind: `open_target` does not exist (lot 12) and this lot does not need it. The watchdog
  (abandoned-mutex detection, `docs/decisions.md` section 2) belongs to lot 12, the governor lot, per the roadmap; this
  lot only creates the collector's named mutex.
- No large pages: rejected by the user (2026-11-22, catalog WIN-09); 4 KiB pages everywhere.
- No dashboard (lot 9), no store (lot 8): the UI side of the shared memory is a test reader here.

## Decisions

**D-1 Threat model first.** Group 1 runs the `threat-modeling` skill on the command channel and the trust boundary
(pipe, shared memory, install location, user-writable inputs), starting from the table in `docs/architecture.md`
section 3. The model is shown to the user and approved before any code; it is then recorded as a section of this file.

**D-2 Install (`fa install`, elevated).** Copy binaries to `%ProgramFiles%\FrameAutopsy` (inherits the admin-only write
ACL), create `%ProgramData%\FrameAutopsy` with an explicit ACL: SYSTEM and Administrators full control, Users read and
execute. Register the task "FrameAutopsy Collector" with `schtasks.exe /Create /XML`: trigger at logon, run level
highest, current user, action pointing only at the Program Files copy. `fa install` writes the XML itself, with no
user-supplied path in it. `fa uninstall` stops and removes the task and the binaries; collector data is removed only on
request. Gotcha: Windows locks running executables, so stop the collector before reinstalling, and a rebuild reaches the
collector only after `fa install` again. Installing from `target\` is allowed (it copies); the task never points there.

**D-3 Single instance.** Named mutex `Global\FrameAutopsy.Collector`; a second instance exits at once. The lot 12
watchdog will wait on it.

**D-4 Shared memory (WIN-04).** `CreateFileMappingW` on a named mapping, size fixed at creation, SDDL
`D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)` (full for SYSTEM and Administrators, read for the interactive user), applied
through `ConvertStringSecurityDescriptorToSecurityDescriptorW`. Layout: header (magic, version, size) then fixed slots
(frametime ring, latest probe values, status including self-measured overhead), each slot under a seqlock. The UI side
maps `FILE_MAP_READ`. The collector writes only; it never reads the region back, so a tampered header cannot steer it.
The exact SDDL strings are confirmed by the threat model (task 1.2).

**D-5 SYNC-02 seqlock (`fa-sync`).** Reference: none. We know of no crate offering a seqlock over a fixed-layout,
cross-process mapping with atomic-only access (existing seqlock crates hand out references and assume one address
space); the catalog row says so, and the catalog line is completed before code. Protocol: writer makes the sequence odd,
Release fence, payload as relaxed atomic 64-bit stores, sequence even with Release. Reader: sequence (Acquire), payload
with relaxed atomic loads, Acquire fence, sequence again, retry when changed or odd. No `volatile` (concurrent
non-atomic access is a data race, which Miri reports) and no `&T` or `&[u8]` into the region: only raw pointers cast to
`AtomicU64`. Verification: Miri on two threads in-process (`cargo +nightly miri test -p fa-sync`; Miri is a lot 5
prerequisite), then a cross-process test with a checksum payload for 10 s with zero torn snapshots, retry rate
recorded. Mutation check: weaken each ordering and each fence in turn and verify a test or Miri fails. Each memory
ordering gets its own French explanation checkpoint. Runtime fallback: none needed (atomics are universal on x86-64);
the catalog says so.

**D-6 Command channel (WIN-04 pipes).** Named pipe with SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)`, remote clients
rejected (`PIPE_REJECT_REMOTE_CLIENTS`), first-instance flag against pipe squatting. Frame: 4-byte length then
MessagePack. The length is checked before any read of the body: above 64 KiB the connection is closed unparsed. The
schema is a Rust enum (`GetStatus`, `ApplyProposal{id}`, `RejectProposal{id}`, `SetAutonomy{rule_id, game_id, mode}`,
`StartExperiment{rule_id, game_id}`, `StopExperiment{id}`, `EmergencyStop`) with `deny_unknown_fields`. Ids are opaque,
collector-issued, looked up in a collector-side table; `rule_id` and `game_id` are checked against the embedded rules
and matrix. No field can carry a PID, path or raw argument. Every rejection is logged to
`%ProgramData%\FrameAutopsy\logs\` (size-bounded). Parser and whitelist live in `fa-core` (safe); only the pipe
plumbing is in `fa-win`. Property test: arbitrary bytes never panic and never produce a command with an unissued id.

**D-7 Untrusted user-writable inputs.** Baseline (`%LOCALAPPDATA%\FrameAutopsy\health\baseline.json`, written by
non-elevated `fa check`, so user-writable): `fa_probe::store::read_baseline` only (size cap, `deny_unknown_fields`,
schema version). Overrides: `%LOCALAPPDATA%\FrameAutopsy\overrides.toml` (path is Claude's call, to confirm) through
`Matrix::with_override` (16 KiB cap, may only set `forbidden`; an invalid override is ignored as a whole and logged).
Preferences and any other file read from a user-writable path follow the same rule: validate, size cap, strict schema.
A source test checks the collector reads no `%LOCALAPPDATA%` file by another route.

**D-8 Overhead.** The collector samples its own CPU time and private working set once per second (own process through the
pseudo-handle, so no `OpenProcess`) and publishes the 30-minute average in the status block. Budget: under 1 % of one
logical CPU and under 50 MB private working set, `(calibrate)`. The 30-minute measurement is made by the user during
play; any recalibrated value is logged in `docs/decisions.md` section 5.

**D-9 First anti-cheat test.** Protocol `docs/compliance.md` section 6. The user plays at least 3 unranked matches per
matrix game with the collector in observe-only mode, from a known commit. Claude never runs, triggers or simulates it.
Claude records the user's result in `docs/compliance.md` and edits `compliance.toml` only on the user's word; a warning,
kick, error or notice means `forbidden` for that game. Until then the baseline cells stay `unverified`.

## Risks / Trade-offs

- [Binary replacement gives silent admin at logon] -> Program Files location, task XML written by `fa install`, test that
  a non-elevated write is denied.
- [Wrong SDDL grants too much] -> tests read the DACL back and compare it to the expected entries; the threat model
  reviews them.
- [Seqlock ordering bug passes tests by luck, x86 being strongly ordered] -> Miri and per-ordering mutation checks.
- [Pipe client abuse (slow or endless connections)] -> one message at a time, read timeout, connection cap; the collector
  keeps observing if the pipe thread dies.
- [Overhead over budget] -> the budget is `(calibrate)`; measured by the user, changes logged.
- [Anti-cheat flags the collector] -> the user stops the rollout; the baseline cells become `forbidden` for that game.
- [Lot 5 API not final] -> the collector uses the capture through its public surface; names are confirmed when the lot 5
  change is validated.

## Threat model (task 1.1, STRIDE; approved by the user in writing 2026-11-24, task 1.2)

Scope: the elevated `fa-collector`, its command pipe, its shared memory, its install location and the user-writable
files it reads. Starting point: `docs/architecture.md` section 3. Out of scope for lot 7: actions on other processes
(lot 12), symbols and network (lot 11), the UI (lot 9).

### Assets
| Id | Asset | Why it matters |
|---|---|---|
| A1 | The collector's elevated token and code | Whoever controls it runs as administrator at every logon |
| A2 | The shared memory contents (frametimes, probe values, status) | Read by the UI; must not be forged or torn |
| A3 | `%ProgramData%\FrameAutopsy` (logs, later store and journal) | Later lots use it to steer actions and undo them |
| A4 | The user's game safety | The product must never touch a game or an anti-cheat |
| A5 | Observation availability | A dead collector means a blind product (not a safety issue) |

### Actors
| Id | Actor | Capability |
|---|---|---|
| X1 | Malware or a script running as the same user, medium integrity | Can write `%LOCALAPPDATA%`, open the pipe, create named objects, race the install |
| X2 | Another interactive user (fast user switching) | Member of INTERACTIVE (`IU`) on the same machine |
| X3 | The game and its anti-cheat | Can see our process and our elevated token |
| X4 | A local administrator | Trusted (can do anything already); not a threat actor of this model |
| X5 | The network | None: the collector opens no socket (only `fa-attrib` reaches the internet, lot 11) |

### Data flow and boundaries
`ETW -> collector -> shared memory -> UI` (collector writes, UI reads) and `UI -> pipe -> collector` (commands). Binaries
live in Program Files; state in ProgramData; user inputs in `%LOCALAPPDATA%` (user-writable, untrusted).

### Threats (S spoofing, T tampering, R repudiation, I information disclosure, D denial of service, E elevation)
Risk = likelihood x impact on the 1 to 5 scales of the skill.

| Id | Cat | Boundary | Threat | L x I | Controls | Status |
|---|---|---|---|---|---|---|
| T01 | E | install | A medium-integrity process replaces `fa-collector.exe` and gets silent admin at logon | 3x5=15 | Binaries in `%ProgramFiles%` (admin-only write); task XML written by `fa install`, no user-supplied path; test that a non-elevated write is denied (task 5.3) | Mitigated by design, tested in group 5 |
| T02 | E | install | DLL planting: the collector loads a DLL from a writable directory | 2x5=10 | Run from Program Files only; add `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` at start of `fa-collector` (one safe-wrapped call in `fa-win`) | **New control, to approve** |
| T03 | E | install | `%ProgramData%\FrameAutopsy` pre-created by a user process (or a junction) before `fa install` | 3x4=12 | `fa install` creates it with a protected DACL (SYSTEM and Administrators full, Users read and execute); if it exists, check owner is SYSTEM or Administrators and no reparse point, else refuse | **New control, to approve** |
| T04 | S | pipe | A non-elevated process creates the pipe name first (squatting) and receives the UI's commands | 3x3=9 | Collector creates the pipe with `FILE_FLAG_FIRST_PIPE_INSTANCE` and exits loudly if it fails; the task starts at logon, before user apps; the UI treats all replies as untrusted data | Mitigated |
| T05 | E | pipe | A non-elevated process sends commands that make the elevated collector act on arbitrary processes or paths | 4x5=20 | DACL; 4-byte length checked first, 64 KiB cap; enum whitelist with `deny_unknown_fields`; ids are opaque and collector-issued; no field can carry a PID, path or argument; **in lot 7 only `GetStatus` has an effect**, the other commands are parsed and logged (their effect arrives in lot 12) | Mitigated |
| T06 | E | pipe, shm | The `IU` ACE lets any interactive user (X2), not only the installing user, read the memory and use the pipe | 2x3=6 | Replace `IU` by the **installing user's SID**, recorded at `fa install` in `%ProgramData%\FrameAutopsy\config`; SYSTEM and Administrators keep full control | **Change to D-4 and D-6, to approve** |
| T07 | T | pipe | Malformed, truncated or deeply nested MessagePack crashes or confuses the parser | 3x3=9 | Length-prefixed frame, schema is a flat enum, trailing bytes rejected, `proptest`: arbitrary bytes never panic and never yield an unissued id | Mitigated (group 4) |
| T08 | T | shm | A process with write access forges frametimes the UI will show | 2x2=4 | Only SYSTEM and Administrators get write; UI maps `FILE_MAP_READ`; the collector never reads the region back | Mitigated |
| T09 | T | shm | A torn read shows a half-written snapshot | 3x3=9 | Seqlock (SYNC-02): Miri, per-ordering mutations, 10 s cross-process checksum test | Mitigated (group 2) |
| T10 | D | shm | The collector dies mid-write: the sequence stays odd and a reader spins forever | 3x2=6 | The reader bounds its retries and reports "stale" instead of spinning; the status slot carries a heartbeat tick | **New requirement for SYNC-02, to approve** |
| T11 | D | pipe | Slow or endless connections starve the pipe thread | 3x2=6 | One message at a time, read timeout, connection cap; the collector keeps observing if the pipe thread dies | Mitigated (group 4/5) |
| T12 | D | logs | Rejections flood the log and fill the disk | 3x2=6 | Size-bounded log files with rotation under `%ProgramData%\FrameAutopsy\logs\` | Mitigated (group 5) |
| T13 | I | inputs | `baseline.json` or `overrides.toml` replaced by a link to a sensitive file the elevated collector can read; error text leaks content | 3x3=9 | Open the file, check size on the handle (not the path), reject reparse points, size caps; **errors and logs name the error kind and the byte offset, never file content** | **New control, to approve** |
| T14 | E | inputs | An override steers the collector to unlock a forbidden observer | 3x4=12 | `Matrix::with_override` may only set `forbidden`; an invalid override is ignored as a whole and logged | Mitigated (tested, group 4) |
| T15 | R | pipe | A rejected command cannot be attributed | 2x2=4 | Each rejection logs time, reason and the client PID obtained from the pipe (`GetNamedPipeClientProcessId`, an integer for the log, not a handle, never acted on) | Mitigated |
| T16 | I | shm | Memory contents reveal other users' activity or process names | 2x3=6 | The slots hold numbers (frametimes, counters, status), no process names or paths in lot 7; ACL limited to the installing user (T06) | Mitigated with T06 |
| T17 | E | any | The collector opens a handle on a game or anti-cheat | 1x5=5 | `no_open_process` source test over every crate; the collector uses the pseudo-handle for itself only; `fa-collector` has `#![forbid(unsafe_code)]` | Mitigated |
| T18 | S/R | anti-cheat | The anti-cheat flags the elevated collector as suspicious | 2x4=8 | Observe-only baseline items (O1, O2, O4, O5), no handle on the game, user-run test (group 7); a warning, kick or notice makes the item `forbidden` | Open until group 7 |

No threat is rated Critical (score 20 or more) after controls. T05 (20 before controls) is the one to watch; the
whitelist and the lot 7 rule "only `GetStatus` acts" bring it down.

### Accepted risks
- A local administrator (X4) can do anything; not defended.
- Same-user malware (X1) can send whitelisted commands to the pipe. In lot 7 they cannot do harm (only `GetStatus`
  acts); lot 12 re-reviews this table before any command acts on a process.
- x86-64 strong ordering can hide a seqlock ordering bug: Miri and the mutation checks are the evidence, not the run.

### Changes this model makes to the design (approved 2026-11-24, with the two confirmations: overrides path `%LOCALAPPDATA%\FrameAutopsy\overrides.toml`; the collector does not refuse to run during a matrix game)
1. D-4 and D-6: ACL for the interactive user becomes the **installing user's SID** (T06). SDDL strings keep SYSTEM and
   Administrators full control; the third ACE is built at install time.
2. D-5: the seqlock reader bounds its retries and reports a stale snapshot (T10).
3. D-2: `fa install` verifies owner and reparse points of `%ProgramData%\FrameAutopsy` (T03); the collector calls
   `SetDefaultDllDirectories` at start (T02).
4. D-7: files are checked on the handle, reparse points rejected, logs never quote file content (T13).

### Decisions asked of the user
- Approve the model and the four changes above (task 1.2).
- Confirm the overrides path `%LOCALAPPDATA%\FrameAutopsy\overrides.toml` (D-7 left it as "Claude's call, to confirm").
- Confirm that the collector, unlike `fa capture`, **does not refuse to run during a matrix game**: its job is to
  observe during play, with only the baseline items on.
