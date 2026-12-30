---
paths:
  - "crates/fa-asm/**"
  - "crates/fa-win/**"
  - "crates/fa-sync/**"
---

# unsafe and asm policy (D1, D11, `unsafe-policy` spec)

- `unsafe` only in `fa-asm`, `fa-win`, `fa-sync`; every other crate has `#![forbid(unsafe_code)]`. Unsafe crates deny
  `unsafe_op_in_unsafe_fn`, `clippy::undocumented_unsafe_blocks`, `clippy::multiple_unsafe_ops_per_block`; public API safe.
- Every `unsafe` block carries `// SAFETY:` (uppercase) stating the invariant.
- **Earn its place**: write the catalog line *before* the code, then (a) reference impl, (b) parity test, (c) recorded
  comparison on the declared metric, (d) runtime fallback. Loses (or wins < 5 %) → the reference ships, the module is
  deleted, the numbers stay in the catalog. It must win **on the target machine**.
- CPU features detected once at startup; `FA_FORCE_SCALAR=1` forces every fallback. Asm: `core::arch::asm!`, Intel
  syntax, precise `options`; `global_asm!` only with `.seh_proc`/`.seh_endproc`. No MASM/NASM/`build.rs` for asm.
- Every `extern "system"` callback wraps its body in `catch_unwind`. `fa-sync` passes `cargo +nightly miri test -p fa-sync`.
- One unsafe operation per block; `// SAFETY:` also on `unsafe impl`.
- A new guard test must be shown to fail first (skill `mutation-verified-testing`, `scripts/mutate.ps1`).
- Explanation checkpoint: see `CLAUDE.md`, same section.
