<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation run of the RISC-V debug rule checker

`tools/riscv-debug/mutate.py <out.tsv>` mutates every comparison, boolean connective, boolean literal and negation of `impl Checker` in
`crates/riscv-debug/src/checker.rs` one at a time (plus, for a `&&` operand of a let-chain, which cannot become `||`, the negated operand) and runs
`cargo test -p riscv-debug` on each mutant. Result (`mutation.tsv`): **433 mutants, 415 killed, 18 unviable (do not compile), 0 survived.**

The first run of this harness (previous report) had 429 mutants: 286 killed, 19 unviable, 124 survivors (12 boundary, 14 initialiser, 98 test gaps). All 124 are
resolved:

| Class | Was | Now |
|---|---|---|
| 98 test gaps (busy-error guards, compound conditions with one operand driven) | open | killed by `tests/directed.rs`: synthetic scans / DMI accesses with their probes / bus and hart events are fed straight to the `Checker`; every compound condition has a test per operand alone (the rule fires) and the clean twin, every boundary is hit on both sides, every busy guard is run for `(cmderr before, after) = (0,1) (0,0) (0,2) (2,2) (1,1)` on all six guarded accesses |
| 12 "equivalent" boundaries (`h < 64`, `h >= 64`, `len >= 64`, `es >= 8`) | claimed unreachable | reachable (an 8-byte `sbaccess` gives `es = 8`; the events carry any hart number, a scan any length) and killed: tests with hart 64 / 70 (a mutant panics in the `[_; 64]` index or shifts by 64), a 64-bit IDCODE / BYPASS scan, an 8-byte bus write whose data differs |
| 14 initialisers (`after_reset`, `reset_written`, `has_rhr`, `sb_*`, resets at `dmactive = 0`, `cmd_reported`, `reset_written = false` on a scan) | unproven | 13 killed: the test pins the first value that is observable (no TAP reset seen: no "first scan after reset" rule; fresh checker: dmistat judged against the sticky op, not as a reset reply; halt-on-reset only recorded after a dmstatus read with `hasresethaltreq`; `sbreadonaddr` / `sbreadondata` / `sbautoincrement` 0 at start and after dmactive = 0). The 14th, `cmd_reported`, is gone: it is dead before the first command starts (`cmd_start` is `None`, and every start sets it false), so the flag now lives in `cmd_start: Option<(Ps, bool)>` and its single report is pinned by `command_limit_boundary_and_single_report` |

Code simplified because a conjunct / block was provably redundant (so there is nothing to mutate):

* `if self.sticky == 0 && op_out == 0` -> `if self.sticky == 0`: after the status update `sticky == 0` implies `op_s == 0`, and `op_s` is `op_out` except that op 1 maps to 2, so `op_out == 0`.
* the outer `if (ndmreset && !was_ndm) || (hartreset && !was_hr)` around two inner `if`s with exactly those conditions was removed (it was implied by them).
* the empty `if e.pre.sb_busy && !e.post.sbbusyerror { }` in the sbcs read (a comment-only body) was removed.

The 18 unviable mutants:

* 15 are `&&` -> `||` on a let-chain operand (`if let Some(x) = y && cond`): Rust does not allow `||` in a let-chain. The harness now generates the equivalent mutant `&& !(operand)`; all 15 are killed (`&&-operand->!(operand)` rows).
* 2 are the `let` operands themselves (`&& let Some(h) = self.idle_hint`, `&& let Some(d) = self.dm_read_since`), which cannot be negated; the `None` case is pinned (`busy_honours_idle_boundary`: no hint seen, no rule; `read_data_is_judged_only_against_a_dm_read`: no DM read, no rule).
* 1 is not an operator: `|&&n|` is a reference pattern in a closure (`all_states.iter().filter(|&&n| b(n))`), mutated by the regex into invalid syntax.

Reproduce: `tools/riscv-debug/mutate.py out.tsv --jobs 4` (4 workers, about 20 minutes; each worker has a private copy of the crate and its own target directory;
`RVDBG_MUT_ONLY=<regex on "line:op">` runs a subset). Lesson recorded in the harness: the copies get a fresh mtime (`copy_function=shutil.copy`), otherwise cargo trusts a
stale artifact of the previous run's last mutant when a worker directory is reused.
