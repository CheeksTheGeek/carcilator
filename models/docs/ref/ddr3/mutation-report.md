<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# DDR3 checker mutation report

`tools/ddr3/gen_mutation_targets.py` derives every limit the checker reads (timing rows, `need` rules, `lit` keys: 122 targets) and `tools/ddr3/mutate.sh` offsets each by +1 and -1 (nCK and ps for a timing row, one nCK for a rule limit, one unit
for a literal; `DDR3_MUTATE`, cargo feature `mutation`, crate `ddr3/src/mutation.rs`). Stage 1 runs the CHK suite, stage 2 every test binary. Result of the last run (`tools/ddr3/mutation-results.tsv`, 244 mutations):

| status | count |
|---|---|
| killed (CHK suite) | 189 |
| killed (stage 2: KAT, feature, edge and smoke tests) | 33 |
| not applicable (the mutated row cell does not exist) | 14 |
| survived, explained below | 8 |
| survived, unexplained | 0 |

## Not applicable (14)
A row cell that is not a resolved time (the mutation hook leaves it unchanged, the marker file is never written): `tCH(abs)` / `tCL(abs)` / `tDSS` / `tDSH` / `tWPRE` / `tWPST` max (the table has no maximum), `tRDPDEN` min (an expression of RL; its
limit is mutated as `rule:tRDPDEN`, which is killed).

## Explained survivors (8)
* `tACTPDEN`, `tPRPDEN`, `tREFPDEN` (param min -1 and rule -1; 6 survivors): the limit is 1 nCK, so -1 makes it 0, and a limit of 0 can never be violated (the earlier edge is the command itself). The +1 mutations are killed by the at-limit positive tests (`chk_positive_only_rules`).
* `tDSS` min +1 and `tDSH` min +1 (2 survivors): the limits are implied by tDQSS(max) + tDQSH(max) = 1 - tDSS and tDQSS(min) + tDQSH(min) = tDSH: a waveform that meets tDQSS and tDQSH to the picosecond is at most 1 ps inside tDSS / tDSH, so no
  legal waveform sits exactly at their limit and no violation of them occurs alone (CHK lists tDQSH / tDQSL as shadow rules of both). The -1 mutations are killed by the negative tests.

## Survivors killed by dedicated tests (`crates/ddr3/tests/edge.rs`)
`init.clock_cycles` (slow clock where 5 tCK binds), `init.clock_ps` (shaved by 1 ps), `init.reset_pulse`, `tPD(max)`, `tREFI(postpone)` and `tREFI` (an edge 1 ps late), `tREFI_pullin` (ten back-to-back REF), `ODTH8`, `tAONPD` / `tAOFPD` (tCK 1999 / 2000 ps),
`tCK(DLL_OFF)` (7999 ps), `tCPDED` (second edge), `tDQSS` min, `tDQSH` / `tDQSL` min, `tJIT(per)` min; and the `tRFC` rule (the check ran only inside the window; now unconditional).

**Re-run 2026-12-02** (after the HDMI / SD NAC-gap / DDR3 INIT-NOP model fixes, every mutant under `prlimit --as=8589934592 -- timeout`): `tools/ddr3/mutate.sh` gives the same 244 rows with the same statuses as `mutation-results.tsv` (189 killed, 33 killed-stage2, 14 na, 8 survived), no kill by a crash / time-out (no `exit` in the killed-by column).
