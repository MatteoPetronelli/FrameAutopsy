## ADDED Requirements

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
