<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Avalon protocol checkers: mutation report

Question: would the `avalon` test suite notice if one rule of the Avalon-MM / Avalon-ST / credit / interrupt checkers
(`crates/avalon/src/mm/check.rs`, `st.rs`, `credit.rs`, `irq.rs`) were dropped, inverted, or had one limit moved by one? A mutant is
**killed** when some test fails and **survives** when every test passes.

**Answer: yes, for all of them, after nine gaps were closed.** Over the 50 rules (29 MM, 12 ST, 7 CR, 2 IRQ): 50 of 50 rule-disabled
mutants, 2 of 2 per-site mutants, 38 of 38 limit mutants (19 limits, each +1 and -1) and 49 of 49 guard-inversion mutants are killed;
2 report sites are not invertible (bare `else`) and are covered by their rule-level mutant. **0 unexplained.** Per-mutant results:
`mutation-results.tsv` (label, mutation spec, verdict, killing tests).

## Method

Same hook and runner as every bus-family checker (see `docs/ref/wishbone/mutation-report.md`, section Method): `crates/busmut`,
cargo feature `mutation` (off by default), one funnel per checker (`Checker::v`, `viol`), `BUSMUT=off:<crate>/<file>:<Rule>[@file:line]`,
`BUSMUT=lit:<key>:+1|-1`, `tools/mutate/run.sh avalon <out.tsv>` (census-gated, stage 1 = `av_rules`, stage 2 = `av_models`),
`tools/mutate/invert.sh avalon <out.tsv>` (guard inversion, one rebuild per mutant), targets `tools/mutate/targets-avalon.txt` from
`tools/mutate/gen_targets.py avalon [--check]`, limits `tools/mutate/lits-avalon.txt` (inventory: `tools/mutate/limits.py avalon`).

## Totals

| kind | mutants | killed | explained | unexplained |
|---|---|---|---|---|
| rule disabled (MM 29, ST 12, CR 7, IRQ 2) | 50 | 50 | 0 | 0 |
| one report site disabled | 2 | 2 | 0 | 0 |
| limit +1 / -1 (19 limits) | 38 | 38 | 0 | 0 |
| guard inverted | 49 | 49 | 0 | 0 |
| guard not invertible | 2 | - | 2 | 0 |

Killing tests: `av_rules` for every mutant (97 failing-test events); `av_models` never needed.

## Real gaps found and closed

The first run left one unreached report site (`SignalNotConfigured@363`) and 9 of 38 limit mutants alive: `mm_timeout`, `st_timeout`,
`cr_timeout` (+1 and -1: the tests sat one step inside every watchdog), `st_ready_allowance` (+1 and -1) and `mm_burst_one` (+1). New
tests in `crates/avalon/tests/av_rules.rs`, each with a clean twin:

| test | closes |
|---|---|
| `timeouts_are_reported_at_exactly_the_documented_cycle` | `mm_timeout`, `st_timeout`, `cr_timeout` +1 / -1 |
| `beginbursttransfer_is_required_from_burstcount_two_up` | `mm_beginburst_gt1` |
| `burst_boundary_applies_from_burstcount_two_up` | `mm_burst_one` |
| `st_ready_allowance_window_is_exactly_the_configured_length` | `st_ready_allowance` +1 / -1 |
| `writeresponsevalid_without_the_signal_is_a_configuration_violation` | `SignalNotConfigured@363` |

No checker defect was found; the checker source differs from the unmutated tree only by the hook; no limit was widened.

## Explained

* **Guards not invertible** (2, `mm/check.rs:355` and `:371`, a bare `else`): inverting an `else` has no condition to negate; the
  report each guards is killed as part of its rule-level mutant.
* **Open comparison lines** (`tools/mutate/limits.py avalon --open`, 11 lines) are bookkeeping, not limits: remaining-beat counters at
  zero (`mm/check.rs:316`, `:350`), the "no allowance configured" flag (`:386`), outstanding-credit counters at zero (`credit.rs:171`,
  `:194`, `:202`, `:223`), the watchdog-enabled flag (`credit.rs:226`), the history trim of the ST ready pipeline (`st.rs:89`, `:103`,
  `:297`) and statistics counters of the IRQ checker (`irq.rs:75`, `:87`, `:88`, `:91`). A `+/-1` form of a zero test is the inversion
  of the guard, and every report those lines guard is killed by the rule, per-site and inversion mutants above.

## Bridges

The Avalon <-> AXI bridge and the Avalon hosts / agents are exercised by `av_models` and the end-to-end gates
`tools/avalon/run_all.sh` and `tools/bridges/run_all.sh`; see `docs/ref/amba/mutation-report.md`, section "Bridges, crossbars and
coherent systems".
