<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR6 timing checker: mutation report

Question: would the `lpddr6` test suite catch a WRONG limit in the timing checker? For every limit the checker enforces (87 targets) the limit is offset by
+1 and -1 (nCK for rule limits, ns / tCK / one unit for literal limits) and the whole suite is run; a mutant is **killed** when some test fails,
it **survives** when everything passes although the mutated limit was evaluated at a reachable value.

**Result (rerun of the whole target list on the merged tree, identical to the committed rows; final tree, with the training, CBT / CST, WCK2CK / WCK2DQ, interval oscillator, PDX-NT and clock-stop limits): 144 killed, 0 survived, 30 not applicable (equivalent) of 174 mutants; 0 unexplained.** Raw rows: `mutation-results.tsv`.

## Method

* Hook: `crates/lpddr6/src/mutation.rs`, cargo feature `mutation` (off by default, not in any default build; clippy -D warnings clean with it on and off). `LPDDR6_MUTATE=rule:<rule>:<delta>` offsets the final nCK limit that `Device::need` / `chk_t` hands to the comparison; `lit:<key>:<delta>` offsets a literal limit (`Device::lit`). Driver: `tools/lpddr6/mutate.sh <out.tsv>`, targets `tools/lpddr6/mutation-targets.txt`.
* The marker file is written only when the offset can change a verdict at a REACHABLE value of the measured quantity. Commands sit on a lattice (the R2 cycles of two commands differ by an even number; absolute limits compared with an odd R2 cycle are odd; two commands are at least 2 nCK apart, an ACT is two commands). An offset that moves a limit between two unreachable values is reported `na`, never `survived`; limits compared against "never happened" (a sentinel reference) or an unset bank (limit <= 0) are not mutable.
* The rule tests (`tests/rules_core.rs`, `rules_state.rs`) probe every cycle-measured limit at three data rates (1600 / 3200 / 6400 Mbps) one even command slot below and exactly at the limit, on BOTH clock-count parities (second pass after a CK sync-off / odd-edge sync NOP), plus BL48 and write-link-protection variants for tWTR; `tests/lits.rs` sweeps the picosecond literals (power-up waits, power-down exit pulse widths, CK restart windows, the PRAC activation window) in steps of one UI (< 1 ns) across the limit.

## Real gaps found and closed by this run

First run: 69 killed / 35 survived. Survivors were (a) classification bugs in the hook (absolute limits compared with an odd cycle; sentinel and zero references; a literal never at a boundary), and (b) real gaps: no at-limit positive for the power-up waits (tINIT1-4, tPW_RESET, tINIT5), no boundary on the power-down exit literals (tCSPD, tCSL, tCSH, tCKCSH, tCKSNCPRE, tXP), no boundary on the PRAC window (tABO_ACT), the RFM durations (tRFMab, tRFMpb), the refresh burst limit with REFdb weights, tCKSNOFF at an odd gap, tWTR_L after a BL48 write and with write link protection, a PRE-to-REF boundary of tRPpb, and tRAS(max). Each now has a boundary pair; the suite grew from 94 to 109 tests.

## Not applicable (equivalent mutants), with the reason

| Mutants | Why they cannot be observed |
|---|---|
| tCCD, tPPD, tRRD, tFAW, tSR, tSRX_MR, tWRWTR, tXSR, tZQLAT, tZQPD, tCMDPD, tMRR, tMRW, tCASOFF2WS, tdbR2dbR_L, tRFCab, tRAS, nWTP, WRA->ACT, tRPpb, tRFMpb, tXP, tCKSNC (-1 or +1 as listed in the tsv) | the offset moves the limit between two values of the same lattice slot (limit odd and offset -1, or limit even and offset +1, for even-spaced commands; the other parity for absolute limits), so no reachable measured value changes its verdict |
| tdbR2act -1, tRRD -1 | the limit is 3 nCK at 1600 Mbps (7.5 ns) and the smallest spacing of an ACT-2 after a refresh command is 4 nCK: the floor in the hook |

## Limits of this evidence

* The mutation targets are the limits checked through `need` / `chk_t` / `lit`. Rules whose check is a state or sequence test (ACT pairing, CS/CA X, WS duplicates, CBT/CS-training command filter, parity, MR combinations, link ECC) are covered by the catalogue gate and their negative tests, not by an offset.
* Unit-level only: the E2E runs are not mutated.
