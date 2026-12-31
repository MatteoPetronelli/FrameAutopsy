# Handoff: session starter (updated 2026-12-30, during `capture-loss`)

This file starts a **new Claude Code session** on FrameAutopsy. The original brief of the project (vision, compliance
constraints, asm leads) is kept aside in `handoff-origin.md`: read it only for context or scope doubts. Read `CLAUDE.md`
first (it is loaded automatically), then this file.

The user speaks French (talk to them in French). Code, commits, OpenSpec artifacts and technical docs are in English.

## Your task: three steps, in this order (user, 2026-12-30)

Stay on the local branch `lot-10-capture-loss` (never pushed): it holds this file and the change. `main` does not have
them yet. Finish a step and get the user's answer before starting the next one.

### Step 1: review the agent environment (done 2026-12-30)

`CLAUDE.md` and this file were trimmed, the unsafe rules moved to `.claude/rules/unsafe-asm.md`. User decisions: delegation to
the `dynamic-orchestrator` roles stays a rule; no deny rule on skill or environment files (the way of working evolves all the
time); a confirmation on `git push` only when it forces. Miri in parallel was dropped: the step takes 12 s with a warm build.
French checkpoints follow the catalog ids (asm, protocols, new kinds of `unsafe`), not every routine FFI block.

### Step 2: critical review of `capture-loss` (done 2026-12-30)

The user accepted the 8 points and validated the plan, then launched groups 1 to 5.

### Step 3: `capture-loss`, groups 1 to 4 done, group 5 waits for the user's play session

- Done, gate green after each group: the ETW callback waits on a full ring (500 ms at most), a `FramesLost` marker breaks
  the frame chains, backwards timestamps are fixed, losses per class and the CPU of the ETW thread are in the status slot
  (24 words, layout version 2), uncertain incidents are labelled, the process list is read only when it may have changed.
- Play session done on 2026-12-31 (5.1, 5.2): 279 frames lost of 1.2 million, in two holes on LoL while the CPU was
  saturated; 0 uncertain incident of 740; CPU 1.4 % (LoL), 2.7 % (Fortnite). Numbers in `docs/decisions.md` section 5.
- The user decided on 2026-12-31: scheduled task priority 6 (normal) instead of 7, CPU target 3 % (was 1 %).
- Second LoL session at priority 6: still 980 frames lost, total CPU at most 76 % (5 s samples): CPU starvation is not
  supported. The user agreed to D-6: done (survey thread, `pace.rs`), and the task is back to priority 7.
- **OMEN AI** (HP, proven by its logs) limits background programs, the collector included, to CPUs 0 to 3 at each launch of
  LoL; the user switched it off on 2026-12-31. Check `(Get-Process fa-collector).ProcessorAffinity` (elevated): 4095 is
  free, 15 is limited; its orders are in `%LOCALAPPDATA%\OGH\Optimizer_*.log`. **Look for a
  running game before any build, gate or bench**: Claude's builds disturbed a VALORANT session.
- Third LoL session: frames lost only while the game loaded or closed, with the total CPU at 95 to 100 %; the log shows the
  analysis thread was not scheduled (`sleep`, up to 2.5 s). No loss in play. The hot ring went to
  2^18 records (agreed).
- Fourth LoL session, OMEN boost back on by itself: 0 loss in our rings, 4.8 million events lost **inside ETW**, no marker for
  them, so false long frames are possible again. Private memory peak 51 MiB (budget 50). Fixed: ETW losses mark
  the frame chains, 256 ETW buffers, hot ring of 2^17. Fifth
  LoL session with OMEN AI off: 0 loss anywhere, CPU 1.7 %, peak 23 MiB. The `RT_LostEvent` marker was never exercised in
  play: check `ETW lost ... notices` in the collector log after the next ETW loss.
- **Next: 5.5, archive, `CLAUDE.md`, retro, then the user's go for the merge and the push.**
- Known: about 1.9 % of the 2.5 % CPU is not explained by our code; `ETW thread` in the status tells how much is
  `ProcessTrace`. Not tested: the wiring that needs a real ETW session (stop flag on close, `processes_changed`).
- Tos-guard on 2026-12-30: PASS (O1, O2, O4, O5 unchanged, no new source, no new handle, probes still off).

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
  `ui-timing.ps1` and `screenshots` open windows: they refuse to run next to a game (in lot 9 about forty windows opened
  during a match).
- Not done: disk response time is not shown (its unit is unverified); no cause is shown (lot 10).

### Earlier lots

Archives in `openspec/changes/archive/`, specs in `openspec/specs/`, measurements in `docs/decisions.md` section 5 and
`docs/architecture.md` section 9. Still useful every day:

- `config` options of the collector (admin file, rewritten by `fa install`): `probes=on`, `retention_days=N`,
  `store_cap_mb=N`. `fa collector store` lists summaries and incidents, `fa collector status` reads the shared memory.
  Status word 15 = stored (high 32 bits) and dropped (low 32).
- End-to-end checks: `scripts/store-verify.ps1 <run>` and `scripts/install-verify.ps1` (elevated; ASCII only).
- Not done: NVML in snapshots (moved to lot 10), the latency probe in game (only the frequency probe runs); the process
  table is the names and PIDs of the whole system at close.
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
full gate was green on 2026-12-30 after group 4 (373 tests). Until the user runs `fa install`, the lot 9 build of the
collector stays installed and keeps recording.

Crates: `fa-core` (matrix, `TargetProcess`, clock math), `fa-asm` (CPUID, TSC, frequency chain, pointer chase, bandwidth,
FMA load), `fa-win` (clock, topology, pinning, timers, PDH, memory, process list, windows, power, console, **`etw`**:
session and consumer, WIN-01), `fa-sync` (counting allocator, **`spsc`** ring, SYNC-01), `fa-probe` (probes, verdicts,
report, baseline), **`fa-capture`** (event view, decoders, hot and cold records, rings pipeline, frame extraction, module
map, process table; no unsafe), **`fa lab`** (Lab loop, injectors, scenarios, journal; `fa-win` gained `render` and `labsys`), `fa` (CLI: `fa check`, `fa clock`, `fa probe freq|wake|domain|curve|bw`, `fa windows`,
**`fa capture`**, **`fa capture compare`**). `fa capture` and the ETW examples of `fa-win` need an ELEVATED terminal.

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

## Practical notes (learned the hard way)

- **Chain commands with `&&`, never `;`** when a gate must pass before a commit. `RIOT_DEVREL_MESSAGE.md` is gitignored like
  `profile.md` and never committed. **Never write "approved by Riot"** anywhere.
- Anything that needs administrator rights is run by the user; do not tick a task that needs their run before they did it.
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
