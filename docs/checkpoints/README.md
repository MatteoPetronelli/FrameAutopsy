# Explanation checkpoints

One file per lot, `lot-<N>.md`, written in **French** for the user (the exception to "docs in English").
Each new `unsafe` or asm block gets one `## <catalog id>` section at the end of the group that adds it, following the
template of `docs/asm-unsafe-catalog.md` section 7: what it does, why it is sound, what breaks it, how it is verified.

The next group may start before the answer. The user replies "compris <id>" (or "compris" for every pending id); the
section then gets a line `Compris : <date>`. The lot branch is merged into `main` only when no section is pending.
Lots 0 to 6 predate this file: their checkpoints were given in the conversation and are recorded in the catalog.
