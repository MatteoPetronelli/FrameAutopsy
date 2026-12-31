# incident-store Specification

## Purpose
Keep the recent past in memory, freeze it around each stutter, compress it and store it with bounded disk usage (30 days and 2 GB), with a per-session summary and in-game probe sampling that never perturbs the game. Frame timestamps are stored as plain deltas: a delta-of-delta stage saved 3 % of real records, under the 5 % bar.

## Requirements

### Requirement: In-memory window
`fa-core` SHALL keep the last 10 s of frames, events (aggregated per series) and probe samples per tracked game in a bounded, pre-sized ring (const generics). No raw continuous kernel trace SHALL be persisted. The hot path SHALL NOT allocate.

#### Scenario: Window bounded
- **WHEN** a game runs for 30 minutes
- **THEN** the ring holds only the last 10 s, the hot path performs zero allocations under the counting allocator and no raw trace file exists on disk

### Requirement: Stutter trigger
A frame SHALL trigger an incident when its frametime exceeds 2x the rolling median of the last second AND the median + 4 ms (calibrate). Incidents closer than 1 s SHALL coalesce.

#### Scenario: Spike at 144 FPS
- **WHEN** the median is 6.9 ms and a frame takes 20 ms
- **THEN** one incident fires, and a second spike 0.5 s later joins it

#### Scenario: Small deviation
- **WHEN** the median is 6.9 ms and a frame takes 12 ms
- **THEN** no incident fires

### Requirement: Snapshot content
An incident SHALL hold the window from -10 s to +2 s around the trigger: frames, event series, probe samples, a process table (names and PIDs, no handles) and system state (power source, probe clock). The pre-trigger 10 s SHALL be copied at trigger time into a pre-sized slot and the next 2 s appended, without hot-path allocation.

#### Scenario: Snapshot span
- **WHEN** a trigger fires at time T
- **THEN** the stored snapshot covers T-10 s to T+2 s, even if the ring has wrapped since, and the copy allocates nothing

#### Scenario: Slot pool exhausted
- **WHEN** all snapshot slots are in use and a new incident fires
- **THEN** the incident is dropped and counted, and nothing is allocated

### Requirement: Timestamp codec
The codec stage (delta-of-delta + zigzag + varint or Stream VByte, then zstd) SHALL be measured against zstd alone and delta + zstd on real snapshots before any codec code is written, and SHALL ship only if it saves at least 5 % of stored bytes over delta + zstd. A throughput-only win SHALL NOT justify it.

#### Scenario: Codec measured first
- **WHEN** lot 8 starts
- **THEN** a recorded comparison on real snapshots exists before any codec is written, and a stage that does not beat delta + zstd by 5 % is not shipped

### Requirement: Storage and retention
Records SHALL be stored as MessagePack + zstd blobs in SQLite (WAL) at `%ProgramData%\FrameAutopsy\store.db` with tables `sessions`, `frames`, `incidents`, `probes`, `health_checks`, `experiments`. Retention SHALL be 30 rolling days AND 2 GB (oldest first), configurable.

#### Scenario: Cap reached
- **WHEN** the store exceeds 2 GB
- **THEN** the oldest incidents and frametime blocks are deleted, by date, until it is under the cap

#### Scenario: Age limit
- **WHEN** an incident or a frametime block is older than 30 days
- **THEN** it is deleted even if the store is under 2 GB

### Requirement: Session summary
Each game session SHALL record average FPS, 1 % low, 0.1 % low, P99 frametime and stutter count per 10 minutes.

#### Scenario: Summary fixture
- **WHEN** a 10-minute fixture with known frametimes ends
- **THEN** the recorded values match the known average FPS, 1 % low, 0.1 % low, P99 and stutter count

### Requirement: In-game probe sampling
During a game, the collector SHALL run probes only on logical CPUs hosting none of the game's hot threads (inferred from ETW context switches, never a process handle) and whose SMT sibling is not busy, with an average duty cycle of at most 0.01 % per CPU (calibrate), and store the samples in the window and in snapshots.

#### Scenario: Busy SMT sibling
- **WHEN** the SMT sibling of a candidate CPU is busy
- **THEN** that CPU is not probed, because the frequency probe reads about 9 % low there

#### Scenario: Duty cycle
- **WHEN** the frequency probe runs on an eligible CPU
- **THEN** it takes at most about 2 samples per second (50 us each), staying within 0.01 % duty

### Requirement: In-game probe opt-in
In-game probes SHALL run only when an opt-in in the admin-only collector config enables them; it SHALL be off by default, and SHALL NOT override a `forbidden` O4.

#### Scenario: Default install
- **WHEN** a game runs and the opt-in was never set
- **THEN** no in-game probe sample is taken

### Requirement: Collector records incidents
The collector SHALL store each incident and session summary through a worker, without allocating on the hot path, and SHALL publish the stored and dropped incident counts in its status.

#### Scenario: Stall under the installed collector
- **WHEN** the Lab injects a stall while the collector runs
- **THEN** an incident appears in `store.db` and the status counts it

### Requirement: Session frametimes
The collector SHALL store every frametime of a tracked session in blocks, each with its session, start time, start tick
and tick rate. The hot path SHALL only append to a pre-sized buffer, without allocating; a worker encodes and stores the
block.

#### Scenario: Full session recorded
- **WHEN** a tracked session ends
- **THEN** the stored blocks hold as many frames as the summaries of that session, minus the frames counted as dropped

#### Scenario: Block handed over
- **WHEN** the buffer is full, 10 minutes have passed or the game stops
- **THEN** the block goes to the worker, a spare buffer takes over and the hot path allocates nothing

#### Scenario: No spare buffer
- **WHEN** a block is due and the worker still holds the spare buffer
- **THEN** the lost frames are counted and logged, and the hot path neither blocks nor allocates

### Requirement: Store format version
The store SHALL carry a format version (`PRAGMA user_version`), written only by the collector. Readers SHALL check it
before reading any record.

#### Scenario: Store from before the version
- **WHEN** the collector opens a store with version 0
- **THEN** it adds what is missing, sets the current version and deletes no record

#### Scenario: Newer store
- **WHEN** a build opens a store whose version is newer than its own
- **THEN** it reads and writes no record and reports the incompatible version

#### Scenario: One unreadable record
- **WHEN** one record of a list cannot be decoded
- **THEN** it is reported as unreadable and the other records are still returned

### Requirement: Uncertain incidents
An incident whose long frame (the one that opened it, or its longest one) covers a hole in the recorded kernel activity SHALL be shown as uncertain. It SHALL stay stored, listed and counted. A hole is a 10 ms slice with under 5 % of the incident's median context switches (calibrate).

#### Scenario: Hole under the long frame
- **WHEN** a slice at least half covered by the long frame is a hole
- **THEN** the views and the exports label the incident "mesure incertaine", with a cue other than colour

#### Scenario: Hole elsewhere
- **WHEN** the only holes are outside the long frame
- **THEN** the incident is not labelled

#### Scenario: Incident recorded before this change
- **WHEN** an incident stored by an earlier build is read
- **THEN** the same rule applies, without any change to the stored record

#### Scenario: Session with uncertain incidents
- **WHEN** a session contains at least one uncertain incident
- **THEN** its view and its export warn, next to the stutter count and the 1 % low, that these figures may include false frames, with the number of uncertain incidents
