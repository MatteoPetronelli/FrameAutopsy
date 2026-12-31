# FrameAutopsy — Architecture

> Target architecture agreed during the 2026-11-20 brainstorming. Each crate is created by the lot that first needs
> it (`roadmap.md`). Requirements live in `specifications.md`; the asm/unsafe ledger in `docs/asm-unsafe-catalog.md`.

## 1. Principles

1. **Closed loop**: observe → diagnose → act → prove (handoff §2).
2. **Never touch the game**: no handle, no memory access, no injection, no hook. Games are detected by image name or
   window class (Minecraft). All actions target other processes or system settings through `TargetProcess`.
3. **Unsafe and asm earn their place** and live in three crates, split by how they are verified.
4. **One timebase**: TSC ticks everywhere (ETW in `ClientContext = 3` when the TSC is invariant).
5. **Least privilege**: only the collector (and its watchdog) runs elevated in normal use; the UI never does; the CLI
   only for `install`/`uninstall` and developer commands (`capture`, `lab run`, `lab campaign`).
6. **Bounded everything**: memory windows, ring sizes, disk retention, probe duty cycle, collector budget.

## 2. Crates

| Crate | `unsafe` | Responsibility | Born in lot |
|---|---|---|---|
| `fa-asm` | yes | asm and SIMD kernels: TSC reads, probes, cycle burn, cache flush, Stream VByte, cross-correlation, selection, PRNG | 0 |
| `fa-win` | yes | Windows FFI: ETW, process and power APIs, topology, clock (QPC, TSC calibration), own-thread pinning, shared memory, named pipes and DACLs, D3D11, Direct2D/DirectComposition | 0 |
| `fa-sync` | yes | SPSC ring, cross-process seqlock (atomics only), shared-region reader (only if it earns its place), counting test allocator (`test-support` feature) | 0 |
| `fa-core` | no | window ring, stutter trigger, TOML rule engine, allocation-free FSM, compliance matrix and `TargetProcess`, pure clock math (tick conversion, QPC-TSC map) | 0 |
| `fa-probe` | no | probe orchestration (uses `fa-win` pinning), preemption rejection, health check verdicts | 3 |
| `fa-capture` | no | decoding of borrowed ETW records into typed `Copy` events, frame extraction (PresentMon algorithm) | 5 |
| `fa-storage` | no | SQLite WAL, MessagePack, zstd, retention | 8 |
| `fa-attrib` | no | `.pdata` (`goblin`) and PDB (`pdb`) resolution, symbol cache, **only crate that reaches the internet** (opt-in); used by the non-elevated `fa-ui` and `fa` only | 11 |
| `fa-governor` | no | actions, journal, autonomy modes | 12 |
| `fa-experiment` | no | A/B protocol, permutation test, bootstrap | 13 |
| `fa-jvm` | no | hsperfdata, JFR, GC correlation | 15 |

Binaries:

| Binary | Elevated | Role | Born in lot |
|---|---|---|---|
| `fa` | no; `install`/`uninstall` raise one UAC prompt; developer commands `capture`, `lab run`, `lab campaign` need an elevated terminal | CLI: `check`, `clock`, `lab run`, `lab campaign`, `lab score`, `export`, `install`, `uninstall` | 2–4 |
| `fa-collector` | yes (scheduled task, binary in Program Files) | headless: ETW session, module map, window, trigger, diagnosis, governor, experiments, writes the store | 7 |
| `fa-watchdog` | yes (started by the collector) | waits on the collector's mutex; reverts the governor journal when it is abandoned | 12 |
| `fa-ui` | no | egui dashboard, live view, symbol resolution, overlay window; may run during play, never required | 9 |

