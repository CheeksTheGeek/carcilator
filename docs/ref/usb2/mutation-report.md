<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 2.0 checker (crates/usb): mutation report

Question: would the `usb` test suite catch a checker whose limit, comparison or guard is off by one? `tools/mutate/mutate.py` generates source mutants of every
place `crates/usb/src/checker.rs` reports a rule (`self.viol(Rule::X, ..)`): the report statement removed (`disable`), the nearest enclosing `if` / match-arm
guard inverted (`invert`), every integer literal of the statement, of the guard chain and of the `let` lines just above it moved by +1 and -1 (`lit`), every
comparison moved to its boundary twin (`cmp`: `<` / `<=`, `>` / `>=`, `==` / `!=`) and `&&` / `||` swapped (`logic`). Each mutant is built in a private copy of the
tree and `cargo test --release -p usb` is run; it is **killed** when a test fails, **survives** when everything passes.

Run: `tools/mutate/mutate.py --workers 4 --pkg usb --cargo-args=--release --files crates/usb/src/checker.rs --out out.tsv`.

## Result

| run | mutants | killed | explained (equivalent) | unexplained |
|---|---|---|---|---|
| first run (`negatives.rs` only plus the previous lane's `boundary.rs`) | 364 | 352 | 12 | 12 |
| after the new tests (this change) | 364 | 355 | 9 | **0** |

The new tests are in `crates/usb/tests/boundary.rs`: the data-rate tolerance is inclusive (`rate_tol_ppm` pinned to the ps through the decoder's own measurement),
the two-additional-transaction maximum is 1024, SOF gaps are rounded to the nearest interval (a gap of 1000.6 intervals is on the grid of 1001 because the allowed
error grows with the number of intervals, not on the grid of 1000), and a configuration set longer than 255 bytes is judged whole (both bytes of `wTotalLength`
count, and the descriptor walk covers the whole set). No checker defect was found: every limit was already right, only unpinned.

## Equivalent mutants (9), with the reason

| site | mutant | why no test can tell it apart |
|---|---|---|
| `checker.rs:497` | `rx.bytes.len() >= 3` -> `> 3` / `>= 4` | The branch computes `len = bytes.len() - 3` and flags `len > limit`. A packet of exactly three bytes is a zero-length data packet (PID + CRC16): `0 > limit` is never true for an unsigned limit, so the branch cannot report for it either way. |
| `checker.rs:889` | `d.len() >= 18 && d.len() != 18` -> `>= 19` / `> 18` | The second conjunct already excludes 18, so the whole condition is `d.len() > 18` however the first literal is written. |
| `checker.rs:898` | `d.len() >= 8` -> `>= 9` / `>= 7` / `> 8` | The match arm guard is `d.len() >= 9`: inside it every one of these is true. |
| `checker.rs:898` | `d[7] & 0x80 == 0` -> `d[7] & 129 == 0` | A set low bit (the only case the mask change adds) is flagged by the second disjunct `d[7] & 0x1F != 0` anyway. |
| `checker.rs:916` | `!ok \|\| i != total` -> `&&` | The walk stops with `ok == false` only at `i < d.len() == total`, and it never overshoots (`i + l > d.len()` breaks first), so `ok` implies `i == total` and the two operands are equal. |

(One row stands for the several mutants of one line.)
