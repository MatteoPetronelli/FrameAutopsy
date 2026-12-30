# Design

## Context

The ETW callback decodes each event and pushes it to one of two rings of 65 536 slots: hot (`Present`, DPC/ISR, context
switch, disk) and cold (process, thread, image). The analysis thread drains both, then sleeps 20 ms. A full ring drops
the newest record, whatever its class. At the measured average (438 M events in 11 325 s, 39 000/s) the ring holds more than one second, so
losses come from bursts or from a late consumer. **Which one is not known**: group 1 measures it.

## Goals / Non-Goals

**Goals:** no frame event lost to kernel traffic; every loss counted and visible; doubtful incidents recognisable; lower
CPU cost without losing data.

**Non-Goals:** proving which old incidents are false; recovering lost events; diagnosing causes.

## Decisions

**D-1 A third ring for frame events** (`Present`, `DxgPresent`), 8 192 slots: several seconds even at 1 000 FPS.
Alternatives: a larger shared ring (only moves the limit and costs cache), dropping the oldest record (the producer would
have to touch the consumer index of an SPSC ring), reserving slots of the hot ring for frames (custom ring logic to
re-verify under Miri). Memory cost: under 1 MiB.

**D-2 Merge by timestamp when draining.** The trigger copies the last 10 s of kernel activity, so a frame must be
processed after the events that precede it. The consumer keeps one pending frame record and handles it before the first
hot record with a later timestamp. When the hot ring is empty, pending frames are handled. No allocation.

**D-3 A known loss breaks the frame chain.** When the frame ring drops, the frame extractor forgets its previous
`Present` for every swap chain: the next frame starts a chain instead of spanning the gap. A gap of the session timeline
is honest, a 200 ms frame that never existed is not. Loss inside ETW has no per-event position: it is counted only.

**D-4 Uncertain incidents are computed, not stored.** `fa-core` gets a pure function on the stored 10 ms slices: uncertain
when a slice at least half covered by the long frame has fewer than 5 % (calibrate) of the median context switches of the
incident. It covers old records and needs no format change. Limits, stated in the UI text: a real system-wide freeze looks
the same, and a frame under about 20 ms may cover no full slice. The wording is therefore "mesure incertaine", never "faux".

**D-5 CPU: measure, then cut in this order**, stopping when the target is met:
1. skip the thread lookup and CPU accounting of context switches while the probes are off (`probe_mask` is the only reader);
2. fix what the profile shows (candidates: SipHash in `ThreadMap`, two lookups per event, per-tracker update);
3. longer sleep between drains, only if the rings keep a margin of 4x over the largest burst seen.
Lot 10 will need the thread lookup during a game: its cost is measured with and without, so that lot 10 starts from a
known number. If 1 % is still missed, the value is recalibrated by the user, not by us.

**D-6 Late consumer.** If group 1 shows long pauses of the analysis thread, the slow work found in its loop (process and
window lists every 2 s, log writes) moves to another thread. Raising the thread priority is the last resort: it competes
with the game.

**D-7 Status slot.** All 16 words are used. The slot grows to 24 words with new ones for frame drops, ETW losses, the
fullest ring level and the longest pause. The layout check already refuses a mismatched reader.

## Risks / Trade-offs

- [Frame and kernel order wrong after the merge] -> property test: any interleaving gives the same result as one sorted stream.
- [Bursts seen only in real games] -> the user plays with an instrumented collector; a synthetic flood reproduces it in tests.
- [CPU numbers vary with the scene] -> compare cost per event, not only the percentage; same game, alternating builds.
- [Uncertain flag hides real freezes] -> incidents stay listed and counted, only labelled.

## Migration Plan

`fa install` replaces the three binaries together. Rollback: reinstall the previous build; the store is untouched.

## Open Questions

- Cause of the overflow (burst or late consumer), and share of losses inside ETW: group 1.
