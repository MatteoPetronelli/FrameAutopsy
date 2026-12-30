## MODIFIED Requirements

### Requirement: Overhead budget
During a 30-minute game session the collector SHALL average under 1 % of one logical CPU and under 50 MB private
working set (calibrate), measured by itself and shown in the dashboard.

#### Scenario: Thirty-minute session
- **WHEN** the user plays 30 minutes with the collector running
- **THEN** the self-measured averages are under 1 % of one logical CPU and under 50 MB private working set, or the measured values are logged for recalibration

#### Scenario: Cost per event known
- **WHEN** the collector is measured during real play
- **THEN** the CPU average, the event rate and the cost per event are logged together, so that two builds can be compared on different scenes

#### Scenario: Reader of another version
- **WHEN** a reader built for another status layout opens the shared memory
- **THEN** it refuses to read it and says that the versions differ, instead of reporting a stopped collector
