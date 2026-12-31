# FrameAutopsy

Windows desktop tool for PC gamers that explains and fixes in-game stutters and latency spikes, then **proves** its fixes:
observe (ETW frametimes, DPC/ISR, scheduling, page faults, disk, power) → diagnose (TOML cause rules on a ring buffer,
triggered by a stutter) → act (reversible actions on *other* processes and the system, never the game) → prove (paired
A/B blocks, exact sign-flip test on 1 % lows). Rust workspace (edition 2021), elevated headless collector + non-elevated
egui UI. Target games: LoL, VALORANT, Fortnite, Overwatch 2, Minecraft Java (client); any other game is observe-only.

**Status (2026-12-31): lots 0 to 9 and `capture-loss` done, lot 10 `cause-engine` next** (`openspec list` shows the active change). Current state and
next task: `handoff.md`. History of each lot: `openspec/changes/archive/`; earn-its-place verdicts: `docs/asm-unsafe-catalog.md`.
In-game probes stay off by default until the user's anti-cheat test covers them.

## Working agreement
- Talk to the user in **French**. Code, identifiers, commits, OpenSpec artifacts and technical docs in **English**.
  UI text is French.
- **Spec first**: one OpenSpec change per lot, validated by the user before any application code. The user directs and
  reviews everything; explain what you do and why, briefly, and explain low-level reasoning when touching unsafe/asm.
- Conventional Commits (`feat(scope): ...`), small and frequent, one branch per lot; the gate must be green to move on.
- **Publishing**: lot branches stay local and are never pushed. Merge the local branch into `main` (after the user's
  go), then push `main` to `origin`. No remote branch, no PR unless the user asks.
- Say when a lead is risky, a gain uncertain, or a fact unverified. Never infer a game rule from memory.
- **Measure before coding**: group 1 of every lot starts with a measurement spike on the target machine for each
  `(calibrate)` value or hardware-dependent assumption the design relies on; results go to `docs/decisions.md` §5
  before the code that depends on them (lot 6 found in group 5 that most injectors barely touch a trivial frame).
- The user may start several groups at once ("go groupes 2-4"); each group still ends with the gate.
- **Improve the environment as you go**: when a friction repeats (manual step, long paste, slow loop, tool misuse),
  propose a small fix (script, rule, check) in one line, apply it after the user's yes, and at the end of each lot give
  a short retro (frictions met, fixes made, fixes proposed) before the merge. Never trade a checkpoint or the gate for speed.

## Source documents (read before acting)
| File | Content | Read when |
|---|---|---|
| `handoff.md` | session starter: current state, measured facts, the next task | **start of every new session** |
| `handoff-origin.md` | origin brief: vision, compliance constraints, asm leads, open questions | context, scope doubts |
| `roadmap.md` | 17 lots: order, scope, done criteria, **launch prompt per lot**, `openspec/config.yaml` draft | starting a lot |
| `specifications.md` | one `##` section per capability, OpenSpec format, `(calibrate)` / `(Claude's call)` markers | creating a change |
| `docs/architecture.md` | crates, binaries, trust boundaries, data flow, timebase, budgets, storage layout | any design work |
| `docs/asm-unsafe-catalog.md` | "earn its place" ledger (ASM-xx, SIMD-xx, SYNC-xx, WIN-xx), bench protocol, checkpoint template | any unsafe/asm |
| `docs/compliance.md` | forbidden list, sources, anti-cheats, capability matrix draft, anti-cheat test protocol | data sources, actions, UI, overlay |
| `docs/fa-check.md` | `fa check` usage, phases, report, verdict thresholds, exit codes | touching the health check |
| `docs/decisions.md` | user decisions D1–D12, Claude's calls, open questions, calibration log (§5) | before re-deciding anything |
| `profile.md` | personal profile of the user: **local only, gitignored, never commit or quote publicly** | rarely |