```mermaid
graph TD
  subgraph unsafe["unsafe allowed"]
    ASM[fa-asm]
    WIN[fa-win]
    SYNC[fa-sync]
  end
  CORE[fa-core] --> SYNC
  WIN --> ASM
  WIN --> CORE
  PROBE[fa-probe] --> ASM
  PROBE --> WIN
  PROBE --> CORE
  CAP[fa-capture] --> WIN
  CAP --> SYNC
  CAP --> CORE
  STO[fa-storage] --> ASM
  STO --> CORE
  ATT[fa-attrib] --> CORE
  GOV[fa-governor] --> WIN
  GOV --> CORE
  EXP[fa-experiment] --> ASM
  EXP --> CORE
  JVM[fa-jvm] --> WIN
  JVM --> CORE
  FA[fa CLI] --> PROBE
  FA --> CAP
  FA --> STO
  FA --> ATT
  COL[fa-collector] --> CAP
  COL --> PROBE
  COL --> STO
  COL --> GOV
  COL --> EXP
  COL --> JVM
  WD[fa-watchdog] --> GOV
  UI[fa-ui] --> STO
  UI --> SYNC
  UI --> WIN
  UI --> ATT
```

## 3. Processes and trust boundaries

```mermaid
graph LR
  subgraph user["Interactive user, medium integrity"]
    UI[fa-ui]
    CLI[fa CLI]
  end
  subgraph admin["Elevated, high integrity"]
    COL[fa-collector]
    WD[fa-watchdog]
  end
  subgraph os["Windows"]
    ETW[(ETW kernel + DxgKrnl/DXGI)]
    PROC[Background processes]
    PWR[Power settings]
  end
  GAME[[Game process — never touched]]
  ETW -- events --> COL
  COL -- "shared memory (read-only for UI), seqlock" --> UI
  UI -- "named pipe, DACL, whitelist, 64 KiB max" --> COL
  COL -- "TargetProcess only" --> PROC
  COL --> PWR
  COL -- "journal (mmap)" --> WD
  WD -- revert --> PROC
  WD -- revert --> PWR
  GAME -. "seen only through ETW events" .-> ETW
```

| Boundary | Threat | Control |
|---|---|---|
| UI → collector (pipe) | A non-elevated process makes the elevated collector act on arbitrary processes or paths | DACL (interactive user + Administrators); length cap; strict schema; commands carry collector-issued ids only; every rejection logged |
| Collector → UI (shared memory) | UI or another process tampers with live data read by the collector | UI maps read-only; the collector never reads back the shared region |
| Collector → processes | Action on the game, an anti-cheat or a critical process | `TargetProcess` (type-level), matrix verdicts, minimal access rights, identity check before undo |
| Collector crash | Machine left modified | write-ahead journal + watchdog (abandoned-mutex detection, no process handle) + revert at startup |
| Elevated binaries | A medium-integrity process replaces `fa-collector.exe` and gets silent elevation at logon | binaries installed in `%ProgramFiles%\FrameAutopsy`; the scheduled task never points at `target\` or any user-writable path |
| Collector state | Tampering with the journal, store, autonomy modes or experiment results | `%ProgramData%\FrameAutopsy` with write access for SYSTEM and Administrators only |
| User-writable inputs read by the collector | Overrides or health baselines in `%LOCALAPPDATA%` used to steer the collector | validated like pipe messages (size cap, strict schema); overrides can only disable |
| Symbols download | Network exposure; malicious PDB parsed with admin rights | opt-in; Microsoft and NVIDIA public servers only; download and parsing happen only in non-elevated `fa-ui`/`fa`; `fa-attrib` is the only crate reaching the internet |
| LoL Live Client Data API | Network use beyond the machine | loopback-only client, host asserted by a test |
| Lab injectors | Harm to a real game or the disk | refuse while a matrix game runs, duration and disk caps, cleanup on Ctrl+C |

## 4. Data flow (collector, steady state)

```mermaid
sequenceDiagram
  participant K as ETW (kernel, DxgKrnl)
  participant CB as ETW callback thread
  participant Q as SPSC ring (fa-sync)
  participant A as Analysis thread
  participant W as Worker (diagnosis)
  participant S as SQLite store
  participant M as Shared memory
  K->>CB: EVENT_RECORD* (TSC timestamp)
  CB->>CB: decode borrowed view → Copy event (0 alloc)
  CB->>Q: push (full: wait up to 500 ms, then drop + count)
  A->>Q: pop
  A->>A: update 10 s window, frames, trigger
  A->>M: seqlock write (live frametimes, probes, status)
  A-->>W: on trigger: snapshot −10 s…+2 s
  W->>W: features, cross-correlation, rules, attribution
  W->>S: incident (MessagePack + zstd, plain delta timestamps)
  A-->>W: frametime block (full, every 10 min, end of game)
  W->>S: frametimes of the whole session
