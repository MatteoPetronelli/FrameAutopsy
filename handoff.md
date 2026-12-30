# Handoff: session starter (written 2026-12-30, after lot 9, before `capture-loss`)

This file starts a **new Claude Code session** on FrameAutopsy. The original brief of the project (vision, compliance
constraints, asm leads) is kept aside in `handoff-origin.md`: read it only for context or scope doubts. Read `CLAUDE.md`
first (it is loaded automatically), then this file.

The user speaks French (talk to them in French). Code, commits, OpenSpec artifacts and technical docs are in English.

## Your task: three steps, in this order (user, 2026-12-30)

Stay on the local branch `lot-10-capture-loss` (never pushed): it holds this file and the change. `main` does not have
them yet. Finish a step and get the user's answer before starting the next one.

### Step 1: review the agent environment against the Claude Opus 5.6 documentation

Goal: find what to improve in `CLAUDE.md` and the rest of the environment, now that Opus 5.6 is the main model.

- **Read the official documentation first, never answer from memory.** Models and prompting: the `claude-platform` docs
  tools (`search_docs`, `get_doc`) or the skill `claude-api`. Claude Code (memory files, settings, hooks, skills,
  subagents): `code.claude.com/docs`, through the `claude-code-guide` or `web-fetch` agent. Cite the page behind each
  recommendation; say so when a page is missing or does not mention Opus 5.6.
- Then audit: `CLAUDE.md` (project, 18 KB, loaded in every session), `~/.claude/CLAUDE.md`, `.claude/settings.json` and
  `settings.local.json`, `.claude/hooks`, `.claude/skills`, `scripts/`, `.orchestrator-rules.json`, this file (18 KB).
  Look for: text that is stale, duplicated or contradictory, rules the documentation advises against for this model, and
  history that belongs in `docs/`.
- Leads already seen, to check rather than trust: the "Status" paragraph of `CLAUDE.md` retells every lot, as this file
  does; its "Commands" section says there is no active change; `CLAUDE.md` makes delegation to subagents a rule while the
  Claude Code harness tells the model to spawn agents only on request; `.claude/settings.json.graphify-bak` is a leftover
  to look at; the graphify MCP server of the `dynamic-orchestrator` plugin fails to connect (the `graphify` CLI works).
- Two fixes proposed in the lot 9 retro, not answered yet: `scripts/ui-timing.ps1` refuses to run next to a game; Miri
  runs in parallel in `scripts/gate.ps1` (a temporary script did it in about 38 s).
- **Propose, do not apply**: a short list in French, ranked by benefit, each with its reason, its source and its risk.
  Apply only what the user accepts. Never weaken the hard rules (game boundary, unsafe policy, spec first, publishing), a
  checkpoint or the gate. Do not edit OpenSpec-generated files, vendored skills or decisions D1 to D12.

### Step 2: critical review of the change `capture-loss`

`openspec/changes/capture-loss/` (proposal, design, tasks, 3 spec deltas; valid with `--strict`). **The user has not
validated the plan yet**: they asked for this review first. Read it against the code, look for gaps and for improvements
worth integrating, present them in French, integrate the accepted ones (`openspec-update-change`), then ask for the
validation. Only task 1.1 is done.

Why it exists: `Present` events share the hot ring with context switches, and 4 970 365 of 438 M hot events (1.1 %) were
dropped over 3 h. A lost `Present` lengthens the next frame, so a stutter may be false. `loss_scan` (`fa-ui` example,
read-only, throwaway) found 301 of 10 622 incidents over an event hole: Fortnite 0.3 %, LoL 15.8 %, VALORANT 14.5 %. This
is an estimate, not proof. The collector also uses 2.5 % of a logical CPU for a 1 % target.

Points the author is least sure of:

