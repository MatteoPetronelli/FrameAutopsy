# Tasks

## 1. Measure first

- [x] 1.1 Estimate from the store how many incidents cover a hole in the kernel events (`fa-ui` example `loss_scan`, read-only).
- [x] 1.2 Measure the shape of the holes and the arrival of events (`fa-ui` example `hole_shape`, `fa collector status`); log it in `docs/decisions.md` section 5.
- [x] 1.3 Reproduce the drop with a synthetic one-second packet and a consumer that wakes every 20 ms; the test fails on the current code.
- [x] 1.4 Bench the cost per event of decode, ring, thread lookup and window update, and the fixed cost of the 2 s check; verify over 3 runs.
- [x] 1.5 Log the results in `docs/decisions.md` section 5, adjust this design if they contradict it, remove the throwaway examples, run the gate.

## 2. No false frame

- [x] 2.1 Wait on a full ring, bounded and stoppable (D-1); verify that the packet of 1.3 loses nothing, that a dead consumer costs one wait and does not block the shutdown, and that nothing is allocated.
- [x] 2.2 Count drops per class and the longest wait; verify with a stalled consumer.
- [x] 2.3 Push the `FramesLost` marker and reset the chains on it; verify that no frame spans the gap, and by mutation.
- [x] 2.4 Keep the latest timestamp when one goes backwards; verify that the following frame has the right length, and by mutation.
- [x] 2.5 Run the gate and verify it is green.

## 3. Losses visible

- [ ] 3.1 Read the ETW losses in the collector; grow the status slot, raise the layout version, show losses per class, the longest wait and the CPU of the ETW thread in `fa collector status`, `fa capture` and the live view; verify with tests, including a reader of the old layout.
- [ ] 3.2 Add the hole detection to `fa-core`; verify with a false stutter built by removing events, a real one, and by mutation of the threshold.
- [ ] 3.3 Show "mesure incertaine" in the session timeline, incident list, incident detail and exports, with a cue other than colour, and the warning on the figures of the session; verify with golden files and on the real store.
- [ ] 3.4 Run the gate and verify it is green.

## 4. CPU cost

- [ ] 4.1 Read the process list only when a process started or stopped, or after 30 s (D-5); verify with tests that a game that starts, or whose window appears late, is still found.
- [ ] 4.2 Measure the gain and log it; keep only a cut that wins at least 5 %.
- [ ] 4.3 Run the gate and verify it is green.

## 5. Done criteria

- [ ] 5.1 (user) Install, then play 20 minutes of League of Legends or VALORANT and 30 minutes of Fortnite.
- [ ] 5.2 Verify 0 frame event dropped, read the ETW losses and the longest wait, and compare CPU, cost per event and uncertain incidents with the values before; log them in `docs/decisions.md` section 5.
- [ ] 5.3 If frames are still lost, apply D-6 or the third ring of D-1 after the user's agreement, then ask for a second session.
- [ ] 5.4 If the CPU average is still over 1 %, propose a recalibrated target to the user with the numbers.
- [ ] 5.5 Align `specifications.md`, `roadmap.md` and `docs/architecture.md`; run `openspec validate capture-loss --strict` and the gate.