## Layout
Crates and dependency graph: `docs/architecture.md` §2. Dependencies point to `fa-core`/`fa-sync`/`fa-asm`/`fa-win`. A crate is
created by the lot that first needs it; still to come: `fa-attrib` (11, symbols, **only crate reaching the internet**),
`fa-governor` (12, actions + journal), `fa-experiment` (13, A/B stats), `fa-jvm` (15), and the `fa-watchdog` binary (reverts
the governor journal if the collector dies). Never elevated: `fa-ui`, and `fa` except `install`/`uninstall` and dev commands.

## Commands
```powershell
openspec list                     # active changes and their progress
openspec validate --all           # validate changes and specs
graphify hook status              # git hooks installed
powershell -File scripts/gate.ps1 # headers -> fmt --check -> clippy -D warnings -> test -> miri -> fa lab score (once its scorer exists, lot 10) -> graphify
cargo bench -p fa-asm --bench <module>_vs_<reference>   # when a lot touches a kernel; paste result in the catalog
cargo sweep --time 14             # disk hygiene (cargo-sweep)
powershell -File scripts/check.ps1 -Crate fa,fa-win [-Test <filter>]   # inner loop: fmt + clippy + tests of these crates
powershell -File scripts/mutate.ps1 -File <path> -Find <text> -Replace <text> -Crate <c> [-Test <filter>]   # KILLED/SURVIVED, file restored
powershell -File scripts/play-log.ps1   # background, before a play session: CPU, disk, programs, collector -> measurements/play/<start>/
```
`check.ps1` never replaces the gate at the end of a group. **Elevated runs**: dev scripts that need admin write under
`measurements/<topic>/<run>/` and end with a `summary.txt`; give the user one PowerShell line with absolute paths (admin
PowerShell, not cmd), then read `summary.txt` yourself instead of asking for a paste (`scripts/lab-verify.ps1` does this).
Dev commands that need an **elevated terminal** (ETW requires admin): `fa capture --seconds N`, `fa lab run <scenario>`,
`fa lab campaign`. `fa check` and `fa lab score` run without admin.

## Hard rule: never touch the game (product boundary, `docs/compliance.md`)
- Forbidden for every game: DLL injection, API/DirectX/Vulkan hooks, reading/writing game memory, **any handle on a game
  process** (`OpenProcess` only via `fa-win::process::open_target(&TargetProcess)`, enforced by a source test), modifying
  game/launcher/mod files, changing the game's priority/affinity/CPU Sets, kernel drivers, MSR/`rdpmc`,
  `SeDebugPrivilege`, input automation, anti-cheat bypass/detection, network interception, function-level symbolization
  of game modules (module name only).
- No game data shown or signalled during a match; game-event correlation only in post-match reports.
- Games are identified by full image name (Microsoft-Windows-Kernel-Process ETW or Toolhelp snapshot), Minecraft by
  window (class `GLFW30` owned by `java.exe`/`javaw.exe`; the title varies per modpack). Classic kernel events truncate names to 15 bytes: `TargetProcess` fails closed on a truncated name.
- `compliance.toml` matrix: baseline observers (O1 O2 O4 O5) on unless `forbidden`; everything else (O3, O6, O7, actions,
  overlay) only when `allowed`; unknown games = baseline observers only. Overrides may only disable.
- A `gray` or `unverified` point is **not implemented**: ask the user. Only the user runs anti-cheat tests.
- Network: only `fa-attrib` reaches non-loopback hosts (opt-in symbol download, parsed non-elevated only); the LoL Live
  Client client is `127.0.0.1`-only. No telemetry.
- Least privilege: the UI never runs elevated; pipe commands carry collector-issued ids only (never PIDs, paths, args);
  elevated binaries run from `%ProgramFiles%\FrameAutopsy`, state in admin-only `%ProgramData%\FrameAutopsy`.

## unsafe and asm policy (D1, D11, `unsafe-policy` spec)
Full rules: `.claude/rules/unsafe-asm.md`, loaded when a file of an unsafe crate is read or edited with the file tools.
**Read it first** before planning such work or editing these crates through the shell.
- `unsafe` only in `fa-asm`, `fa-win`, `fa-sync`; every other crate has `#![forbid(unsafe_code)]`. Every `unsafe` block carries
  an uppercase `// SAFETY:` stating the invariant.
