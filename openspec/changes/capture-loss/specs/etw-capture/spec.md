## MODIFIED Requirements

### Requirement: Loss accounting
Events and buffers lost by ETW, and records dropped by each transport ring, SHALL be counted separately and shown.

#### Scenario: Losses shown
- **WHEN** ETW reports lost buffers or events, or the transport drops records
- **THEN** each count is incremented and shown by `fa capture` and `fa collector status`

#### Scenario: Frame loss told apart
- **WHEN** frame records and kernel activity records are dropped
- **THEN** the two counts are reported separately

## ADDED Requirements

### Requirement: Frame events isolated
Frame events SHALL use a transport that kernel activity cannot fill. A known loss of a frame event SHALL never produce a measured frame that spans the loss.

#### Scenario: Flood of context switches
- **WHEN** kernel events overflow their own transport during rendering
- **THEN** no frame event is lost and the frametimes are the same as without the flood

#### Scenario: Frame event lost
- **WHEN** a frame event is dropped by the transport
- **THEN** the next frame starts a new chain, and no frametime and no stutter is recorded across the gap

#### Scenario: Order kept
- **WHEN** frame and kernel records with interleaved timestamps are drained
- **THEN** each frame is processed after the kernel records that precede it, without allocation
