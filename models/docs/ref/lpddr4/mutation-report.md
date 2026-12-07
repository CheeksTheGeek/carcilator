<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR4 checker mutation report

Run: `tools/lpddr4/gen_mutation_targets.py`, then `tools/lpddr4/mutate.sh <out.tsv>` (4 workers) on the commit that adds this file; the raw result is
`tools/lpddr4/mutation-results.tsv` and the table below is `tools/lpddr4/mutation_table.py` of it.
Every limit the checker enforces (110 names passed to `Device::lim` / `Device::need`, including the ones that reach `lim` through a variable) is offset by
+1 ps, -1 ps, +1 clock and -1 clock (the clock period of the evaluation), only inside `Device::lim`. `Timings::ps` is not mutated, so the tests'
expected boundaries are not shifted and no limit is offset twice. For a limit that is a count (RAAMMT, RAA decrement, the refresh unit limits 128 and 8 x
postponed) "1 ps" is one unit. A mutant is killed when the `chk` rule cases (stage 1) or the `exact` / `func` / `kat` / `smoke` suites (stage 2) fail
(a timeout is not a kill: no row ended with an exit code).

**Result (full rerun of all 220 targets on the merged tree, 6 workers, same outcome): 440 mutants = 297 killed in stage 1 (chk) + 143 killed in stage 2 + 0 survived + 0 never evaluated. Unexplained survivors: 0.**
Of these, 360 are the earlier run (258 stage 1 + 102 stage 2: exact; 78 of them also by kat, 1 by func) and 80 are the run over the 20 limits added with CBT mode 2 of
byte mode and the termination timing of the pins (tCACD_m2, tCBTRTW, tHZ2VREF, tDQSICYC_min/max, tVREFCA2_SHORT/MIDDLE/LONG, the read window tADR / tAD2DQ7 / tADSPW / tDQ7SH,
tODTon/off min/max, tCKELODTon_m2, tCKEHODToff, tODToffCBT, tODTonCBT): 39 killed by chk, 41 by stage 2 (16 + 16 by the picosecond probes of the write ODT and the CBT mode 2 ODT in
`tests/cbt2.rs`, 6 by the settling boundaries of `tests/cbt2.rs`, 3 by `exact`), 0 survived. The mutation hook sits on the device outputs too (`lim` around the read window and the ODT
windows), so a shifted output instant is a mutant; the stage 2 suite list of `mutate.sh` includes `cbt2`. (The previous run: 300 mutants, 215 killed, 85 survivors.)
Every stage-2 kill listed `exact::exact_scenarios` (78 also `kat`: its table-completeness test failed on the new, density-dependent tRFMab / tRFMpb rows until it was told they
are TBD for other densities; no kill depends on it).

Cell letters (`ck +1/-1` and `ps +1/-1`): K = killed by chk, E = killed by exact (the picosecond-exact suite), F = killed by another suite, S = survived (none).
A K cell may also be killed by exact; the letter is the first stage that killed it.

## What changed since the run with 85 survivors

* **Picosecond-exact suite** (`crates/lpddr4/tests/exact.rs`, 74 scenarios, each run as a legal variant at exactly L ps and a bad variant at exactly L - 1 ps, with
  the rule reported exactly). A limit L that is not a multiple of tCK, or a boundary one picosecond away, is reached by running a case of `tests/chk` (or a
  scenario of its own) on a clock period inside the latency band of LPDDR4-3200 (630..749 ps) and shortening the first n - 1 clock periods between the two events by
  a few picoseconds in total (never the last one: the clock the device measures at the second event stays the nominal one; at most 30 ps per period, tCK(abs) and
  tJIT(cc) hold). Pins that are not clock sampled (CKE, DQS) are placed at the picosecond directly (`gk`: the CKE edge moves earlier than its nominal quarter period
  before the clock edge). The clock period of each scenario is pinned in the file (`PINS`), not searched at run time: a mutated checker cannot pick a clock at
  which it happens to pass (a first version that searched let TdIVW survive for that reason). `search_clocks` (ignored test) regenerates the table.
* **tRC, tINIT4 (+1 clock), tSR (+1 clock) were not equivalent mutants** (the earlier report called them so). tRC: the case used one rounded clock count per
  term, tRAS + tRP both rounded up, which hid the sum; ACT, PRE exactly tRAS later and ACT exactly tRPpb after that is exactly tRC (tRC cannot be violated alone,
  the bad variant fires tRC with tRPpb). tINIT4: `edges >= 5 || run >= limit`; three stretched periods give a run of exactly 5 x the last period with only four
  edges, so only the time branch decides. tSR: SRX exactly tSR after SRE (the shadowing tCKEHCS fires with it at the limit; the set of rules is compared).
* **Limits that bypassed the hook** are routed through it: tWR (the PRE after a WRITE), the tREFI base (`trefi_eff`: the debt boundary, tRAS(max) = 9 x tREFI),
  RAAMMT, the RAA decrement; and the mutation target generator now lists the 11 limits that reach `lim` through a variable (tXSR, tXSR_abort, tFC_*, tXCBT_*,
  tVRCG_*, tVREFCA_SHORT) plus tRFMab / tRFMpb. They were hooked but not mutated before.
* Count limits: tREFI(burst) 128 units and tREFI(postpone) 8 x 8 units are hit with one REFpb unit (129 and 65 units).

## Why the remaining +1/-1 ps cells of some limits are killed by only one stage

* TdIVW_total: the checker halves the width with integer division (`w = W / 2`). At 625 ps W = 79 (odd): +1 ps changes w (chk kills it), -1 ps does not. At 650 ps
  W = 82 (even): -1 ps changes w (exact kills it), +1 ps does not. Both are killed; neither scenario alone kills both.
