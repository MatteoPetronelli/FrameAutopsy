# Tasks

Gate = `powershell -File scripts/gate.ps1`. Each group ends with it, green. Tasks marked (user) need an elevated terminal
or the user's eyes and are ticked only after the user has done them.

## 1. Spikes: read-only access and frametime size

- [x] 1.1 Open `%ProgramData%\FrameAutopsy\store.db` read-only as a standard user while the elevated collector writes; record the result.
- [x] 1.2 Repeat with the collector stopped (user stops it), with and without `-wal`/`-shm`, then with `immutable=1` when no `-wal` exists; record the result.
- [x] 1.3 If a case fails, decide the fallback with the user before any view; verify it is in `docs/decisions.md` section 5.
- [x] 1.4 Measure stored bytes per frame on frametimes from existing captures (`u32` ns, plain against delta, both with zstd 3); log the encoding, block size and MB per hour at 144 FPS in `docs/decisions.md` section 5.
- [x] 1.5 Run the gate and verify it is green.

## 2. Store: frametimes and format version

- [x] 2.1 Add the pre-sized frametime buffer and its spare to the analysis; verify zero allocation with the counting allocator, and the block-full, 10-minute, game-stop and no-spare cases with tests.
- [x] 2.2 Add the `frames` table, its worker insert and its read function; verify a round trip and that block frames match the summary frames.
- [x] 2.3 Extend retention to `frames` (age, and cap by date across incidents and blocks); verify with tests checked by mutation.
- [x] 2.4 Add `user_version`; verify version 0 is upgraded without deleting a record, a newer version is refused, and one unreadable record does not fail a list.
- [x] 2.5 Apply the open rule of design D-2 in `Store::open_read_only`; verify the no-`-wal`, `-wal` without `-shm` and normal cases with tests.
- [x] 2.6 Return session id and date with each summary; verify `fa collector store` still works.
- [x] 2.7 Run the gate and verify it is green.

## 3. Crate and shared types

- [x] 3.1 Create `fa-ui` with `#![forbid(unsafe_code)]`, `eframe` and `egui_plot` (versions current at lot start); verify it builds.
- [x] 3.2 Move `fr_num`, the health report types and the shared-memory name and status indices to `fa-core`, re-exported from their old paths; verify the health golden tests pass unchanged.
- [x] 3.3 Add a source test that `fa-ui` opens no read-write SQLite connection and does not depend on `fa-probe` or `fa-collector`; verify by mutation. Verify the existing `OpenProcess` scan covers `fa-ui`.
- [x] 3.4 Copy `fa-ui.exe` in `fa install`, and stop install and uninstall early while it is open, using the process list and no process handle; verify with a test.
- [x] 3.5 (user) Reinstall and record a new session of 100k+ frames; verify its frames are in the store and record the collector's CPU and memory in `docs/decisions.md` section 5.
- [x] 3.6 Run the gate and verify it is green.

## 4. Timeline first, then measure

- [x] 4.1 Implement min/max decimation with unit tests (peak preserved, length at most 2W+2, monotonic x); verify with a bench on 100k and 1M points.
- [x] 4.2 Load the session of 3.5 on a worker thread and draw its timeline with incident markers; verify on real data.
- [x] 4.3 Measure first-frame time, working set and adapter used for glow and wgpu; log the renderer choice in `docs/decisions.md` section 5. If the budget is missed, fix it before group 5.
- [x] 4.4 Run the gate and verify it is green.

## 5. Other views

- [x] 5.1 Sessions list, one row per session, lows computed with `fa_core::summary::Accumulator`; verify with a test on the rendered strings, including a session without frametimes.
- [x] 5.2 Incident detail (window, event series, context) and health check report from the `fa check` JSON files, parsed as untrusted input; verify on real data and with a malformed file.
- [x] 5.3 Live view through `Subscriber`, with a "collecteur arrêté" state; verify with the collector running and stopped.
- [x] 5.4 Run the gate and verify it is green.

## 6. Export, accessibility, play behaviour

- [x] 6.1 Markdown and JSON export to a user-chosen path with atomic write; verify with golden files and an error on a read-only target path.
- [x] 6.2 Keyboard navigation and non-colour cues; verify every view without the mouse and test that markers differ by shape and label.
- [x] 6.3 (user) Verify that an update of `fa-ui` behind another window does not take the focus (only the user tests with a real game).
- [x] 6.4 Run the gate and verify it is green.

## 7. Done criteria

- [x] 7.1 Verify first frame under 300 ms, working set under 150 MiB and a smooth 100k-point timeline; log the numbers in `docs/decisions.md` section 5.
- [x] 7.2 Add small screenshots to the README (sessions, timeline, incident, live view), without personal data.
- [x] 7.3 Align `specifications.md`, `roadmap.md` and `docs/architecture.md`: `frames` table, UI dependencies, proposals view in lot 12, experiments view in lot 13.
- [x] 7.4 Run `openspec validate dashboard --strict`; verify it passes.
- [x] 7.5 Run the gate and verify it is green.

## Workflow follow-up

- Archive the change after the user validates the views (`openspec-archive-change`), then retro and the user's go for the merge.
