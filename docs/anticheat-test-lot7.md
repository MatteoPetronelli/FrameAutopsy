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
