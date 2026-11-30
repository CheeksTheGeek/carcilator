<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# TileLink protocol and network checkers: mutation report

Question: would the `tilelink` test suite notice if one rule of the per-link protocol checker (`crates/tilelink/src/check.rs`) or of the
network checker (`net.rs`, rules N-1 .. N-7: routing, source / sink remapping, decode errors) were dropped, inverted, or had one limit moved
by one? A mutant is **killed** when some test fails and **survives** when every test passes.

**Answer: yes, for all of them, after eight gaps were closed.** Over the 49 rules (42 link, 7 network): 49 of 49 rule-disabled mutants,
18 of 18 per-site mutants, 18 of 18 limit mutants (9 limits, each +1 and -1) and 43 of 43 guard-inversion mutants are killed; 9
report sites are not invertible (`match`, `if let`, `let`) and are covered by their per-site / rule-level mutant. **0 unexplained.**
Per-mutant results: `mutation-results.tsv`.

## Method

Same hook and runner as every bus-family checker (`docs/ref/wishbone/mutation-report.md`, section Method): `crates/busmut`, feature
`mutation` (off by default), funnels `check.rs::Checker::v` and `net.rs::NetMon::v`, `BUSMUT=off:tilelink/<file>:<Rule>[@file:line]`,
`BUSMUT=lit:<key>:+1|-1`, `tools/mutate/run.sh tilelink <out.tsv>` (census-gated; stage 1 = `tl_rules`, stage 2 = `tl_net`,
`tl_models`, `tl_bridges`, `tl_coherent`, `tl_uncached`), `tools/mutate/invert.sh tilelink <out.tsv>`, targets
`tools/mutate/targets-tilelink.txt` from `tools/mutate/gen_targets.py tilelink [--check]`, limits `tools/mutate/lits-tilelink.txt`
(inventory `tools/mutate/limits.py tilelink`).

## Totals

| kind | mutants | killed | killed in stage 1 | killed in stage 2 | explained | unexplained |
|---|---|---|---|---|---|---|
| rule disabled (42 link + 7 net) | 49 | 49 | 42 | 7 | 0 | 0 |
| one report site disabled | 18 | 18 | 14 | 4 | 0 | 0 |
| limit +1 / -1 (9 limits) | 18 | 18 | 18 | 0 | 0 | 0 |
| guard inverted | 43 | 43 | 43 | 0 | 0 | 0 |
| guard not invertible | 9 | - | - | - | 9 | 0 |

The network rules (N-1 .. N-7) and the net.rs sites are killed by `tl_net` (stage 2: it is the network crate's own suite), the link rules by `tl_rules`.

## Real gaps found and closed

The first run killed 45 + 9 of the rule / site mutants; 4 report sites were hidden by a sibling site of the same rule (`ASizeRange@378`,
`ASizeRange@384`, `ResponseMismatch@456`, `DecodeError@248`: the scenario reached the rule but dropping one of its sites changed no
verdict) and 4 were never reached (`ValidInReset@270`, `ResponseNoRequest@432`, `ResponseMismatch@435`, `SinkRemap@287`). Four limit
mutants survived (`rst_min` -1, `pmax_d` -1, `timeout` +1 and -1). New tests, each with a clean twin:

| test | closes |
|---|---|
| `a_size_range_link_maximum_and_tl_ul_single_beat_are_separate_checks` | `ASizeRange@378`, `@384`, `a_max_size`, `ul_single_beat` |
| `response_size_must_match_the_request_size`, `release_ack_needs_a_release_of_the_same_size` | `ResponseMismatch@435`, `@456` |
| `valid_in_the_first_reset_sample_is_the_drive_of_the_cycle_before`, `reset_released_with_valid_asserted_at_the_first_edge` | `ValidInReset@270`, `reset_first_sample` |
| `grant_param_ranges_up_to_cap_ton_and_every_other_response_has_param_zero` | `pmax_d` -1, `pmax_ab`, `pmax_c` |
| `reset_must_last_at_least_100_cycles` | `rst_min` +1 / -1 |
| `timeout_is_reported_on_the_cycle_after_the_limit` | `timeout` +1 / -1 |
| `unmapped_request_forwarded_to_an_outer_link_is_a_decode_error` (tl_net) | `DecodeError@248` |
| `outer_grant_ack_without_an_inner_one_is_a_sink_remap_violation` (tl_net) | `SinkRemap@287` |

No checker defect was found; the checker source differs from the unmutated tree only by the hook; no limit was widened.

## Explained

* **Guards not invertible** (9: `check.rs:432`, `:529` `match`, `:442` `let`, `:466` `if let` chain; `net.rs:261`, `:287`, `:310`, `:330`
  `match`, `:272` `if let` chain): no single boolean to negate. Each guards a report that is also a per-site or rule-level
  mutant, killed above.
* **Open comparison lines** (`tools/mutate/limits.py tilelink --open`, 11 lines) are structure, not limits: end-of-run and liveness
  tests on "anything in flight" (`check.rs:234`, `:280`), "more than one beat" (`:329`), burst counters at zero (`:339`), the Intent /
  Acquire parameter-count match arms (`:367`-`:369`), power-of-two alignment masks (`:374`, `:399`), the active-lane mask (`:477`) and the
  agent-shift configuration test (`:511`). A `+/-1` form of such a test is the inversion of the guard, which the guard-inversion run kills
  wherever a report hangs off it.

## Bridges and crossbar

`bridge.rs`, `xbar.rs`, `hub.rs`, `cache.rs` (TileLink bridges, crossbar, hub, caches) are tested by `tl_bridges`, `tl_coherent`,
`tl_uncached`, `tl_models` and the gates `tools/tilelink/run_all.sh`, `tools/bridges/run_all.sh`; their checkers are the TileLink link
and network monitors mutated above. See `docs/ref/amba/mutation-report.md`, section "Bridges, crossbars and coherent systems".
