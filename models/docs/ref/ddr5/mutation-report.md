<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation report of the DDR5 timing checker

Tool: `tools/ddr5/mutate.py` (cargo feature `mutation`, `crates/ddr5/src/mutation.rs`). Every numeric limit the checker consults is offset by
+1 and -1 (nCK for the limits that go through `Device::need`, ps or counts for the literal limits `lit:*`), the test binaries (chk, func, kat,
scenario, catalogue) run with `DDR5_MUTATE=<kind>:<name>:<delta>`, and the mutant is `killed` when a test fails. `na` would mean the limit
was never consulted by any test (a coverage gap). Results: `mutation-results/full-run.tsv`.

## Final run (rerun of the whole list on the merged tree, 6 workers, same outcome; 2026-11-30, JESD79-5 2020 Jul limits, with the refresh management, MPSM, ECC/ECS, PPR, ODT and DFE limits)

| | count |
|---|---|
| mutants (rules via `need` / `need_ps` x 2 + literal limits x 2 + tCK(avg) x 2) | 168 |
| killed | 162 |
| survived, all explained | 6 |
| survived, unexplained | 0 |
| na (limit never consulted) | 0 |

The 28 mutants added by the new features are all killed: `tRFM`, `tMPSMX`, `tDFE`, `tPGM_Exit`, `tPGM_sPPR`, `tPGMPST_sPPR` (nCK limits, killed by the CHK negatives and the picosecond-exact
cases of `tests/exact.rs`), `tPGMa`, `tPGMb`, `tPGMPST` (ps limits through `need_ps`; killed by `exact.rs`, the only place a clock period is not a multiple of the limit), the literals
`RAAMMT_n` (RAAMMT count), `ECS_EC0_min`, `ECS_RETC` (the EC0 and REC range edges of MR20 / MR19; `tests/ecc.rs` places 31 / 32 / 28 / 64 errors around them) and `tPGM_ps`, `tPGMPST_ps`
(the same limits as literals, exact.rs). The test binaries run in the order chk, func, features, ecc, ppr, odt, exact, kat, scenario, catalogue.

The rules without a numeric limit passed to `need` (event and value rules: STATE, X(*), CMD(RFU), CS_n(*), MR(*), MR(ODTL), MRW(all banks idle),
PDA(select), WL(mode), RDTRAIN(mode), REFsb(mode), ZQ(order), CRC(write), tWPRE(pattern), RAAMMT, ECS(manual), ECS(modechange), PPR(guardkey), PPR(entry),
PPR(command), PPR(select)) have no `rule:` mutant: they are exercised by
their CHK negative and positive cases (`tests/chk.rs`, 136 cases, `rule_set_is_complete` fails when a rule has no case). The numeric
limits of tCATM_CS_Exit, tCATM_Entry, tCSL, tCSL_SRexit, tCSTM_Entry, tDQSS, tECSc, tINIT1-4, tPW_RESET, tMC_MPC_Hold/Setup, tMPC_CS,
tRAS(max) and the tREFI postpone/burst limits are literals: they are mutated through their `lit:` keys.

## Explained survivors (equivalent at the pins)

| mutant | why it cannot be killed |
|---|---|
| `rule:tACTPDEN:-1` | tACTPDEN = 2 nCK equals the length of the ACT command: a PDE one clock after the ACT sits in its second cycle, so the limit cannot be missed by one nCK at the pins (CHK runs only the positive case). |
| `lit:tCATM_Entry_nck:+-1` | the checker compares against max(20 ns, tCATM_Entry nCK); the 20 ns term dominates at every grade, so the nCK term never decides. |
| `lit:tCATM_Entry_ps:+-1` | the 20 ns limit is observable only on the clock grid (48.08 clocks at DDR5-4800): +-1 ps changes no decision for any command edge. |
| `lit:tRAS_max_ps:+1` | 5 x tREFI1 = 19.5 us = 46875 clocks at DDR5-4800: ACT and PRE edges are on the grid, a limit one ps later gives the same decision. |

## History

The first run (before the checker's literal limits had mutation hooks) gave 120 killed / 4 survived / 78 na of 202 (`first-run-before-hooks.tsv`).
It drove: hooks for the literal limits (above), the 1 ps and at-limit init cases (`tINIT4 (1 ps)`, `tINIT5 (at limit, tXPR owed)`) that killed the
tINIT4_ps and tINIT5 survivors, and the rule table that separates event rules from numeric rules.
