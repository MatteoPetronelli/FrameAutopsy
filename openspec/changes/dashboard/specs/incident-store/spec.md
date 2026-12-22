## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: Storage and retention
Records SHALL be stored as MessagePack + zstd blobs in SQLite (WAL) at `%ProgramData%\FrameAutopsy\store.db` with tables `sessions`, `frames`, `incidents`, `probes`, `health_checks`, `experiments`. Retention SHALL be 30 rolling days AND 2 GB (oldest first), configurable.

#### Scenario: Cap reached
- **WHEN** the store exceeds 2 GB
- **THEN** the oldest incidents and frametime blocks are deleted, by date, until it is under the cap

#### Scenario: Age limit
- **WHEN** an incident or a frametime block is older than 30 days
- **THEN** it is deleted even if the store is under 2 GB
