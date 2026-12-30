# Proposal

## Why

Lots 5 to 8 produce sessions, incidents and health checks that only exist as rows in a store, JSON files and CLI text.
Decision D7 chose egui for an interface that starts instantly and stays light. This lot gives the user a place to read
what was recorded, outside games, and a read-only live view.

Read against the code (2026-12-22), the first plan could not work: the store keeps only aggregates per session, so there
was no series to draw. The user approved recording all frametimes and the other corrections below.

## What Changes

- **Collector and store:** every frametime of a tracked session is stored in blocks (new `frames` table), and the store
  gets a format version.
- New binary `fa-ui` (eframe, egui_plot), non-elevated, `#![forbid(unsafe_code)]`, French text with decimal commas.
- Views: sessions list, decimated session timeline, incident detail, health check report (read from the JSON files of
  `fa check`), live view (shared memory, read-only).
- Export of sessions and incidents as Markdown or JSON to a user-chosen path.
- Keyboard navigation and non-colour cues.
- `fa install` also copies `fa-ui.exe`.
- Spikes first (group 1): read-only access to the WAL store as a standard user, and stored size of the frametimes.

**Left out:** the proposals view (including `confirm` mode review) moves to lot 12 and the experiments view to lot 13,
with their data. Incident causes come with lot 10.

## Capabilities

### New Capabilities
- `dashboard`: the `fa-ui` binary, its views, read-only data access, behaviour during play, export, language,
  accessibility and installation.

### Modified Capabilities
- `incident-store`: session frametimes, format version, retention extended to the frametime blocks.

## Impact

- **Compliance.** `compliance.toml` is not changed: the frametimes come from the baseline observer that already feeds the
  summaries, no new source is read. `fa-ui` opens no handle on any process, shows performance data only, has no overlay,
  tray icon or notification, and never requests the foreground.
- **Catalog modules** (`docs/asm-unsafe-catalog.md`): none. No `unsafe` and no asm. SYNC-02 is consumed only.
- **Code:** new crate `fa-ui`; changes in `fa-collector`, `fa-storage`, `fa` (install) and `fa-core` (shared types moved
  from `fa-probe` and `fa-collector`, re-exported).
- **Dependencies:** `eframe`, `egui_plot` (versions current at lot start), `serde_json`.
- **Storage:** estimated 1 to 2 MB per hour at 144 FPS (unverified, measured in group 1), inside the 2 GB cap. `fa-ui`
  writes only exports and its preferences in `%LOCALAPPDATA%\FrameAutopsy\`.
- **Existing data:** nothing is deleted. Sessions recorded before this lot have no frametimes.
