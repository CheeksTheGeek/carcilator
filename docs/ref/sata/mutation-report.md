<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Serial ATA mutation report

Two drivers, both run on the tree of this report. **0 unexplained survivors; no equivalent mutants.** (sata5, 2026-12-07: DETO, Device Sleep enable and DevSleep_to_ReducedPwrState changed the checker; driver 1 was re-run in full on the new tree, 137 of 137 killed with 28 limits and 81 rules, and driver 2 on the changed regions only, see the end.)

1. `tools/sata/mutate.sh` (`tools/sata/mutation-results.tsv`): the 27 numeric limits hooked with `lim("<name>", ..)` in `crates/sata/src/checker.rs` (burst and gap limits of Table 59, the
   idle times, the 54.6 us / 873.8 us / 533 ns timers, the 10 ms COMINIT wait, the Partial / Slumber exit latencies, MDAT / DMDT, the ALIGNP interval of 254 Dwords, CONTP repeat and start-up counts, the frame
   length of 2 064 Dwords, the HOLDAP latency in ps, the PMACKP count range 4 .. 16, the NCQ depth, the SET FEATURES Count range, the grace in Dwords) each shifted by +1 and -1 (54 mutants), and every one of
   the 75 rules of `docs/ref/sata/rules.md` switched off (`off:<id>`): **129 mutants. The first run killed 128 and one survived**: `hold_latency:+1` (the limit of 24 / 20 Dword times in ps, one ps more): the
   test of L4 moved the HOLDAP in whole Dword slots, so it could not see one picosecond. Closed by the new test `l4_holda_latency_is_ps_exact` (`crates/sata/tests/rules_link.rs`: at 20 and 24 Dword times
   the HOLDAP one ps after the limit is reported at the HOLDP, at the limit and one ps before it is not). Re-run of the mutant: killed by `l4_holda_latency_is_ps_exact` (`hold_latency:-1` by `l4_holda_latency`).
   Final: **129 of 129 killed**, `tools/sata/mutate.sh` prints `unexplained: 0`.
2. `tools/mutate/mutate.py --pkg sata --files crates/sata/src/checker.rs --workers 14 --cap-as 8589934592 --no-baseline --stage1 "checker.rs=rules_oob,rules_link,rules_fis,code,catalogue"`
   (`tools/sata/mutation-source-results.tsv`): the source mutants of every rule emission site of the checker (`self.report(Rule::X, ..)`: disable, cond / invert of the nearest guard, a literal of the
   statement or its guards moved by +-1, comparison operators moved to their boundary twin, `&&` <-> `||`): **548 mutants built and run, 547 killed, 1 CFAIL** (`0xFFFF -> 65536` does not fit the `u16`
   it is compared with, not counted), **0 survived**. The stage 1 test binaries are the rule tests; a mutant that none of them kills runs the whole suite (session, fault isolation, bench).

Scope: the checker is where the 75 rules live, so it is the mutation target. The models (`phy.rs`, `link.rs`, `device.rs`, `host.rs`) are the stimulus side: a defect there changes behaviour the full-stack
session and the 69 fault runs observe, and the checker rules above are mutated; mutating the models themselves was not done.

## sata5 (rules P8 - P10, D9 - D11 and the extended P7; 81 rules)

* `tools/sata/mutate.sh` on the full tree (`tools/sata/mutation-results.tsv`): 28 limits (new: `deto`) x 2 + 81 rules off = **137 mutants, 137 killed, 0 survived, 0 not reached, `unexplained: 0`**.
* `tools/mutate/mutate.py ... --filter` on the changed regions of `checker.rs` (lines 420-470, 550-670, 1050-1070, 1180-1190, 1260-1280, 1460-1480 of the new file: the DEVSLP episode, the COMINIT
  handler, the SET FEATURES completion, the IDENTIFY words), 8 workers, `--cap-as 8589934592`, stage 1 = rule tests (`tools/sata/mutation-source-results-ds.tsv`): **162 mutants, 162 killed, 0 survived**. The
  unchanged remainder of the checker keeps the 548-mutant result above (its line numbers have moved, its code has not).

## sata6 (rules C14, C15; 83 rules)

* `tools/sata/mutate.sh` on the full tree (`tools/sata/mutation-results.tsv`): 28 limits x 2 + 83 rules off = **139 mutants, 139 killed, 0 survived, 0 not reached, `unexplained: 0`** (`off:SATA-C14` by `c14_ncq_read_has_no_auto_activate`, `off:SATA-C15` by `c15_ncq_setup_count_is_not_zero`).
* `tools/mutate/mutate.py ... --filter 'checker.rs:13(6[0-9])[:@]'` on the two new checks of `on_dma_setup` (`tools/sata/mutation-source-results-ncq.tsv`, stage 1 = rule tests): **11 mutants, 11 killed, 0 survived**.
