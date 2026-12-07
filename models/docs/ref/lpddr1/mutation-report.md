<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR1 checker mutation report

Run: `tools/lpddr1/gen_mutation_targets.py`, then `tools/lpddr1/mutate.sh <out.tsv>` (4 workers) on the commit that adds this file; the raw result is
`tools/lpddr1/mutation-results.tsv` and the table below is `tools/lpddr1/mutation_table.py` of it.
Every limit the checker enforces through the mutation hook (44 names passed to `lps` / `lclk` in `crates/lpddr1/src/device.rs`, listed in
`tools/lpddr1/mutation-targets.txt`) is offset by +1 and -1 (picoseconds for a time limit, clocks for a clock-count limit) under the `mutation` cargo feature
(`LPDDR1_MUTATE=<name>:<delta>`). `Device::timings()` keeps returning the pristine limits, so the tests' expected boundaries are not shifted. A mutant is killed
when the `chk` suite (stage 1) or the `exact` / `features` / `kat_tables` / `api` suites (stage 2) fail (a timeout is not a kill: no row ended with an exit code).

**Result: 88 mutants = 66 killed in stage 1 (chk) + 22 killed in stage 2 (every one by the picosecond-exact suite `tests/exact.rs`; the BST -1 mutant also by `features`) + 0 survived + 0 never
evaluated. Unexplained survivors: 0.** (The run before the exact suite: 86 mutants, 64 killed, 1 killed in stage 2, 21 survivors: limits whose boundary is not a
multiple of tCK were only ever exercised a whole clock away.)

Cell letters (`+1/-1`): K = killed by chk, E = killed by exact, F = killed by another suite, S = survived (none), - = never evaluated (none). A K cell may also be
killed by exact; the letter is the first stage that killed it.

| limit | unit | +1/-1 |
|---|---|---|
| BST | clk | E/E |
| RD->WR | clk | K/K |
| tCH.max | ps | K/K |
| tCH.min | ps | K/K |
| tCK | ps | K/K |
| tCK(max) | ps | E/K |
| tCKE | clk+ps | K/K |
| tCL.max | ps | K/K |
| tCL.min | ps | K/K |
| tDAL | ps | K/E |
| tDH | ps | K/K |
| tDIPW | ps | K/K |
| tDQSH | ps | K/K |
| tDQSL | ps | K/K |
| tDQSS.max | ps | E/K |
| tDQSS.min | ps | K/K |
| tDS | ps | K/K |
| tDSH | ps | K/K |
| tDSS | ps | K/K |
| tIH | ps | K/K |
| tINIT | ps | K/E |
| tIPW | ps | K/K |
| tIS | ps | K/K |
| tMRD | clk | K/K |
| tRAS | ps | K/E |
| tRAS(max) | ps | E/K |
| tRC | ps | K/E |
| tRCD | ps | K/E |
| tREFI(max) | ps | E/K |
| tRFC | ps | K/E |
| tRP | ps | K/E |
| tRRD | ps | K/E |
| tSR(min) | ps | E/E |
| tSRC | clk | K/K |
| tSRR | clk | K/K |
| tTQ | ps | E/E |
| tWPRE | ps | K/K |
| tWPRES | ps | K/K |
| tWPST | ps | K/K |
| tWR | ps | K/E |
| tWTR | clk | K/K |
| tXP | ps | K/E |
| tXSR | ps | E/E |
| tXSR(clocks) | clk | K/K |

## Notes

* `tCKE` is evaluated as `lps("tCKE", lclk("tCKE", n) * tCK)`: its mutant shifts the clock count and the picoseconds together (+1 clock and +1 ps), a stronger offset than the
  other rows. `tXSR(clocks)` is the count of clock pulses of tXSR.
* `tRC` cannot be violated alone (it is tRAS + tRP: the bad variant of its exact scenario is a tRP violation, so tRC fires with tRP).
* The maximum limits (`tREFI(max)`, `tRAS(max)`, `tDQSS.max`, `tCK(max)`) have their bad variant at +1 ps; the exact scenarios place the two events at exactly the
  limit (legal) and one picosecond beyond.
* The bank-state windows (tRP, tRCD in `bank_state_at`) and tTQ use the same limit names as the checks, so a mutant moves the window and the check together.

## Not routed through the hook (gap)

Derived windows that are computed from the same Table 14 values but are not an enforced limit of their own are not mutated: the busy computation behind the clock-stop rule
(`busy_until`: tRCD, tRP, tWR, tRFC, tMRD windows), the auto-precharge start (`ap_start`: tRAS, tWR, tDAL derived start) and the tMRD / tSRC counters' bookkeeping copies
(`mrs_until`, `srr_cycle` with the same count as the check). Limits of the standard that the model produces rather than checks (tAC, tDQSCK, tHZ, tLZ, tDQSQ, tQH, tQHS,
tRPRE, tRPST, tHP) are device outputs at nominal timing, not checker limits (`rules::classify_param`).
