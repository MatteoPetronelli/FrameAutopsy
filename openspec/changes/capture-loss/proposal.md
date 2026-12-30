# Proposal

## Why

Eight days of real play (lot 9) showed two defects of the capture path, both to settle before causes are diagnosed:

- **Frames can be lost.** `Present` events share one ring with context switches, about 94 % of the traffic. Over 3 h of
  play 1.1 % of the hot events were dropped. A lost `Present` lengthens the next frame: a false stutter, a false incident.
  A read-only scan of the user's 10 622 readable incidents found 301 (2.8 %) whose long frame covers a slice almost empty
  of context switches: 0.3 % on Fortnite, 15.8 % on League of Legends, 14.5 % on VALORANT. This is an estimate: a hole
  proves that events are missing, not that the stutter is false, and a lone lost `Present` leaves no visible hole.
- **CPU over budget.** The collector uses 2.5 % of one logical CPU with Fortnite, for a 1 % target.

## What Changes

- Frame events get their own ring, so a flood of kernel events can no longer evict them.
- Drops are counted per class, and the events lost by ETW itself, never shown by the collector so far, are reported too.
- When a frame event is known to be lost, the next frame is not measured across the gap.
- An incident whose long frame covers a hole in the kernel events is shown as uncertain in `fa-ui` and in the exports.
  It is computed when reading, so it covers existing incidents, and nothing is deleted.
- The per-event cost is profiled, then reduced: first by not attributing context switches to threads while the in-game
  probes are off (nothing else reads the result). The 1 % target is then met or recalibrated with the user.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `etw-capture`: loss accounting per class, frame events isolated from kernel events.
- `collector-ipc`: losses in the status, CPU budget measured on real play.
- `incident-store`: uncertain incidents.

## Impact

- `fa-capture` (`capture`, `decode`, `frames`), `fa-collector` (`run`, `analysis`), `fa-core` (`status`, hole detection),
  `fa-ui` and its exports, `fa` (`fa capture`, `fa collector status`). `fa-win::etw` may expose existing loss counters.
- No new dependency. Store format unchanged. The status slot grows: collector, `fa` and `fa-ui` are reinstalled together.
- **Compliance**: `compliance.toml` unchanged. Same ETW session, same providers, no new event class, no handle on any
  process, nothing read from or written to a game. In-game probes stay off.
- **Catalog**: SYNC-01 reused as is, SYNC-02 slot size changed, WIN-01 unchanged unless a session parameter moves. No new
  `unsafe` block is expected; one that appears gets its French checkpoint.
- Out of scope: cause rules, new event classes, dropping context switches (lot 10 needs them to name who took the CPU).