* tREFI(postpone) -1 ps (63 units) is killed by the eight-REFab case of chk, +1 ps (65 units) by the seven-REFpb case of exact.

## Per-limit table

| limit | ck +1/-1 | ps +1/-1 |
|---|---|---|
| RAA_dec | K/K | K/K |
| RAAMMT | K/K | K/K |
| tAD2DQ7 | K/K | K/K |
| tADR | K/K | K/K |
| tADSPW | K/K | K/K |
| tCACD_m2 | K/K | K/E |
| tCAENT | K/K | K/K |
| tCBTRTW | K/K | E/E |
| tCCD | K/K | K/E |
| tCCDMW | K/K | K/E |
| tCH(abs) | K/K | K/K |
| tCK(abs) | K/K | K/K |
| tCKCKEH | K/K | E/E |
| tCKE | K/K | K/E |
| tCKEHCS | K/K | K/E |
| tCKEHODToff | F/F | F/F |
| tCKELCK | K/K | E/E |
| tCKELCS | K/K | K/E |
| tCKELODTon_m2 | F/F | F/F |
| tCKFSPE | K/K | E/E |
| tCKFSPX | K/K | E/E |
| tCKPRECS | K/K | K/E |
| tCKPSTCS | K/K | E/E |
| tCL(abs) | K/K | K/K |
| tCMDCKE | K/K | E/E |
| tCS_VREF | K/K | K/K |
| tCSCKE | K/K | E/E |
| tCSCKEH | K/K | E/E |
| tDHtrain | K/K | K/K |
| TdIVW_total | K/K | K/E |
| tDQ7SH | K/K | K/K |
| tDQSCKE | K/K | K/K |
| tDQSH | K/K | K/K |
| tDQSICYC_max | K/K | K/K |
| tDQSICYC_min | K/K | K/K |
| tDQSL | K/K | K/K |
| tDQSS | K/K | K/K |
| tDSH | K/K | K/K |
| tDSS | K/K | K/K |
| tDStrain | K/K | K/K |
| tESCKE | K/K | E/E |
| tFAW | K/K | K/E |
| tFC_Long | K/K | K/E |
| tFC_Middle | K/K | K/E |
| tFC_Short | K/K | K/E |
| tHZ2VREF | K/K | K/K |
| tINIT1 | K/K | K/K |
| tINIT2 | K/K | K/K |
| tINIT3 | K/K | K/K |
| tINIT4 | E/K | E/E |
| tINIT5 | K/K | E/E |
| tMPCWR | K/K | E/E |
| tMRD | K/K | E/E |
| tMRR | K/K | K/E |
| tMRRI | K/K | E/E |
| tMRW | K/K | K/E |
| tMRWCKEL | K/K | E/E |
| tODToff_max | F/F | F/F |
| tODToff_min | F/F | F/F |
| tODToffCBT | F/F | F/F |
| tODTon_max | F/F | F/F |
| tODTon_min | F/F | F/F |
| tODTonCBT | F/F | F/F |
| tOSCO | K/K | K/E |
| tpbR2pbR | K/K | K/E |
| tPPD | K/K | K/E |
| tPW_RESET | K/K | K/K |
| tRAS | K/K | E/E |
| tRAS(max) | K/K | E/E |
| tRC | E/E | E/E |
| tRCD | K/K | E/E |
| tREFI | K/K | E/E |
| tREFI(burst) | K/K | E/K |
| tREFI(postpone) | K/K | E/K |
| tRFMab | K/K | K/E |
| tRFMpb | K/K | K/E |
| tRPab | K/K | E/E |
| tRPpb | K/K | E/E |
| tRRD | K/K | K/E |
| tRTP | K/K | K/E |
| tRTRRD | K/K | K/E |
| tRTW | K/K | K/E |
| tSR | E/K | E/E |
| tVRCG_DISABLE | K/K | K/E |
| tVRCG_ENABLE | K/K | K/E |
| tVREFCA2_LONG | K/K | F/F |
| tVREFCA2_MIDDLE | K/K | F/F |
| tVREFCA2_SHORT | K/K | F/F |
| tVREFCA_LONG | K/K | E/E |
| tVREFCA_SHORT | K/K | E/E |
| tWLDQSEN | K/K | E/E |
| tWLH | K/K | K/K |
| tWLMRD | K/K | E/E |
| tWLS | K/K | K/K |
| tWPRE | K/K | K/K |
| tWPST | K/K | K/K |
| tWR | K/K | E/E |
| tWRWTR | K/K | K/E |
| tWTR | K/K | K/E |
| tXCBT_Long | K/K | K/E |
| tXCBT_Middle | K/K | K/E |
| tXCBT_Short | K/K | K/E |
| tXP | K/K | E/E |
| tXSR | K/K | K/E |
| tXSR_abort | K/K | K/E |
| tZQCAL | K/K | K/E |
| tZQCKE | K/K | E/E |
| tZQLAT | K/K | K/E |
| tZQRESET | K/K | K/E |

## Scope

All limits listed are the ones the checker evaluates through `Device::lim`. Model decisions that are not limits of the specification and are not mutated
(thresholds defined here): the clock-stopped detection (a gap of more than 4 tCK + 8 ps between rising edges restarts the clock accounting), the 25 % period change
that separates a frequency change from jitter, the reporting dedupe of tRAS(max) (once per 100 ms). They are behaviour of the model, covered by the tCK(abs),
tCKELCK / tCKCKEH, tCKFSPE / tCKFSPX scenarios, not timing rules.