```

Hot path = callback → ring → window → trigger: allocation-free, tested with the counting allocator. Diagnosis,
attribution and storage run on the worker and may allocate.

**Losses.** ETW flushes its buffers at least once a second, so events arrive in packets, and a game that
loads can keep the analysis thread off the CPU for seconds: the hot ring holds 131 072 records (4 MiB). On a full ring
the callback waits for the analysis thread while ETW buffers the following events (up to 32 MiB).
The analysis thread reads no file and lists nothing while it observes: a survey thread does it, and writes its log lines.
Past the limit a record is dropped and counted by class. A dropped present event leaves a marker, and no frame is measured
across it. A loss inside ETW, announced by its `RT_LostEvent` event, leaves the same marker. The status slot (24 words, layout version 2) shows all of them, the longest
wait and the CPU of the ETW thread. Reading an incident, `fa_core::hole` flags a long frame that covers lost events.

## 5. Timebase

- `fa-asm::tsc::now()` / `now_serialized()`; TSC frequency from CPUID `0x15` or calibration against QPC.
- ETW session with `ClientContext = 3`, consumed with `PROCESS_TRACE_MODE_RAW_TIMESTAMP` → event timestamps stay raw
  TSC values (without that flag `ProcessTrace` converts them), directly comparable with probe samples.
- Without an invariant TSC: QPC everywhere, converted through the same API; the health check reports the degraded mode.
- External clocks mapped into TSC: QPC (calibrated mapping, re-estimated every 60 s), JFR ticks (lot 15, to verify),
  wall clock (session start record).

## 6. Budgets (calibrate)

| Item | Budget |
|---|---|
| Collector CPU, 30-min game session | < 3 % of one logical CPU on average |
| Collector private working set | < 50 MB |
| In-game probe duty cycle | ≤ 0.01 % per CPU, only on CPUs without game hot threads |
| UI first frame / working set | < 300 ms / < 150 MiB (recalibrated in lot 9; measured 253 ms warm without a game, 132 MiB; an empty egui window already takes 125 MiB, `docs/decisions.md` section 5) |
| Overlay update | ≤ 0.2 ms CPU at 10 Hz |
| Store | 30 rolling days and 2 GB |
| Symbol cache | 2 GB |
| `fa check` | ≤ 90 s |

## 7. Storage layout

| Location | Writer | Content |
|---|---|---|
| `%ProgramFiles%\FrameAutopsy\` | `fa install` (admin) | binaries |
| `%ProgramData%\FrameAutopsy\` (admin-only write, users read) | collector, watchdog | `store.db` (SQLite WAL), `governor.journal`, `logs\` |
| `%LOCALAPPDATA%\FrameAutopsy\` | user processes | `health\*.json`, `symbols\`, UI preferences, overrides, `lab\` (ground-truth logs, temporary files) |
| repo `lab/fixtures/` | `fa lab campaign` | versioned Lab fixtures (≤ 50 MB) |

Nothing is written inside game, launcher or mod folders.

## 8. Open points for the builder

- Exact ETW keywords and provider flags (follow PresentMon's source).
- ~~Whether Windows 11 system providers allow kernel events in a private session instead of the NT Kernel Logger~~:
  verified 2026-11-22 on build 26300, a private session started with `EVENT_TRACE_SYSTEM_LOGGER_MODE` and
  `EnableFlags` receives DPC/ISR, image-load and stack-walk events (`docs/decisions.md` section 2).
- egui plotting details and decimation strategy.
- JFR tick source on Windows (lot 15).
- How the non-elevated UI opens the WAL store in `%ProgramData%` read-only (SQLite needs the `-shm` file readable;
  verify the read-only WAL mode, or have the collector publish read snapshots).

## 9. Target machine (2026-11-20)

Intel Core i5-11400H (Tiger Lake-H, 6 cores / 12 threads, one LLC, no hybrid cores), AVX2 and AVX-512 available,
WAITPKG absent (to confirm by CPUID), MWAITX absent (AMD only); 2 × 16 GB DDR4-3200; NVIDIA RTX 3060 Laptop + Intel UHD
(Optimus); Windows 11 26H2 (build 26300). Every asm module must win **on this machine**; paths it cannot exercise
(hybrid, dual-CCD, WAITPKG, MWAITX) are either tested with synthetic fixtures or not built.

### Facts measured on the target machine (i5-11400H, Windows 11 build 26300, AC power, performance mode)

- 6 cores / 12 threads, one LLC, no hybrid cores, AVX2 + AVX-512, no WAITPKG, no MWAITX. TSC invariant, 2 688 000 000 Hz
  (CPUID `0x15`), 4.6 ppm above QPC; the 10 s TSC/QPC criterion is 100 us (45 us measured).
- Single-core clock about 4.2 to 4.5 GHz on AC (3.4 on battery); all-core FMA load holds about 4.09 GHz on AC, 2.49 on battery.
- **SMT bias**: the frequency probe reads about 9 % low when the SMT sibling of its core is busy. Load other physical
  cores only. SMT siblings are adjacent logical CPUs (2-3, 4-5, ...).
- Timer wake-up (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`, 1 ms): p50 about 0.5 ms, p99 1.3 to 3.3 ms, up to 4.6 ms.
- Memory: 2 x 16 GiB DDR4-3200 (51.2 GB/s dual channel). Read 32 to 45 GB/s, write 26 to 35, copy 26 to 38 (+-10 %).
  Latency L1 1.25 ns, L2 4.4 ns, RAM about 110 ns. Effective last-level capacity with 4 KiB pages looks like 3 to 4 MiB
  although the topology says 12 MiB (cause not established): size cache-thrash buffers well above 12 MiB.