- **Earn its place**: catalog line *before* the code; a kernel that wins < 5 % on the target machine is deleted, the
  reference ships.
- **Explanation checkpoint** (user decision 2026-11-21): each asm block, each lock-free or cross-process protocol, and each new kind of `unsafe`
  (one per catalog id), and any change to the invariant of one already explained, is explained to the user in French (what it does, why it is
  sound, what breaks it, how it is verified; template in catalog §7), written in `docs/checkpoints/lot-<N>.md` (one
  `## <catalog id>` section; French is the exception to "docs in English") at the end of the group that adds it.
  Routine FFI wrappers of a kind already explained need only their `// SAFETY:`; explain them if asked, and when in doubt write one.
  Checkpoints do not block the next group; the user answers "compris <id>" (or "compris" for all pending) and the file
  records the date. **No merge into `main` while a checkpoint is pending.**

## Performance invariants
- Hot path (ETW callback → SPSC ring → 10 s window → trigger) is allocation-free, proven with
  the counting allocator (`fa_sync::counting::assert_no_alloc`, feature `test-support`), not by reading the code;
  diagnosis, attribution and storage run on a worker. Pre-sized reused `Vec`s, no arena.
- Everything bounded: rings, windows, retention (30 days / 2 GB), symbol cache (2 GB), probe duty cycle (≤ 0.01 %).
  Budgets in `docs/architecture.md` §6. A recalibrated `(calibrate)` value is logged in `docs/decisions.md` §5.
- One timebase: raw TSC ticks (`ClientContext = 3` + `PROCESS_TRACE_MODE_RAW_TIMESTAMP`), integer conversions.

## Gotchas
- **The GitHub repo is public.** `profile.md` stays ignored; nothing from `D:\Matteo\RiftMind` (private reference repo,
  read-only, conventions only) is copied in.
- Target machine: i5-11400H (6 identical cores, one LLC, AVX2 + AVX-512, no WAITPKG, no MWAITX, no hybrid cores),
  RTX 3060 Laptop + Intel UHD (Optimus), Windows 11 26H2 build 26300. Hybrid/dual-CCD paths use synthetic fixtures.
- Disk: `[profile.dev] debug = "line-tables-only"` and `[profile.dev.package."*"] debug = false` from lot 0 (RiftMind's
  `target/` reached 50 GB). Never commit `target/`, `*.etl`, `*.jfr`, recordings; `lab/fixtures/` ≤ 50 MB.
- **Look for a running game before any build, check or bench** (`tasklist`): Claude's builds disturbed a real match on 2026-12-31.
  Only the gate (before each step) and `ui-timing.ps1` refuse by themselves.
- OMEN AI (HP) can limit background programs, the collector included, to CPUs 0 to 3 while a game runs: when a measurement or a
  pinning test looks wrong, read the process affinity first (4095 = free, 15 = limited).
- Windows locks running executables: stop `fa-ui`/`fa-collector` before `cargo build`/`test`. The scheduled task runs the
  Program Files copy, so a rebuild needs `fa install` again to reach the collector.
- Timer resolution is per-process since Windows 10 2004: not an action (only a Lab injector on the Lab itself).
- Vendored community skills assume Linux/GCC: `assembly-x86` teaches System V ABI and AT&T/GCC inline asm (we use the
  Win64 ABI and Rust `asm!` Intel syntax); `rust-ffi` teaches bindgen (we use `windows`/`windows-sys`); `perf`, `sudo`,
  futex and rseq commands in `rust-profiling`, `cpu-cache-opt`, `memory-model` do not apply. Known errors: `.claude/third-party/NOTICES.md`.

## Skills
- Always: `rust-cargo`, `ponytail`. Project skill `frameautopsy-tos-guard`: before merging any diff that touches a data
  source, an action, the UI or the overlay. `threat-modeling` for lots 7 and 12; `mutation-verified-testing` for guard
  tests (matrix, `TargetProcess`, thresholds; run each mutant with `scripts/mutate.ps1`); `openspec-batch-executor` to run a lot from its `tasks.md`.
  Off-topic personal skills are hidden here by `skillOverrides` in `.claude/settings.local.json`.
