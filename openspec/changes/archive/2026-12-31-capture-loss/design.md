# Design

## Context

The ETW callback decodes each event and pushes it to one of two rings of 65 536 slots: hot (`Present`, DPC/ISR, context
switch, disk) and cold (process, thread, image). The analysis thread drains both, then sleeps 20 ms. A full ring drops
the newest record, whatever its class.

**Likely cause of the overflow: packet delivery** (2026-12-30, `docs/decisions.md` section 5).
- The session leaves `FlushTimer` at 0, which means 1 second for a real-time session, and ETW delivers events when a buffer
  is flushed, not when it is written (Microsoft documentation).
- Live, with no play session, the event counter stays still for 0.5 to 1 s, then jumps by 20 000 to 45 000 in about 100 ms.
  In play (39 000 events/s on average) a one-second packet is close to the 65 536 slots, delivered faster than a consumer
  that wakes every 20 ms can drain it.
- In the store, holes on League of Legends and VALORANT often start about 1, 2 or 3 s apart.
- Fortnite switches more (median 754 per 10 ms against 419 on League of Legends) and loses less: its buffers probably fill
  before the second, hence smaller packets. This is a hypothesis.

A synthetic packet reproduces the drop (group 1). Not proven: that it is the cause in real play, and how much ETW loses by itself (the collector never read it).

## Goals / Non-Goals

**Goals:** no frame event dropped in normal play; every loss counted and visible; no frame measured across a known drop;
doubtful incidents recognisable; lower CPU cost without losing data.

**Non-Goals:** proving which old incidents are false; recovering lost events; diagnosing causes; surviving an analysis
thread blocked for longer than the reserve of ETW.

## Decisions

**D-1 Wait instead of dropping.** On a full ring the callback sleeps 1 ms and retries, up to 500 ms (calibrate). Meanwhile
ETW stores new events in its buffers (up to 64 of 128 KiB, 8 MiB). Order is preserved, nothing is copied, no memory is added.
- After a timeout the record is dropped, and the following ones are dropped without waiting until a push succeeds: a dead
  consumer costs one wait, not one per event.
- A stop flag ends the wait at once. It is set before the session is closed, because closing waits for the callback.
- The blocked thread is our own ETW consumer thread, never a game or a provider.

Rejected for now: a third ring for frame events merged by timestamp. It protects frames even when kernel events overflow,
but needs a merge, relies on an order ETW does not guarantee, and leaves the kernel activity with holes. **It is the
fallback** if real play still drops frame events. A larger ring only moves the limit; a shorter flush only shrinks packets.

**D-2 A dropped frame event leaves a marker in the stream.** The producer knows the class of what it drops. After dropping a
frame event it pushes a `FramesLost` record before the next record that fits. The extractor then forgets the previous
present of every swap chain, which costs one frame per chain: the lost event may belong to any of them. A counter alone
would not say where to cut. A gap in the timeline is honest, a 200 ms frame that never existed is not.
Losses inside ETW are counted only. ETW can announce them with `RT_LostEvent`, but whether it gives a usable position is
unverified: look at it only if real play shows such losses.

**D-3 Timestamps that go backwards.** `ProcessTrace` tries to deliver in order and does not guarantee it. Today an earlier
timestamp replaces the reference of the swap chain, so the next frame is too long. The extractor keeps the latest
timestamp and still makes no frame from the earlier one.

**D-4 Uncertain incidents are computed, not stored.** `fa-core` gets a pure function on the stored 10 ms slices: uncertain
when a slice at least half covered by the long frame has fewer than 5 % (calibrate) of the median context switches of the
incident. It covers old records and needs no format change.
- The long frame is the one that opened the incident or the longest one, which the views show as "pire image". On the real
  store the second rule adds many incidents, because the longest frame of the 12 s window is often another one.
- Threshold (measured on the opening frame only): going from 5 % to 20 % barely changes League of Legends (139 to 145) and VALORANT (138 to 147) but takes
  Fortnite from 24 to 144, so a higher value would label incidents that are probably real. It is checked against a false
  stutter built on purpose (events removed from a clean stream) and a real one.
- Limits, stated in the UI text: a real system-wide freeze looks the same, and a frame under about 20 ms may cover no full
  slice. The wording is therefore "mesure incertaine", never "faux".
