# Design

## Context

Lot 7 provides the collector, the read-only shared memory (seqlock, SYNC-02) and the command pipe. Lot 8 provides
`store.db` (SQLite WAL, MessagePack + zstd blobs) in `%ProgramData%\FrameAutopsy` (admin write, users read). Budgets
(`docs/architecture.md` section 6): first frame under 300 ms, working set under 60 MB (calibrate). Target machine:
i5-11400H, RTX 3060 Laptop + Intel UHD (Optimus), Windows 11.

## Goals / Non-Goals

**Goals:**
- Fast first frame; a real session timeline of 100k+ points that stays smooth.
- Every frametime of a session recorded without cost on the hot path.
- `fa-ui` is read-only everywhere.
- French text, keyboard navigation, no colour-only meaning.

**Non-Goals:**
- No overlay, no tray icon, no notifications (no tray in v1, Claude's call).
- No action UI and no command sent. The proposals view comes with lot 12, the experiments view with lot 13.
- No incident causes (lot 10).
- No symbol resolution view (lot 11).

## Decisions

**D-1 Order of work.** Spikes, then the store changes (D-12, D-13), then only the timeline of a real session, then
measure first-frame time and working set, then the other views. If the budget is missed, fix it before adding views.

**D-2 Read-only WAL spike (UNVERIFIED).** SQLite can open a WAL database read-only as a non-writer only when the `-wal`
and `-shm` files already exist (SQLite 3.22 or later), and the reader needs read access to the `-shm`. Group 1 opens
`store.db` read-only as a standard user (a) while the elevated collector writes and (b) with no writer running (the
`-wal` and `-shm` may be absent or stale). (b) is expected to fail: the user cannot create a `-shm` in the admin-only
folder. `immutable=1` is then tried, only when no `-wal` exists. Outcomes: works in both, then the UI uses a read-only connection. Fails in
(b): the UI shows "collecteur arrete" and falls back to the last checkpointed state if readable, decided with the user.
Fails in (a): fallback decided with the user before any view is built; candidates are the collector exposing the data
through the read-only shared memory, or writing a read-only snapshot file. A fallback changes lot 7 or 8 specs, so it
needs the user's go. The UI never writes the store, never runs a checkpoint, never opens a read-write connection.

**D-3 Data access layer.** `fa-ui` reads through `fa-storage` read-only functions; loading runs on a worker thread so
the first frame never waits for SQLite. Views show a "chargement" state until data arrives.

**D-4 Live view.** Maps the lot 7 region with `FILE_MAP_READ` through the lot 7 `fa-win` wrapper and reads slots with
the SYNC-02 seqlock reader (no references into the region, retry on torn read). The UI never writes it. Collector not
running means "collecteur arrete", not an error.

**D-5 No command, no focus.** `fa-ui` sends no command in this lot: only `GetStatus` has an effect today and the shared
memory already gives the status. The UI cannot know whether a game runs (the collector does not publish it), so the rule
is unconditional: it never requests the foreground, whatever is in front.

**D-6 Shared types in `fa-core`.** `fr_num` and the health report types live in `fa-probe` (which drags wmi and NVML), the
shared-memory name and status indices in `fa-collector`. They move to `fa-core` (pure, no unsafe) and are re-exported
from their old paths, so callers and golden tests do not change. The UI reads the JSON files `fa check` writes in
`%LOCALAPPDATA%\FrameAutopsy\health`; the `health_checks` table stays unused, since `fa check` runs without admin and
cannot write the store.

**D-7 Decimation.** For N points and W pixel columns, keep min and max per column (plus first and last), so spikes
survive. O(N) per zoom change, cached per (range, width); recomputed only on pan, zoom or resize. Unit tests: peak
preserved, output length at most 2W+2, monotonic x. Benchmark with 100k and 1M points; target stays under one frame at
60 Hz (calibrate).

**D-8 Renderer.** eframe offers glow (OpenGL) and wgpu. Choice by measurement on the target machine: first-frame time
and working set for each. Optimus risk: the window may wake the RTX 3060 and cost power and memory (unverified); measure
which adapter is used and prefer the integrated one if it meets the budget.

**D-9 Accessibility.** Full keyboard navigation (tab order, arrow keys in lists and timeline, Enter to open, Esc to go
back). Incident markers use shape and label, not only colour; severities carry text. Contrast checked by eye on both
themes; egui's AccessKit support is used as available.

**D-10 Export.** Markdown and JSON, written to a user-chosen path, atomic write (temporary file then rename). JSON uses
plain numbers; Markdown uses `fr_num`. Exports contain recorded data only.

**D-11 Unsafe.** `fa-ui` has `#![forbid(unsafe_code)]`. This lot adds no unsafe. Any FFI would go in `fa-win` with a
catalog line first and an explanation checkpoint. None is planned.

**D-12 Session frametimes.** Per tracked game, a pre-sized `u32` nanosecond buffer (131 072 frames, 512 KiB, about 15
minutes at 144 FPS, calibrate) plus one spare. A block is handed to the worker when full, at the 10-minute summary or when
the game stops. It carries its start tick, so any drift from lost records stays inside a block and incident markers
(`trigger_ts`, same clock) align. A crash loses at most the current block. Whole-session lows are computed by feeding the
series to the existing `Accumulator`, because lows cannot be combined from 10-minute summaries. Rejected: a timeline
limited to incident windows (no overview of the session).

**D-13 Format version.** `PRAGMA user_version = 1`, set by the collector. Version 0 is upgraded in place (the `frames`
table is added, nothing is deleted); its unreadable records are reported one by one. A newer version is refused.

**D-14 Installation.** `fa install` copies `fa-ui.exe`. Windows locks a running executable, so install and uninstall stop
before any change while it is open. No Start menu shortcut in this lot.

## Risks / Trade-offs

- [WAL read-only fails for a standard user] -> spike first, fallback agreed with the user (D-2).
- [First frame over 300 ms or 60 MB] -> measured before extra views; renderer choice (D-8); lazy view construction.
- [Optimus wakes the dGPU] -> unverified; measure adapter and power; prefer integrated GPU.
- [100k+ points janky] -> decimation, cache, benchmark (D-7).
- [Frametime blocks cost CPU, memory or disk] -> size measured in group 1, CPU and memory after reinstall (the 1 % CPU
  target is already exceeded and revisited in lot 10).
- [Store and collector schema drift] -> the UI checks the format version (D-13) and shows "version incompatible".
- [Live view torn reads] -> seqlock reader with retry, checksum test inherited from lot 7.
- [UI open in game is distracting or heavy] -> repaint only on change, live view at 10 Hz at most; nothing required.
