<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR6 timing checker: mutation report

Question: would the `gddr6` test suite catch a WRONG limit in the checker? Every limit is offset by one nCK (one clock; for ps rows the resolved ps value moves by
one tCK) and the suites (`tests/rules.rs`, `tests/func.rs`) are run; a mutant is **killed** when a test fails, **survives** when everything passes, `n/a` when the
mutation marker never fired.

## Method

* Hook: `crates/gddr6/src/mutation.rs` (cargo feature `mutation`, off by default; a unit test guards the manifest). `GDDR6_MUTATE` =
  `rule:<rule name>:<d>` (the final limit handed to `Device::need` / `need_ps`, or the explicit `tWR` / `tFAW` hooks), `param:<timing.toml row>:min|max:<d>` (a
  resolved row), `lit:<key>:<d>` (a literal of the checker: 9 x tREFI postponement and active time, the 10-REFab burst, the two initialization REFab).
  The device checker uses `Timings::resolve_checker`; `Device::timings()` stays pristine, so tests derive their boundaries from the true limits.
* Runner: `tools/gddr6/mutate.sh <out.tsv> [targets] [cores]` (4 workers on cores 1-4, release build, one process per mutant). Targets from
  `tools/gddr6/gen_mutation_targets.py`: a `rule:` target only for rules whose limit really passes through `need` / `need_ps` (Protocol rules, MHz rows and
  literal limits cannot be offset that way and were the 180 spurious `n/a` of the first report), the 3 `lit:` keys, and every non-MHz row side of
  `timing.toml`: 158 targets x 2 directions = 316 mutants. Classification: `tools/gddr6/classify_survivors.py`.
* Exact boundaries: where a limit is in ps the scenarios place the pins to the picosecond (`tests/common/neg.rs`: `frozen` / `drive` / `ck` drive CK, CA, CKE_n
  at arbitrary times; the tABREF / tREFI(postpone) / tXSH scenarios evaluate the device at exactly `limit` and `limit + 1 ps`).

## Result (final state; the whole list was rerun on the merged tree with 6 workers: the same 211 killed / 105 survived, all explained)

| | first report | final run |
|---|---|---|
| mutants | 484 | 316 |
| killed | 159 | **211** |
| n/a | 180 | **0** |
| survived | 145 | 105 |
| of which equivalent: row never read by the checker | 92 | 96 (48 rows x 2) |
| of which equivalent: proven below | 0 | 9 |
| unexplained | 53 | **0** |

`mut3.tsv` (210 killed, 106 survived) was followed by a strengthened tWCK2TR scenario that kills the one remaining open mutant (`param:tWCK2TR:min:+1`,
confirmed by a rerun of that target: both directions killed), giving 211 / 105.

## Survivors, all explained

**96 mutants = 48 rows the checker never reads** (their values are data: documentation of the standard, defined-here placeholders for electrical or analog
parameters, or limits taken from `Options` / MR decode instead of the row): tADR.max, tADZ.max, tAPW.min, tCCDL3.min, tCCDL4.min (the tCCDL clocks come from
MR3), tCKEH.min, tCKEPW.min, tCKES.min, tCTEN.max, tDCC.min, tDIPW.min, tDIVW_PLLOFF.min, tDQDQI.max, tDQDQO.max, tHEX.min, tINIT1.min / tINIT2.min (the
checker uses `Options::init1_ps` / `init2_ps`, set by every power-up test), tRAS_max.max (the 9 x tREFI literal is `lit:ras_max_mult`, killed), tREF.max,
tREFIPB_16.max, tREFIPB_8.max, tVALTEMP.min, tVOFF.min, tVREFC.min, tVREFC2.min, tVREFD.min, tVREFD2.min (VREF settling: no observable effect, the dead state
was removed), tVS.min, tWCK2CKPIN.min / .max, tWCK2DQI / tWCK2DQO min / max, tWCK2PH.min, tWCKH / tWCKL min / max (duty cycle, see `declared_unchecked`),
tWCKHTR min / max, tWCK_DDR / tWCK_QDR min / max, tWRIDOFF.min, tWRIDON.max, tWRTLT.min.

**9 mutants proven equivalent:**

* `rule:tRFC:-1`: the `need(Rule::tRFC, ...)` of REFab-to-REFab at one clock short is also reported, as the same rule, by the generic "command during REFab" check
  of `common_checks` (a REFab is a command). The `+1` direction is killed.
* `rule:tCKESR:+-1`: the `need` floor `tCKSRE + tCKSRX` clocks is dominated by the `tCKESR` ps check next to it at every grade (guarded by a test in
  `common::neg::limit_rules`, which fails if a row change breaks the domination); the tCKESR limit itself is pinned by `chk(tCKESR)` (kills `param:tCKESR`).
* `param:tCK:max:+-1`: the 20 ns maximum is never read: in the model a period above 4 tCK is a CK stop (reported outside self refresh), not a slow clock.
* `param:tWCK2CKSYNC:min:+-1`, `param:tWCK2CK:min:+-1`: the windows are symmetric (+-x ps); the checker compares `|error|` against the max side only, so the
  min side is never read (the max sides are killed).

## Gaps of the mutation method

* A MHz row (fCKBG, fCKPIN, ...) is not mutable by clocks (the grade tCK is the knob); its boundary is pinned by `freq()` / `BG(required)` at tCK one step
  either side of the limit.
* The `lit:` targets cover the literals that are limits of the standard; structural literals (4-deep ACT window of tFAW, 2-clock mask windows) are not offset.
