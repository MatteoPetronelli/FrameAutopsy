## MODIFIED Requirements

### Requirement: Loss accounting
Events and buffers lost by ETW, and records dropped by each transport ring, SHALL be counted separately and shown.

#### Scenario: Losses shown
- **WHEN** ETW reports lost buffers or events, or the transport drops records
- **THEN** each count is incremented and shown by `fa capture` and `fa collector status`

#### Scenario: Frame loss told apart
- **WHEN** frame records and kernel activity records are dropped
- **THEN** the two counts are reported separately

#### Scenario: Late consumer visible
- **WHEN** the ETW callback had to wait for the consumer
- **THEN** the longest wait is shown by `fa capture` and `fa collector status`

#### Scenario: Late analysis named
- **WHEN** the collector leaves its rings undrained for 250 ms or more (calibrate) while it observes
- **THEN** its log gives the length of the gap and the longest step in it

## ADDED Requirements

### Requirement: Bounded wait on a full ring
When a transport ring is full, the ETW callback SHALL wait for the consumer up to 500 ms (calibrate) before it drops a record. The wait SHALL NOT allocate and SHALL NOT block the shutdown.

#### Scenario: One-second packet
- **WHEN** ETW delivers at once more events than a ring holds and the consumer keeps draining
- **THEN** no record is dropped and the order of the records is unchanged

#### Scenario: Consumer stopped
- **WHEN** the consumer no longer drains
- **THEN** the callback waits once, then drops and counts records without waiting until a push succeeds

#### Scenario: Shutdown during a wait
- **WHEN** the session is stopped while the callback waits
- **THEN** the wait ends at once and the session closes

### Requirement: No frame across a known loss
A frame event dropped by the transport, or a loss that ETW announces, SHALL never produce a measured frame that spans the loss.

#### Scenario: Loss inside ETW
- **WHEN** ETW announces lost events or lost buffers in the event stream
- **THEN** the next frame of every swap chain starts a new chain, and no frametime is recorded across the loss

#### Scenario: Frame event dropped
- **WHEN** a frame event is dropped by the transport
- **THEN** a marker takes its place in the stream, the next frame of every swap chain starts a new chain, and no frametime and no stutter is recorded across the gap

#### Scenario: Timestamp going backwards
- **WHEN** a frame event carries an earlier timestamp than the previous one of its swap chain
- **THEN** it produces no frame, and the next frame is measured from the latest timestamp seen
