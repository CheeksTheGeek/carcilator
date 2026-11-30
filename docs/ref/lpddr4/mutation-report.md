<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR4 checker mutation report

Run: `tools/lpddr4/gen_mutation_targets.py`, then `tools/lpddr4/mutate.sh` (4 workers) on the commit that adds this file.
Every limit the checker enforces (75 names passed to `Device::lim` / `Device::need`) is offset by +1 ps, -1 ps, +1 clock and -1 clock
(the clock period of the evaluation), only inside `Device::lim`. `Timings::ps` is not mutated, so the tests' expected boundaries are not
shifted and no limit is offset twice. A mutant is killed when the `chk` rule cases (stage 1) or the `func`/`kat`/`smoke` suites (stage 2)
fail; "survived" means the limit was evaluated and nothing failed; no mutant was "never evaluated".

Result: 300 mutants = 214 killed in stage 1 + 1 killed in stage 2 + 85 survived.

* Clock mutants (150): 146 killed, 4 survived (class C: tRC +1/-1, tINIT4 +1, tSR +1).
* Picosecond mutants (150): 69 killed, 81 survived (classes A and B).

Legend: K killed by chk, K2 killed by stage 2, S survived. "L mod tCK" is the limit at LPDDR4-3200 (tCK 625 ps) modulo one clock.

## Why a picosecond mutant can survive (classes A and B)

Two CA commands are sampled on CK rising edges, so any separation the checker measures between them is a multiple of tCK. A +1 ps mutant of
a limit L changes the verdict only for a separation d == L, a -1 ps mutant only for d == L-1 (integer ps).

* A. A -1 ps mutant survives whenever no stimulus has d == L-1. The rule cases place the bad stimulus one clock before the first legal clock,
  never one picosecond before the limit. These limits have both clock mutants killed (the limit is enforced and tested at clock
  resolution); the residual is only the sub-clock resolution.
* B. A +1 ps mutant survives where L is not a multiple of tCK (no clock-grid separation equals L) or, for the CKE / CS / clock-stop limits,
  where the stimulus is placed on the tCK/4 pin grid (setup = edge - tCK/4), so d is never exactly L although L = 0 (mod tCK).
  These limits also have both clock mutants killed.

Every class A/B row has the +1/-1 clock mutants of the same limit killed, so none is a missing check. They are explained, not
eliminated: killing them needs a stimulus at the exact picosecond boundary, which clock-sampled commands cannot express (see Gaps).

## Class C: survivors of a clock mutant

* tRC (+1/-1 clock): ACT to ACT of one bank. tRC = tRAS + tRPpb (Table 88: 60 = 42 + 18 ns) and both are enforced separately, so for
  any stimulus that precharges between the two ACTs the tRC check is implied; it is kept because Table 88 lists the row. Equivalent mutant.
* tINIT4 (+1 clock): the check is `edges >= 5 || run >= limit`; the clock-time branch is only reached when five edges take less than
  five tCK, which no test produces. The -1 clock mutant is killed through the edge count. Equivalent for a clocked stimulus.
* tSR (+1 clock): the stage 1 and 2 stimuli keep more than one clock of slack above tSR. Not proven equivalent: listed as a gap.

## Per-limit table

