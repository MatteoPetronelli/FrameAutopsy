# Proposal

## Why

Eight days of real play (lot 9) showed two defects of the capture path, both to settle before causes are diagnosed:

- **Frames can be lost.** `Present` events share one ring with context switches, about 94 % of the traffic. Over 3 h of
  play 1.1 % of the hot events were dropped. A lost `Present` lengthens the next frame: a false stutter, a false incident.
  A read-only scan of the user's 10 622 readable incidents found 301 (2.8 %) whose long frame covers a slice almost empty
  of context switches: 0.3 % on Fortnite, 15.8 % on League of Legends, 14.5 % on VALORANT. This is an estimate: a hole
  proves that events are missing, not that the stutter is false, and a lone lost `Present` leaves no visible hole.
- **CPU over budget.** The collector uses 2.5 % of one logical CPU with Fortnite, for a 1 % target.

The likely cause of the drops is the delivery of ETW itself: buffers are flushed at least once a second, so events arrive
in packets of tens of thousands, close to the size of the ring (`design.md`, Context).

## What Changes

- When a ring is full, the ETW callback waits for the consumer, for a bounded time, instead of dropping at once. ETW keeps
  the following events in its own buffers meanwhile.
- Drops are counted per class, and the events lost by ETW itself, never shown by the collector so far, are reported too.
- A dropped frame event leaves a marker in the stream: the next frame is not measured across the gap.
- A timestamp that goes backwards no longer lengthens the following frame.
- An incident whose long frame covers a hole in the kernel events is shown as uncertain in `fa-ui` and in the exports,
  and a session that contains some carries a warning on its stutter count and 1 % low.
  It is computed when reading, so it covers existing incidents, and nothing is deleted.
- The per-event cost and the fixed cost of the loop are measured, then reduced: the process list is no longer read every
  2 s when no process started or stopped. The 1 % target is then met or recalibrated with the user.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `etw-capture`: loss accounting per class, bounded wait on a full ring, no frame across a known loss.
- `collector-ipc`: losses in the status, CPU budget measured on real play.
- `incident-store`: uncertain incidents.
- `lockfree-transport`: `push` still never blocks; the ETW callback, its caller, now may.

## Impact

- `fa-capture` (`capture`, `record`, `frames`), `fa-collector` (`run`, `analysis`), `fa-core` (`status`, hole detection),
  `fa-sync` (status slot size and layout version), `fa-ui` and its exports, `fa` (`fa capture`, `fa collector status`).
- No new dependency. Store format unchanged. The status slot grows: collector, `fa` and `fa-ui` are reinstalled together.
- **Compliance**: `compliance.toml` unchanged. Same ETW session, same providers, no new event class, no handle on any
  process, nothing read from or written to a game. The wait blocks only our own ETW consumer thread. In-game probes stay off.
- **Catalog**: SYNC-01 reused as is, SYNC-02 slot size changed, WIN-01 unchanged. No new `unsafe` block is expected; one
  that appears gets its French checkpoint.
- Out of scope: cause rules, new event classes, dropping context switches (lot 10 needs them to name who took the CPU).
