<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR6 timing checker: mutation report

Question: would the `gddr6` test suite catch a WRONG limit in the checker? Every limit is offset by one nCK / one ps (tighter and looser) and the
suites (`tests/rules.rs`, `tests/func.rs`) are run; a mutant is **killed** when a test fails, **survives** when everything passes.

## Method

* Hook: `crates/gddr6/src/mutation.rs` (cargo feature `mutation`, off by default; a unit test guards the manifest). `GDDR6_MUTATE` =
  `rule:<rule name>:<d>` (the final nCK limit handed to `Device::need`), `param:<timing.toml row>:min|max:<d>` (a resolved row), `lit:<key>:<d>`.
  The device checker uses `Timings::resolve_checker`; `Device::timings()` stays pristine, so tests derive their boundaries from the true limits.
* Runner: `tools/gddr6/mutate.sh <out.tsv> [targets] [cores]` (14 workers on cores 17-30, release build, one process per mutant); targets from
  `tools/gddr6/gen_mutation_targets.py` (242 targets x 2 directions = 484 mutants: all 126 rule names, every non-MHz row side). `n/a` = the marker never
  fired (the limit is not applied in any tested configuration). Classification: `tools/gddr6/classify_survivors.py`.

## Result (final state of this phase)

| | first run | final run |
|---|---|---|
| killed | 138 | **159** |
| n/a | 182 | 180 |
| survived | 164 | 145 |
| of which equivalent (row never read by the checker) | 92 | 92 |
| of which OPEN gap | 72 | **53** |

The first run exposed 19 real gaps that were closed with new boundary pairs in `tests/rules.rs` (REFab-to-REFab, REFab-to-PDE, same-bank-group
WRITE-to-READ (tWTRL), different-bank-group column spacing (tCCDS), REFpb-to-ACT (tRFCpb), REFab-to-LDFF (tREFTR), MR0 WR at the tWR limit, tINIT3, tLK).

**This phase does NOT reach 0 unexplained survivors.** 53 survivors are OPEN gaps (the checker reads the limit, no test pins it). By group:

* clock / CA-pin timing (tCK min/max, tCH, tCL, tAS, tAH): no negative test drives CK / CA with off-nominal edge times (needs a pin driver with edge control).
* WCK2CK stop / restart path (tWCK2MRS, tMRSTWCK, tWCK2TR, tWCK2CKSYNC min): the WCK-stop training sequence (Example 2, section 5.3) has no scenario;
  WCK2CK(PLL reset) -1/+1: the at-limit scenario has one clock of slack.
* lazy limits on a 496 ps lattice (tREFI max, tPD max, tABREF max, tCKESR -/+1 rule): the tests use margins of microseconds, not one clock.
* self refresh / hibernate / CA training details (tCKSRE, tCKSRX, tHSRF, CAT(pass)), VREF settling (tVREFC, tVREFC2, tVREFD, tVREFD2: register state only, no
  check reads them beyond the delay bookkeeping), tRTPS (bank groups disabled), tLK min (param twin of the PLL-reset rule).

The 92 equivalent survivors are rows of `timing.toml` that the checker never reads (WCK duty and jitter rows, tDQDQI/tDQDQO, tWCK2DQI/O ranges, the
electrical rows, hibernate / DCC / DVS rows, ...): their values are documentation of the standard or defined-here placeholders.
