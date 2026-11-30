<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation run of the RISC-V debug rule checker

`tools/riscv-debug/mutate.py <out.tsv>` mutates every comparison, boolean connective, boolean literal and negation of `impl Checker` in
`crates/riscv-debug/src/checker.rs` one at a time and runs `cargo test -p riscv-debug` on each mutant. Result (`mutation.tsv`): 429 mutants,
286 killed, 19 unviable (do not compile), 124 survived.

Survivors by class:

| Class | Count | Status |
|---|---|---|
| `h < 64` / `h >= 64` shift guards, `len >= 64`, `es >= 8` (the bound mutated to inclusive) | 12 | equivalent: the guarded shift is only reached for h <= 63 (NH <= 64 harts) and a size of 8 bytes is never produced, so the boundary value is unreachable |
| `false`/`true` initialisers and resets of checker state (`after_reset`, `reset_written`, `sb_*`, `cmd_reported`) | 14 | not explained individually: each field is assigned before the rule that reads it can fire in every scenario run; not proven equivalent |
| `cmderr == 0 && post != 1` busy-error pattern (A3/H-family guards) | 15 | test gap: the busy-error negatives drive only the first operand |
| other compound conditions and count boundaries | 83 | test gap: the negatives and clean scenarios exercise one operand of each compound condition; no directed twin exists yet |

So the run does **not** reach 0 unexplained: 98 of 124 survivors (15 + 83 compound/boundary gaps) are open test gaps, and the 14 initialiser survivors are plausible but unproven equivalents.
