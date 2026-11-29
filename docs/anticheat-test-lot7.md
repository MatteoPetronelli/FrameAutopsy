# Anti-cheat test, lot 7 (prepared, not run)

Protocol: `docs/compliance.md` section 6. Only the user runs the test; Claude does not run, trigger or simulate it.

## Build under test
- Code commit: `ab5bd3a` (no change in `crates/`, `scripts/`, `Cargo.lock` or `compliance.toml` up to the commit that adds this file).
- Installed `fa-collector.exe` in `%ProgramFiles%\FrameAutopsy`: SHA-256 prefix `b5637bc58954606c`, identical to `target/release/fa-collector.exe`.
- Collector mode: observe only. Pipe commands have no effect except `GetStatus`.

## Items enabled (baseline observers only)
O1 ETW present events, O2 ETW kernel events, O4 driverless probes, O5 system counters.
Everything else is off: O3 stack walks, O6, O7, all actions A1-A8, overlay.

## Matrix to cover (user decision 2026-11-24)
LoL, VALORANT, Fortnite, Overwatch 2, Minecraft Java (single player, plus one multiplayer server). At least 3 unranked matches each.
Minecraft is not forbidden by any item; the user may start with it.

## How to run, per game
1. Start the collector: `schtasks /Run /TN "FrameAutopsy Collector"`, check `fa.exe collector status`.
2. Start the game, play 3 unranked matches (or the Minecraft session), then stop the collector: `schtasks /End /TN "FrameAutopsy Collector"`.
3. Report: date, game version, anti-cheat version if visible, any warning, kick, error or notice (even a harmless-looking one).
4. Any notice: that game's items become `forbidden`, rollout stops until understood.

Results go to the table in `docs/compliance.md` section 6 only after the user's report.

## Observations

### Fortnite, 2026-11-26 13:48-14:32 (collector from `ab5bd3a`)
- Collector: 418.6 M events, 228 290 frames, hot drops 2 181 967 (0.5 %), cold 0; own CPU 3.3 % of one logical CPU (budget 1 %), private 13 MiB (peak 39 MiB). Record: `measurements/collector/fortnite-1126/status.txt`.
- User observed higher game CPU use and stutters when opening chests and in busy fights. A follow-up session without the collector showed no stutter. Not conclusive: a transient Fortnite issue cleared by a restart is equally possible.
- Watch item for every next game: note whether the same stutter appears, and read `fa.exe collector status` mid-session (own CPU, drops).
- Anti-cheat notice: none reported so far; the user's explicit confirmation is still to be recorded in the `docs/compliance.md` section 6 table.
- Defect found in the log (not related to the game): panic 60 s subtraction right after logon, fixed in the commit after `ab5bd3a`; the installed binary does not have the fix yet.

## Build under test from 2026-11-26 (replaces the one above for the next games)
- Code commit: `d3336ab` (adds the fix for the panic when the task starts less than 60 s after boot).
- Installed `fa-collector.exe`: SHA-256 prefix `DF39AC32DB3DCC10`, identical to `target/release/fa-collector.exe`. Items unchanged (O1 O2 O4 O5).

### Minecraft Java, 2026-11-26 (multiplayer session of about 4 h, build `d3336ab`)
Cobbleverse 1.7.42-CF, Fabric 0.20.1, Minecraft 1.21.1. 406.6 M events, 1 081 880 frames, hot drops 6 771, own CPU 0.9 %, private peak 14 MiB. No anomaly, no notice. Record: `measurements/collector/minecraft-1126/status.txt`.

### Valorant, 2026-11-27 10:47-12:14 (3 matches, build `d3336ab`)
Version 13.10. 389.6 M events, 837 726 frames, hot drops 3 447 871 (0.9 %), own CPU 1.4 % (budget 1 %), private peak 39 MiB. No stutter, no Vanguard message. Record: `measurements/collector/valorant-1127/status.txt`.

### League of Legends, 2026-11-27 about 12:30-13:40 (3 matches, build `d3336ab`)
Version 26.23. 252.0 M events, 700 970 frames, hot drops 1 898 462 (0.75 %), own CPU 1.3 % (budget 1 %), private peak 36 MiB. No stutter, no anti-cheat message. Record: `measurements/collector/leagueoflegends-1127/status.txt`.

### Overwatch 2, 2026-11-29 14:15-14:50 (3 matches, build `d3336ab`)
Version 2.25.1. Counters cover 3 h of collector uptime, not only the game. No anti-cheat message. Stutter and slowdowns in the first match only, none after; cause not established. Record: `measurements/collector/overwatch2-1129/status.txt` (session name has a slash).
Stutter summary: Fortnite (11/26) and Overwatch 2 first match; none on LoL, Valorant, Minecraft. Whether FrameAutopsy is involved is open: only one control (Fortnite, without collector, no stutter).