| limit | L at 3200 (ps) / L mod tCK | ck +1/-1 | ps +1/-1 |
|---|---|---|---|
| AP(precharge) | derived | K/K | S/S |
| TdIVW_total | derived | K/K | K/S |
| tCAENT | 250000 / 0 | K/K | K/K |
| tCCD | 5000 / 0 | K/K | K/S |
| tCCDMW | 20000 / 0 | K/K | K/S |
| tCH(abs) | derived | K/K | K/K |
| tCK(abs) | derived | K/K | K/K |
| tCKCKEH | 1875 / 0 | K/K | S/S |
| tCKE | 7500 / 0 | K/K | K/S |
| tCKEHCS | 7500 / 0 | K/K | K/S |
| tCKELCK | 5000 / 0 | K/K | S/S |
| tCKELCS | 5000 / 0 | K/K | K/S |
| tCKFSPE | 7500 / 0 | K/K | S/S |
| tCKFSPX | 7500 / 0 | K/K | S/S |
| tCKPRECS | derived | K/K | K/S |
| tCKPSTCS | 7500 / 0 | K/K | S/S |
| tCL(abs) | derived | K/K | K/K |
| tCMDCKE | 1875 / 0 | K/K | S/S |
| tCSCKE | 1750 / 500 | K/K | S/S |
| tCSCKEH | 1750 / 500 | K/K | S/S |
| tCS_VREF | 1250 / 0 | K/K | K/K |
| tDHtrain | 2000 / 125 | K/K | K/K |
| tDQSCKE | 10000 / 0 | K/K | K/K |
| tDQSH | derived | K/K | K/K |
| tDQSL | derived | K/K | K/K |
| tDQSS | derived | K/K | K/K |
| tDSH | derived | K/K | K/K |
| tDSS | derived | K/K | K/K |
| tDStrain | 2000 / 125 | K/K | K/K |
| tESCKE | 1875 / 0 | K/K | S/S |
| tFAW | 40000 / 0 | K/K | K/S |
| tINIT1 | 200000000 / 0 | K/K | K/K |
| tINIT2 | 10000 / 0 | K/K | K/K |
| tINIT3 | 2000000000 / 0 | K/K | K/K |
| tINIT4 | 3125 / 0 | S/K | S/S |
| tINIT5 | 2000000 / 0 | K/K | S/S |
| tMPCWR | derived | K/K | S/S |
| tMRD | 14000 / 250 | K/K | S/S |
| tMRR | 5000 / 0 | K/K | K/S |
| tMRRI | derived | K/K | S/S |
| tMRW | 10000 / 0 | K/K | K/S |
| tMRWCKEL | 14000 / 250 | K/K | S/S |
| tOSCO | 40000 / 0 | K/K | K/S |
| tPPD | 2500 / 0 | K/K | K/S |
| tPW_RESET | 100000 / 0 | K/K | K/K |
| tRAS | 42000 / 125 | K/K | S/S |
| tRAS(max) | 70200000 / 0 | K/K | S/S |
| tRC | derived | S/S | S/S |
| tRCD | 18000 / 500 | K/K | K2/S |
| tREFI(burst) | derived | K/K | S/K |
| tREFI(postpone) | derived | K/K | S/K |
| tRFCab | 130000 / 0 | K/K | K/S |
| tRFCpb | 60000 / 0 | K/K | K/S |
| tRPab | 21000 / 375 | K/K | S/S |
| tRPpb | 18000 / 500 | K/K | S/S |
| tRRD | 10000 / 0 | K/K | K/S |
| tRTP | 7500 / 0 | K/K | K/S |
| tRTRRD | derived | K/K | K/S |
| tRTW | derived | K/K | K/S |
| tSR | 15000 / 0 | S/K | S/S |
| tVREFCA_LONG | 250000 / 0 | K/K | S/S |
| tWLDQSEN | 12500 / 0 | K/K | S/S |
| tWLH | 75 / 75 | K/K | K/K |
| tWLMRD | 25000 / 0 | K/K | S/S |
| tWLS | 75 / 75 | K/K | K/K |
| tWPRE | derived | K/K | K/K |
| tWPST | derived | K/K | K/K |
| tWRWTR | derived | K/K | K/S |
| tWTR | 10000 / 0 | K/K | K/S |
| tXP | 7500 / 0 | K/K | S/S |
| tZQCAL | 1000000 / 0 | K/K | K/S |
| tZQCKE | 1875 / 0 | K/K | S/S |
| tZQLAT | 30000 / 0 | K/K | K/S |
| tZQRESET | 50000 / 0 | K/K | K/S |
| tpbR2pbR | 60000 / 0 | K/K | K/S |

## Gaps

* No picosecond-exact boundary stimulus for the 81 class A/B mutants (the bench places commands on CK edges).
* tSR +1 clock has no test with SRX exactly one clock above the limit.
* Literal limits that bypass `Device::lim` (for example the tREFI base used for the REFpb rate) are not mutated.