- the cause of the overflow is unknown (burst or late consumer), and the losses inside ETW were never read by the collector;
- why LoL and VALORANT are hit far more than Fortnite is unexplained, and may point to another cause than the ring;
- D-2 (merge by timestamp) assumes each ring is nearly sorted, which is not verified across CPUs;
- D-3 resets every swap chain on one lost frame event: is that too broad?
- D-4: the 5 % threshold is a guess, and "uncertain" was not checked against a known false stutter (the Lab could make one);
- D-5: cutting the thread lookup saves CPU now, but lot 10 needs it to name who took the CPU;
- the status slot has no free word, so its layout changes: check that an old `fa-ui` or `fa` fails cleanly;
- the user is asked for two play sessions (about 40 min, then 1 h): could one be enough?

### Step 3: carry out `capture-loss`

On "go groupe N", skill `openspec-batch-executor`. Group 1 is the measurement; tasks 1.4 and 5.1 are played by the user.
Each group ends with the gate; each new `unsafe` block gets a French checkpoint. At the end: archive, update `CLAUDE.md`
and this file, retro, ask for the user's go before the merge and push.

### After that: lot 10 `cause-engine`

Scope and launch prompt in `roadmap.md`. No change exists yet: create it (`openspec-propose`), present it in French and
wait for the validation. The 1 % CPU target is revisited with the numbers of `capture-loss`.

### What lot 9 `dashboard` delivered (archived `2026-12-30-dashboard`, spec `openspec/specs/dashboard/`)

- `fa-ui` (`#![forbid(unsafe_code)]`, eframe 0.35, egui_plot 0.36, glow): sessions, zoomable timeline (min/max
  decimation), incident detail, health reports, live view, Markdown and JSON export. Read-only, keyboard-usable, installed
  by `fa install`, which refuses to run while the window is open. Newer egui needs Rust 1.95 (installed: 1.92).
- `fa-core::series` (allocation-free frametime recorder), `frames` table in blocks of 10 minutes, `PRAGMA user_version` = 1.
  Ending the collector by force loses the current block (10 min at most). Health report types and the status layout moved
  to `fa-core`.