- Large pages are refused by the system and rejected as a decision: 4 KiB pages everywhere.
- Minecraft Java is detected by a visible window of class `GLFW30` owned by `java.exe`/`javaw.exe`; IntelliJ is
  `idea64.exe`/`SunAwtFrame`, VS Code is `Code.exe`.
- HWiNFO crashes on launch here (kernel driver); the frequency probe agrees with PDH within 0.2 %.
- ETW (lot 5): non-zero kernel addresses reach an admin session without `SeDebugPrivilege`; one private system-logger
  session takes the kernel flags and the manifest providers (DXGI, DxgKrnl with an event-id filter, Kernel-Process).
  PerfInfo opcodes: 67 ISR, 68 DPC, 69 TimerDPC. The context switch (Thread class, op 36, version 5) has no TDH schema:
  only its first four fields are decoded. About 40 000 context switches and 50 000 events per second in normal use.
  Delivery is batched (median delay 300 to 570 ms, up to about 1 s); timestamps are raw TSC and never negative against
  `fa_asm::tsc::now()`. The rundown at start and stop emits about 45 000 records at once (cold ring: 65 536 slots).
- Frametime parity with PresentMon 2.6.0: Opera 1 037 of 1 037 frames within 0.1 ms, Chrome 738 of 747 (the 9
  differences are PresentMon rows out of order).
- **Not verified**: hard page fault events in the capture (no decoder yet; the Lab's `page-fault-storm` raises its own counter by 16 M in 10 s), frames of
  OpenGL/Vulkan apps (Minecraft Java) through DxgKrnl `Present_Info`, displayed time and present mode (not computed by
  us), thread to process attribution for context switches (needs a thread map; open for lots 7 and 8).
- The timer wake-up lateness measured on this machine is p50 about 0.5 ms, p99 1.3 to 3.3 ms, up to 4.6 ms: a
  sleep-paced loop at 144 FPS (6.9 ms) jitters by up to half a frame. Pace with the swap chain and finish the wait on a
  TSC deadline; size injected stalls well above the loop's own jitter and record that jitter in each scenario.
- The machine is an **Optimus laptop** (RTX 3060 Laptop + Intel UHD). Which GPU the Lab window presents on is
  unverified: record the adapter in the journal header. Opera presents in "Hardware Composed: Independent Flip", Chrome
  in "Composed: Flip" (PresentMon 2.6.0 CSV).
