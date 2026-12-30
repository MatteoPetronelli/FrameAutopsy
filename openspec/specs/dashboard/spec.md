# dashboard Specification

## Purpose
Show what the collector recorded (sessions, timelines, incidents, health checks) and what it sees live, in a read-only, non-elevated window in French that is never required while playing.

## Requirements

### Requirement: Fast and light
`fa-ui` (egui/eframe, non-elevated) SHALL show its first frame in under 300 ms and stay under 150 MiB working set
(calibrate).

#### Scenario: Startup budget
- **WHEN** `fa-ui` starts on the target machine with a populated store
- **THEN** the first frame appears in under 300 ms and the working set stays under 150 MiB

### Requirement: Views
The UI SHALL offer: sessions list (game, date, duration, FPS, lows, incidents); session timeline (frametime plot with
incident markers, probe samples when recorded, min/max decimation per pixel); incident detail (window, event series,
context); health check report; live view from shared memory when the collector runs.

#### Scenario: Large timeline
- **WHEN** a session of 100000 or more frames is opened
- **THEN** the timeline is drawn with min/max decimation per pixel column and stays smooth while panning and zooming

#### Scenario: One row per session
- **WHEN** a session was recorded as several 10-minute summaries
- **THEN** the list shows one row, with FPS and lows computed from the frametimes of the whole session

#### Scenario: Session without frametimes
- **WHEN** a session has summaries but no frametime block
- **THEN** the UI shows its 10-minute summaries, says in French that the frametimes were not recorded and gives no whole-session low

#### Scenario: Collector not running
- **WHEN** the collector is not running
- **THEN** the live view says so in French and the UI does not treat it as an error

### Requirement: Read-only data access
The UI SHALL read SQLite, the shared memory (`FILE_MAP_READ`) and the health check reports read-only, and SHALL treat
their content as untrusted input. It SHALL send no command in this version; any later action SHALL go through the command
channel.

#### Scenario: UI never writes
- **WHEN** the UI is used for any view or export
- **THEN** it opens no read-write database connection and writes neither the shared memory nor the health check reports

#### Scenario: Incompatible store
- **WHEN** the store has a format version the UI does not support
- **THEN** the UI shows "version incompatible" and reads no record

### Requirement: Not required during play
`fa-ui` MAY run during play (live view on a second screen) but nothing SHALL require it. It SHALL never request the
foreground, and SHALL show no notification and no always-on-top window, whether or not a game runs.

#### Scenario: Update while another window is in front
- **WHEN** `fa-ui` is open behind another window and its data changes
- **THEN** the other window keeps the focus

### Requirement: Export
Sessions and incidents SHALL be exportable as Markdown or JSON to a user-chosen path.

#### Scenario: Export a session
- **WHEN** the user exports a session as Markdown or JSON to a chosen path
- **THEN** the file is written there and contains the recorded session data

### Requirement: Language and accessibility
UI text SHALL be French (Claude's call), with decimal commas. Navigation SHALL work with the keyboard, and color SHALL
never be the only carrier of meaning.

#### Scenario: Keyboard only
- **WHEN** the user navigates every view with the keyboard alone
- **THEN** every control is reachable and incident markers are distinguishable without color

### Requirement: Installed with the collector
`fa install` SHALL copy `fa-ui.exe` next to the other binaries. `fa-ui` SHALL never be started elevated by the installer.

#### Scenario: UI open during install or uninstall
- **WHEN** `fa install` or `fa uninstall` runs while the installed `fa-ui.exe` is open
- **THEN** the command asks in French to close it and stops before changing anything
