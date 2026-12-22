# Tasks

Gate = `powershell -File scripts/gate.ps1` (headers, fmt, clippy -D warnings, test --workspace, miri, graphify update).
Each group below ends with it, green.

## 1. Catalog and dependencies

- [x] 1.1 Update SIMD-01 in `docs/asm-unsafe-catalog.md` (metric: compressed bytes, reference "delta + zstd", conditional); verify the line is present with "pending".
- [x] 1.2 Create `fa-storage` (`#![forbid(unsafe_code)]`) and add `rusqlite` (bundled), `rmp-serde`, `zstd`, `serde`; verify `cargo build --workspace` succeeds.
- [x] 1.3 Run the gate and verify it is green.

## 2. Codec measurement (before any codec)

- [x] 2.1 Extract real snapshots from lot 5 captures (admin terminal, user runs the capture) as test data under the size limit; verify at least 5 snapshots of 12 s exist.
- [x] 2.2 Measure compressed bytes and time for zstd alone, delta + zstd, delta-of-delta + zigzag + scalar varint + zstd; verify the table is pasted in SIMD-01 with date and commit.
- [x] 2.3 Decide: a stage ships only with at least 5 % fewer bytes than delta + zstd; verify the verdict is written in the catalog and group 7 is marked skipped if not.
- [x] 2.4 Measure the collector CPU cost per event class (admin terminal, user runs it); verify `docs/decisions.md` section 5 records which events the storage keeps and what dropping the others saves against the 1 % target.
- [x] 2.5 Run the gate and verify it is green.

## 3. Window, trigger, snapshot (`fa-core`)

- [x] 3.1 Implement the const-generic window ring (frames, aggregated series, probe samples); verify with tests for wrap-around and the 10 s span.
- [x] 3.2 Implement the trigger (2 x median and median + 4 ms, 1 s coalescing); verify with fixture tests at 144 FPS and 30 FPS and mutation checks on each term (`mutation-verified-testing`).
- [x] 3.3 Implement the snapshot pool (copy pre-trigger 10 s, append 2 s, drop and count when exhausted); verify a test shows -10 s to +2 s content and a test for pool exhaustion.
- [x] 3.4 Prove the hot path allocates nothing with `fa_sync::counting::assert_no_alloc` (feature `test-support`) around push, trigger and slot copy; verify the test passes.
- [x] 3.5 Run the gate and verify it is green.

## 4. Storage (`fa-storage`)

- [x] 4.1 Implement schema, WAL, MessagePack + zstd blobs, insert and list; verify a round-trip test on a snapshot.
- [x] 4.2 Implement retention (30 days AND 2 GB, oldest first, incremental vacuum); verify with a cap test using synthetic incidents and one full 2 GB run, size measured db + WAL.
- [x] 4.3 Implement the session summary (avg FPS, 1 % low, 0.1 % low, P99, stutter count per 10 min); verify against fixtures with known values.
- [x] 4.4 Verify no raw continuous trace is written: a test lists the files in the store folder after a run.
- [x] 4.5 Run the gate and verify it is green.

## 5. In-game probe sampling

- [x] 5.0 Build the thread to process map from ETW thread start/rundown events (verify first that the session delivers them); verify with decoder and map tests, including thread id reuse.
- [x] 5.1 Implement the CPU choice (no game hot thread, SMT sibling not busy) as a pure function; verify with unit tests on SMT, non-SMT and hybrid fixtures and mutation checks on the sibling rule.
- [x] 5.2 Implement the schedule capping the duty cycle (at most 0.01 % per CPU, about 2 frequency samples per second); verify with a test of the budget arithmetic.
- [x] 5.3 Measure the real duty cycle in a Lab run (admin terminal, user runs it); verify at most 0.01 % per CPU and log the value in `docs/decisions.md` section 5.
- [x] 5.4 Gate sampling behind an opt-in in the admin-only collector config, off by default; verify with a test that no sample is taken without it, or when O4 is `forbidden`.
- [x] 5.5 Run the gate and verify it is green.

## 6. Collector integration

- [x] 6.1 Wire window, trigger and snapshot pool into the `fa-collector` analysis path, and a worker that compresses, stores, summarizes and applies retention; verify the hot path still allocates nothing under the counting allocator.
- [x] 6.2 Publish stored and dropped incident counts in the status; verify `fa collector status` shows them.
- [x] 6.3 Verify on the installed collector (user runs `fa install`, then a Lab scenario with injected stalls, admin terminal) that incidents and a session summary reach `store.db`; log drops and own CPU in `docs/decisions.md` section 5.
- [x] 6.4 Run the gate and verify it is green.

## 7. Conditional codec (only if task 2.3 says it ships)

- [x] 7.1 (skipped on real incidents: 3.2 % of the record, under 5 %, task 4.1) Implement delta-of-delta + zigzag + scalar varint in safe Rust; verify a round-trip property test (`property-based-testing`).
- [x] 7.2 (skipped: SIMD-01 not written, task 2.3) Implement Stream VByte `pshufb` intrinsics in `fa-asm` with `FA_FORCE_SCALAR=1` fallback; verify parity with the scalar reference and a recorded bench.
- [x] 7.3 (skipped: SIMD-01 not written, task 2.3) Write the asm candidate only if intrinsics lose; verify parity and a bench; delete the loser if the win is under 5 %.
- [x] 7.4 (skipped: SIMD-01 not written, task 2.3) Explanation checkpoint (French) for each new unsafe/asm block; verify the user answered "compris".
- [x] 7.5 Run the gate and verify it is green.

## 8. Closing

- [x] 8.1 Log calibrated values in `docs/decisions.md` section 5 and note the read-only WAL risk for lot 9 in `handoff.md`; verify the entries exist.
- [x] 8.2 Run `openspec validate incident-store --strict` and the gate; verify both are green.

## Workflow follow-up

- The user reruns the anti-cheat test with in-game probes enabled (only the user runs it). Until it passes, the opt-in stays off.
- Archive the change after the user validates the results and the branch is merged (`openspec-archive-change`).