- The stored session figures (stutter count, 1 % low) include these frames and are not recomputed: a session with at least
  one uncertain incident shows a warning next to them, with the number of uncertain incidents.

**D-5 CPU: measured in group 1** (`docs/decisions.md` section 5). Our own work is about 50 ns per event, 0.2 % of a logical
CPU at 39 000 events/s; the check every 2 s costs about 0.4 %, nearly all of it the process list (7.3 to 8.3 ms).
1. The process list is read again only when a process started or stopped since the last check, or after 30 s; the windows
   and the matrix (cheap) are still read every 2 s. Without observation there are no process events: the list is read
   every 2 s as today. A change of the ETW loss counters also forces a read. A game that starts is seen up to about one
   second later than before, because its process event travels in an ETW packet.
2. The thread attribution is **kept**: removing it saves 0.06 %, under the 5 % bar, and lot 10 needs it. Its known cost is
   15 to 18 ns per context switch.
3. About 1.9 % out of 2.5 % is not explained by our code. The hypothesis is the work of `ProcessTrace` itself, so the CPU
   time of the ETW thread is published. The play session tells which part can still be cut.
1 % was still missed in play (LoL 1.4 %, Fortnite 2.7 %): the user set the target to 3 % on 2026-12-31.

**D-6 Late consumer.** The longest wait of the callback shows it. If it exceeds 100 ms in real play, the slow work of the
analysis loop (process and window lists, log writes) moves to another thread. Raising the thread priority is the last
resort: it competes with the game.
Revised by the user on 2026-12-31: the scheduled task ran at priority 7 (below normal), and the two holes left came with a
saturated CPU. It goes to 6 (normal) first, because another thread of the same process would starve too. Nothing goes above
normal. If frames are still lost, the slow work moves as planned.
Result of the second session (2026-12-31): 980 frames lost at priority 6 with the total CPU at 76 % at most. The task goes
back to 7 and the slow work moves: a survey thread reads the matrix file, lists processes and windows and writes the
log lines of the analysis thread, which never waits for it (bounded channels, `try_send`). If the survey thread dies, the
observation stops: nobody checks the matrix any more. `pace.rs` logs any gap over 250 ms between two drains with its
longest step, so that the next loss names its cause: a step of ours, or `sleep` when the thread was not scheduled.
Result of the third session (2026-12-31): losses only while the game loads or closes, with every CPU at 95 to 100 % and
`sleep` as the longest step (up to 2.5 s). The user agreed to a hot ring of 2^18 records (8 MiB, 6 more than before), about
2.7 s at 97 000 events/s, instead of a higher priority. The longest gap was 4.2 s: a loss while loading stays possible,
counted and marked.
Result of the fourth session (2026-12-31): no loss in the rings, 4.8 million events lost inside ETW, whose thread starved
too, and no marker for them. The user agreed to three changes: (1) `RT_LostEvent` (events 32 and 33) leaves the
`FramesLost` marker; Microsoft documents that it is delivered before the events of the buffer, but not that a session out
of buffers sends it, so the log pairs each rise of the ETW counters with the number of notices; (2) up to 256 ETW buffers
(32 MiB) instead of 64; (3) a hot ring of 2^17 records (4 MiB), because the private memory peaked at 51 MiB.

**D-7 Status slot.** All 16 words are used. The slot grows to 24 words with new ones for frame drops, ETW losses (events,
buffers), the longest wait and the CPU of the ETW thread. The layout `VERSION` goes up with it, so an old reader fails with `BadVersion`; `fa-ui`
then says that the versions differ instead of "collector stopped".

## Risks / Trade-offs

- [The wait fills the ETW buffers, which then lose events of every class] -> ETW losses are read and shown; fallback of D-1.
- [The wait blocks the shutdown] -> bounded, plus the stop flag; test with a consumer that never drains.
- [The wait hides a slow consumer] -> the longest wait is published.
- [The packet hypothesis is wrong] -> a synthetic packet reproduces the drop first; the play session confirms or refutes.
- [CPU numbers vary with the scene] -> compare cost per event, not only the percentage.
- [Uncertain flag hides real freezes] -> incidents stay listed and counted, only labelled.

## Migration Plan

`fa install` replaces the three binaries together. Rollback: reinstall the previous build; the store is untouched.

## Open Questions

- Share of losses inside ETW, and whether the wait is enough on League of Legends and VALORANT: task 5.1.