- Real store of the user: 8.3 M frames and 10 625 incidents over 8 days, all blocks readable. Three Lab incidents
  (#1 to #3) predate the lot 8 format change and stay unreadable: harmless.
- Tools: `scripts/ui-timing.ps1` (first frame, memory), `cargo run -p fa-ui --example demo_store` and `screenshots`.
  They open windows: **check first that no game is running** (in lot 9 about forty windows opened during a match).
- Not done: disk response time is not shown (its unit is unverified); no cause is shown (lot 10).

### What lot 8 `incident-store` delivered (archived `2026-12-22-incident-store`, spec `openspec/specs/incident-store/`)

- `fa-core`: `window` (ring, 10 ms event buckets, trigger 2 x median and median + 4 ms, 1 s coalescing, snapshot pool of
  4 slots: -10 s copied at trigger, +2 s appended at close; pool exhausted = drop and count), `summary` (10-minute
  accumulator, 0.1 ms histogram), `probe_plan` (CPU loads from context switches, eligible CPUs, duty cap). All proven
  allocation-free with the counting allocator; trigger terms verified by mutation.
- `fa-capture`: thread start/end/rundown decoded for any class version, `ThreadMap` (5 000+ threads on the target).
- `fa-storage`: `%ProgramData%\FrameAutopsy\store.db` (tables `sessions`, `incidents`, `probes`, `health_checks`,
  `experiments`; the last three are empty so far), blobs = MessagePack + zstd, frame timestamps as plain deltas.
  Retention 30 days and 2 GB (db + WAL, incremental vacuum): the full 2 GB run kept 510 of 700 incidents under the cap.
- `fa-collector`: `analysis` (per tracked game: matrix games and `fa.exe` for the Lab), storage `worker`, `probes` thread.
  Status word 15 = stored (high 32 bits) and dropped (low 32). `config` options (admin file, rewritten by `fa install`):
  `probes=on`, `retention_days=N`, `store_cap_mb=N`. `fa collector store` lists summaries and incidents (works without
  admin while the collector runs). `scripts/store-verify.ps1 <run>` (elevated) is the end-to-end check.
- Measured on the installed collector with the Lab (`docs/decisions.md` section 5): 3 stalls gave 3 to 4 incidents, none
  lost, 20 to 26 KB each; own CPU 1.2 to 1.3 % with storage and probes; probe duty 0.00982 % of sampling time (cap 0.01 %);
  every event class is kept (context switches are 94 % of the events and three quarters of the CPU cost); the 1 % CPU
  target stays open and is revisited in lot 10.
- **In-game probes are off by default.** The lot 7 anti-cheat test ran no probe, so `O4` `allowed` does not cover them.
  A new user-run anti-cheat test with `probes=on` is still to do; until then never turn them on next to a game.
- Not done: NVML in snapshots (moved to lot 10), the latency probe in game (only the frequency probe runs), the
  process table is names and PIDs of the whole system at close.

### What lot 7 `collector-service` delivered (archived `2026-11-29-collector-service`, spec `openspec/specs/collector-ipc/`)

- `fa-collector` (`#![forbid(unsafe_code)]`, GUI subsystem, headless): installed by `fa install` (elevated) in
  `%ProgramFiles%\FrameAutopsy`, scheduled task "FrameAutopsy Collector" (logon trigger, highest privileges), state in
  `%ProgramData%\FrameAutopsy` (SYSTEM and Administrators full, Users read and execute), log `logs\collector.log`.
  `fa uninstall [--purge-data]`. Docs: `docs/install.md`. `fa collector status`, `scripts/install-verify.ps1`.
- Shared memory `Global\FrameAutopsy.Shm` (status, probes, frames slots), seqlock SYNC-02, pipe `FrameAutopsy.Cmd`
  (whitelist, collector-issued ids only). Only `GetStatus` has an effect before lot 12.
- Anti-cheat test of lot 7: O1 O2 O4 O5 `allowed` for the 5 games (personal-use results, never an approval by Riot).
- Frictions: the seqlock stress test used to fail 12 % of runs (it read the region before the first write; fixed in
  lot 8); elevated scripts need ASCII only; Italian-localised Windows (parse `whoami` by CSV).

### Lessons of lot 5 (still useful)

- The timer wake-up lateness measured on this machine is p50 about 0.5 ms, p99 1.3 to 3.3 ms, up to 4.6 ms: a
  sleep-paced loop at 144 FPS (6.9 ms) jitters by up to half a frame. Pace with the swap chain and finish the wait on a
  TSC deadline; size injected stalls well above the loop's own jitter and record that jitter in each scenario.
- The machine is an **Optimus laptop** (RTX 3060 Laptop + Intel UHD). Which GPU the Lab window presents on is
  unverified: record the adapter in the journal header. Opera presents in "Hardware Composed: Independent Flip", Chrome
  in "Composed: Flip" (PresentMon 2.6.0 CSV).
- `fa capture --seconds N --frames-csv FILE` and `fa capture compare OURS.csv PRESENTMON.csv` exist: use them to
  verify the Lab's stalls and to replay the parity on the Lab loop. PresentMon console:
  `"/c/Program Files/Intel/PresentMon/PresentMonConsoleApplication/PresentMon-2.6.0-x64.exe" --process_name <exe> --output_file D:/... --timed 20 --terminate_after_timed --stop_existing_session`
  (run it in the same elevated terminal, in the background with `&`, together with `fa capture`).
- Use forward slashes in paths given to commands from Git Bash (`D:/Matteo/...`): backslashes are eaten. Give new file
  names to each measurement run, a reused name overwrites the previous run (this happened). `measurements/` (captures,
  PresentMon CSVs, Lab journals) is gitignored; `scripts/lab-verify.ps1` writes in `measurements/lab-runs/`. The old probe CSVs of lot 3 are
  in `docs/measurements/`.

## Current state (2026-12-30)

Lots 0 to 9 are done and archived under `openspec/changes/archive/`. Lot 9 is merged into `main` and pushed to `origin`
(`3118a18`). `openspec/specs/` holds 13 specs. The only active change is `capture-loss`, on `lot-10-capture-loss`. The
full gate was green on 2026-12-30 before the archive of lot 9; since then only documents and the example `loss_scan`
(clippy clean) were added. The lot 9 build of the collector is installed on the user's machine and keeps recording.

Crates: `fa-core` (matrix, `TargetProcess`, clock math), `fa-asm` (CPUID, TSC, frequency chain, pointer chase, bandwidth,
FMA load), `fa-win` (clock, topology, pinning, timers, PDH, memory, process list, windows, power, console, **`etw`**:
session and consumer, WIN-01), `fa-sync` (counting allocator, **`spsc`** ring, SYNC-01), `fa-probe` (probes, verdicts,
report, baseline), **`fa-capture`** (event view, decoders, hot and cold records, rings pipeline, frame extraction, module
map, process table; no unsafe), **`fa lab`** (Lab loop, injectors, scenarios, journal; `fa-win` gained `render` and `labsys`), `fa` (CLI: `fa check`, `fa clock`, `fa probe freq|wake|domain|curve|bw`, `fa windows`,
**`fa capture`**, **`fa capture compare`**). `fa capture` and the ETW examples of `fa-win` need an ELEVATED terminal.

### Earn-its-place so far

ASM-02 (frequency chain) asm kept. ASM-01 (TSC reads), ASM-03 (pointer chase), ASM-04 (bandwidth), ASM-06 (FMA load)
tied with the Rust/intrinsics reference: the reference ships and the asm was deleted. **SYNC-01 (SPSC ring) beat `rtrb`**
(throughput +23 % to +71 % over 3 runs, latency a tie): `fa-sync::spsc` ships. WIN-01 (ETW consumer) was not compared with
`ferrisetw` (user decision: its TDH schemas make a synthetic comparison meaningless): hand-written consumer kept, recorded
in `docs/asm-unsafe-catalog.md`. ASM-07 dropped (lot 6: plain sweep beat `clflush`); WIN-05 and WIN-12 kept. SYNC-02 and WIN-04 kept (lot 7, compris). SIMD-01 dropped (lot 8: no stage written, the delta-of-delta saved 3 % of real records). Nothing pending.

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

### Open items outside the code

- **In-game probes (O4 in game, `probes=on` in `%ProgramData%\FrameAutopsy\config`): no dedicated anti-cheat test.**
  User decision 2026-12-22: such a test is slow and only leaves a trace (it does not reduce the risk). The lot 7 test ran
  no probe, so nothing has covered them yet. Plan: fold their check into a later in-game test of a feature (to choose with
  the user when a lot needs one), then record it in `docs/compliance.md` and only then flip the default. Until then the
  probes stay off by default and no agent turns `probes=on` on next to a game; do not re-raise the question before that.
- Riot: the product is registered as a personal project on the Riot Developer Portal (`docs/compliance.md` 2.1); the
  user reports everything is confirmed, nothing in writing; the DevRel message was not sent. The technical question about
  ETW stack walks (O3) waits for lot 11. **Never write "approved by Riot"** anywhere.
- Blizzard: the Code of Conduct and support article could not be read (login wall); the user confirmed nothing else exists
  beyond the Anti-cheating Agreement and the EULA.
- The baseline observers are `allowed` on all 5 games after the lot 7 anti-cheat test (run by the user). `fa capture` refuses to start during a matrix game unless `--allow-game`; never run it near a game yourself.

## Standing rules (full text in `CLAUDE.md`)

- Talk to the user in French. Explain what you do and why, briefly; explain low-level reasoning (unsafe, asm); give options
  with a recommendation, not a survey. Do not re-litigate decisions already made (`docs/decisions.md`). Say plainly when
  a lead is risky, a gain uncertain or a fact unverified, and never claim a result you did not measure.
- Never infer a game rule from memory. A `gray` or `unverified` item is not implemented: ask the user. Only the user runs
  anti-cheat tests. No handle on any game process (`OpenProcess` only through `fa-win::process::open_target`, which does
  not exist before lot 12; a source test scans every crate).
- `unsafe` only in `fa-asm`, `fa-win`, `fa-sync`; every unsafe block has an uppercase `// SAFETY:` and a single unsafe
  operation. Every new unsafe or asm block gets a French explanation checkpoint in
  `docs/checkpoints/lot-<N>.md`; it does not block the next group; merge only once every checkpoint is "compris".
- Fast tools: `scripts/check.ps1 -Crate <c>` (inner loop), `scripts/mutate.ps1` (mutants, auto-restored); elevated
  scripts write `measurements/<topic>/<run>/summary.txt`, read it instead of asking for a paste.
- Earn its place: catalog line first, then reference, parity test, recorded comparison, runtime fallback; a win under 5 %
  is a tie and the reference ships.
- The GitHub repo is public. `profile.md` and `RIOT_DEVREL_MESSAGE.md` are gitignored and never committed.
- Conventional Commits; end commit messages with the attribution line given in the session. **Chain commands with `&&`,
  never `;`** when a gate must pass before a commit.
- Publishing: lot branches stay local; merge into `main` only after the user's go, then push `main`.
- Anything that needs administrator rights (ETW, `fa capture`, the Lab, install) is run by the user in their elevated
  terminal; give them the exact command and ask them to paste the output. Do not tick a task that needs their run before
  they have done it.

## Practical notes (learned the hard way)

- The Bash tool breaks on long heredocs that contain quotes, apostrophes or backslashes (it also eats backslashes inside
  Rust string literals). For anything non-trivial use the Write tool, or a Python script file, and check the result with
  `cargo`. Python edit scripts must preserve the file's line endings (many files are CRLF on disk): the `sub()` helper
  pattern (read bytes, detect `\r\n`, assert exactly one match, write bytes) worked every time.
- Only stage the paths you mean (`git add crates docs openspec Cargo.lock`): measurement CSVs and local files sit in the
  repository root. LF to CRLF warnings on `git add` are normal here.
- Benchmarks (`cargo bench`) run from the repository root; pin threads with `fa_win::thread::pin_current_thread`; 3 runs,
  median and spread. The graphify rebuild that follows each commit disturbs timing: do not benchmark right after a commit.
- Timing-sensitive unit tests must be robust to a busy machine (best of several runs).
- Guard tests are verified by mutation (change the code, see the test fail, restore from a backup copy). Do it for any
  test that guards an allocation count, a layout offset, a bound or an ordering (lot 5 did it for the counting allocator,
  the ISR offset and the SPSC `Release` store, which Miri caught as a data race).
- `scripts/gate.ps1`: headers, fmt, clippy `-D warnings --all-targets --all-features`, tests, Miri (while
  `crates/fa-sync/src/spsc.rs` exists), `fa lab score` (once `crates/fa/src/lab/score.rs` exists, lot 10), graphify.
  Clippy covers examples and benches, so a throwaway example must satisfy the unsafe lints too.
- Throwaway spikes go in `crates/<crate>/examples/`, are committed as `chore(...)` for the record and deleted once the
  verdict is in `docs/decisions.md` (the history keeps them). The TDH layout tool `etw_layout` and the session check
  `etw_check` remain in `crates/fa-win/examples/` (run elevated).
- `docs/decisions.md` section 5 logs every recalibrated or measured `(calibrate)` value; section 2 logs Claude's calls and
  user decisions; user decisions D1 to D12 are never rewritten.
- OpenSpec: `openspec new change`, `openspec validate <id> --strict`, `openspec archive <id> -y` (leaves `Purpose: TBD`
  in the new specs: fill it by hand). Requirements over 500 characters make `--strict` warn: put the rules in scenarios.
