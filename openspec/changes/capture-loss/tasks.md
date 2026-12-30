# Tasks

## 1. Measure first

- [x] 1.1 Estimate from the store how many incidents cover a hole in the kernel events (`fa-ui` example `loss_scan`, read-only).
- [ ] 1.2 Count drops per class, ETW losses, fullest ring level and longest pause of the analysis thread, and log them every minute; verify with a synthetic flood.
- [ ] 1.3 Bench the cost per event of decode, ring, thread lookup and window update on a synthetic stream; verify over 3 runs.
- [ ] 1.4 (user) Install the instrumented build and play 20 minutes of League of Legends or VALORANT, then Fortnite.
- [ ] 1.5 Log the cause of the overflow and the cost split in `docs/decisions.md` section 5, adjust this design if they contradict it, remove the spike, run the gate.

## 2. No false frame

- [ ] 2.1 Give frame events their own ring; verify that a flood filling the hot ring loses no frame event.
- [ ] 2.2 Merge the two streams by timestamp without allocating; verify with a property test and the counting allocator.
- [ ] 2.3 Break the frame chain on a known frame loss; verify that no frame spans the gap, and by mutation.
- [ ] 2.4 Fix the late consumer if 1.5 shows one (D-6); verify with the longest pause.
- [ ] 2.5 Run the gate and verify it is green.

## 3. Losses visible

- [ ] 3.1 Grow the status slot and show losses per class in `fa collector status`, `fa capture` and the live view; verify with tests, including a reader of the old layout.
- [ ] 3.2 Add the hole detection to `fa-core`; verify with incidents built with and without a hole, and by mutation of the threshold.
- [ ] 3.3 Show "mesure incertaine" in the session timeline, incident list, incident detail and exports, with a cue other than colour; verify with golden files and on the real store.
- [ ] 3.4 Run the gate and verify it is green.

## 4. CPU cost

- [ ] 4.1 Skip the thread attribution while the probes are off; verify that the probe CPU choice is unchanged when they are on.
- [ ] 4.2 Apply the cuts of D-5 one at a time, keeping only those that win at least 5 %; log each number.
- [ ] 4.3 Run the gate and verify it is green.

## 5. Done criteria

- [ ] 5.1 (user) Install and play 30 minutes of Fortnite, then League of Legends or VALORANT.
- [ ] 5.2 Verify 0 frame event dropped, and compare CPU, cost per event and uncertain incidents with the values before; log them in `docs/decisions.md` section 5.
- [ ] 5.3 If the CPU average is still over 1 %, propose a recalibrated target to the user with the numbers.
- [ ] 5.4 Align `specifications.md`, `roadmap.md` and `docs/architecture.md`; run `openspec validate capture-loss --strict` and the gate.
