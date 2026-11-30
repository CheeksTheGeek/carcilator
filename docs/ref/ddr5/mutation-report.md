<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation report of the DDR5 timing checker

Tool: `tools/ddr5/mutate.py` (cargo feature `mutation`, `crates/ddr5/src/mutation.rs`). Every numeric limit the checker consults is offset by
+1 and -1 (nCK for the limits that go through `Device::need`, ps or counts for the literal limits `lit:*`), the test binaries (chk, func, kat,
scenario, catalogue) run with `DDR5_MUTATE=<kind>:<name>:<delta>`, and the mutant is `killed` when a test fails. `na` would mean the limit
was never consulted by any test (a coverage gap). Results: `mutation-results/full-run.tsv`.

## Final run (2026-11-29, JESD79-5 2020 Jul limits)

| | count |
|---|---|
| mutants (89 rules: 51 numeric rules via `need` x 2 + 19 literal limits x 2 = 140) | 140 |
| killed | 134 |
| survived, all explained | 6 |
| survived, unexplained | 0 |
| na (limit never consulted) | 0 |

The 38 rules without a numeric limit passed to `need` (event and value rules: STATE, X(*), CMD(RFU), CS_n(*), MR(*), MRW(all banks idle),
PDA(select), WL(mode), RDTRAIN(mode), REFsb(mode), ZQ(order), CRC(write), tWPRE(pattern)) have no `rule:` mutant: they are exercised by
their CHK negative and positive cases (`tests/chk.rs`, 101 cases, `rule_set_is_complete` fails when a rule has no case). The numeric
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