- Vendored (`.claude/skills/`): `rust-unsafe`, `rust-sanitizers-miri`, `memory-model` → `fa-sync`/`fa-win` (lots 5, 7);
  `assembly-x86`, `simd-intrinsics`, `cpu-cache-opt`, `rust-profiling` → `fa-asm` kernels and benches (lots 2–4, 8, 10,
  13); `rust-ffi` → `fa-win`; `property-based-testing` (proptest) → codecs and parsers (lots 8, 15); `sharp-edges` →
  pipe schema, overrides, `TargetProcess` API (lots 1, 7, 12).

## dynamic-orchestrator (multi-agent loop)
The user runs the `dynamic-orchestrator` mod: per-prompt model/effort routing and three agent roles. The mod only
*advises* delegation; **in this project delegation is a rule**.
- `dynamic-orchestrator:searcher` (haiku, read-only): any search or file read beyond ~30 lines. Launch several in
  parallel, one precise question each, ask for `file:line` facts and no prose. It has no shell, so it cannot run `graphify`: run
  `graphify query` yourself first and put the files and lines it returns in the prompt.
- `dynamic-orchestrator:executor` (sonnet): independent, well-specified edits (exact files, the change, the check to
  run), several in parallel when they touch different files.
- `dynamic-orchestrator:thinker` (opus, no edits): design trade-offs when offered in a `plan` turn; in a `code` turn the
  mod unlocks it after two failing `cargo test` runs in a row. It does **not** count `scripts/gate.ps1`: when the gate
  fails twice on tests, rerun `cargo test -p <crate>` directly, or launch `thinker` explicitly.
- The main model keeps: orchestration, `unsafe`/asm code and its French checkpoints, gate runs, commits, the report to
  the user. Do it yourself only for edits under ~10 lines in a file already in context.
- Every subagent prompt restates the hard rules that apply: never touch a game process, `unsafe` only in
  `fa-asm`/`fa-win`/`fa-sync`, English code and docs, no commit or push, no elevated command (ask the user).
- Before a long group (`go groupe N`), call `mcp__dynamic-orchestrator__quota`; above 95 % of the 5 h window, stop and
  report.
- User-side knobs: `~deep <prompt>` / `~fast <prompt>`, `/orchestrator next heavy`, `/orchestrator profile min
  standard`, `/orchestrator pane`, `/orchestrator loop on`, `/orchestrator subagents on`, `/orchestrator stats`.
  `.orchestrator-rules.json` (repo root, gitignored, local) raises the routing score on this project's hard topics.

## OpenSpec
- `openspec/config.yaml` = roadmap annex A. Workflow skills: `openspec-propose`, `-explore`, `-apply-change`,
  `-update-change`, `-sync-specs`, `-archive-change`.
- Create a change only when its lot starts: `openspec/changes/<change-id>/` with `proposal.md` (why + effect on
  compliance), `design.md` (catalog modules, choices), `tasks.md` (groups ending with the gate and explanation
  checkpoints) and `specs/<capability>/spec.md` copied from `specifications.md` with headings raised one level under
  `## ADDED Requirements` (drop the "Introduced by" line). `openspec validate` before coding; archive at the end of the lot.

## Do not touch
- OpenSpec-generated files: `.claude/skills/openspec-*`, `.agents/skills/` (regenerated by `openspec update`).
- Vendored skills in `.claude/skills/` (update by re-download, see `.claude/third-party/NOTICES.md`).
- User decisions D1–D12 in `docs/decisions.md`: propose changes, never rewrite them.

## graphify
Local knowledge graph in `graphify-out/` (gitignored), rebuilt by the gate and by the git hooks after each commit.
- Run `graphify query "<question>"` before your first grep, search or source read for a codebase question, and put this rule
  in the prompt of every subagent that has a shell (`executor`; for `searcher`, see its line above). `graphify path "<A>" "<B>"` gives relationships, `graphify explain "<concept>"`
  a focused concept. Then read raw files only for the lines the graph or an earlier read located.
- `graphify-out/GRAPH_REPORT.md` only for a broad architecture review, or when these commands do not surface enough.
