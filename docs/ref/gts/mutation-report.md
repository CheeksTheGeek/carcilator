<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation report: GTS checker (`crates/gts-axis/src/check.rs`)

Driver `tools/mutate/mutate.py --pkg gts-axis --files crates/gts-axis/src/check.rs` (disable / cond / invert / literal +-1 / comparison / `&&` `||` mutants of every rule emission and its guards), tests
`cargo test -p gts-axis` under `--cap-as 8589934592`, 900 s timeout. Results in `docs/ref/gts/mutation-results/`:

| file | what | mutants | killed | not compiling | survived |
|---|---|---|---|---|---|
| `gt-run0-partial.tsv` | first run: one negative per rule (`rules_gate.rs`) and the 12 limit pairs of `boundary.rs` | 270 | 185 | 5 | 80 |
| `gt-run1.tsv` | full run after `boundary.rs` gained 11 tests (sideband matrices, FLR field decode, CSR handshake cases, shadow, reset edges, MRRS, prefix / tkeep bits) | 274 | 257 | 7 | 10 |
| `gt-run2.tsv` | the 10 survivors of run 1 after two more tests (`response_with_an_unaccepted_request`, `flr_lifts_the_size_check_only_for_its_function`) | 10 | 3 | 0 | 7 |

Final: 267 compiling mutants, 260 killed, **7 survivors, every one equivalent (argument below), none unexplained**. (The first run's 80 survivors were the constants of rules whose single negative
sets only one input: the sideband numbers, the FLR field decode, the CSR channel handshakes, the shadow compare, the reset edge conditions. Each is now pinned from both sides.)

| site (`check.rs`) | mutant | why equivalent |
|---|---|---|
| 315 | `total < HDR_BYTES \|\| first.len() < HDR_BYTES` -> `&&` | `first` accumulates the first 32 bytes across beats, so `total >= 32` implies `first.len() >= 32`: the two operands are never different. |
| 345 x2 | `if side.bar == 7 { 7 } else { side.bar }`: the test constant `7` -> `6` / `8` | The conditional is the identity on `side.bar` (it yields 7 for 7 and `bar` otherwise); changing the tested constant changes the shifted value only for bar 6 (-> 7) or 8 (-> 8), and `matches!(side.bar, 0..=5 \| 7)` to its left has already rejected both, so the shift is never evaluated for them. |
| 354, 450 | `usize::from(pf.min(7))` -> `min(8)` | `pf` is the 3-bit field `d & 7` (or the sideband's 3-bit PF): it never exceeds 7. |
| 364 x2 | `len.max(1)` -> `max(0)` / `max(2)` | `tlp::length_dw` returns 1..=1024 (the length field 0 means 1024), so `max(1)` is a no-op, `max(0)` too, and `max(2)` changes only a 1-DW read, 4 -> 8 bytes, which is below every Max Read Request Size (>= 128 B). |

Seven mutants did not compile (`CFAIL`, list in `gt-run1.tsv`): not counted.
