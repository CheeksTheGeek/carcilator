<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Per-rule test coverage: negative, at-limit, exact

For every one of the 69 rules of `rules.md` the three required cases: neg = grossly wrong (exactly that rule reported), limit = the legal extreme (nothing reported), exact = one unit beyond the
limit (exactly that rule reported). The unit is what the rule measures: a picosecond for timing rules, an octet, a list entry, a b/s, a ppt, a table entry. Where the standard gives no numeric
limit the "limit" case is the nearest legal case (V2, V4, V5, C4, B3, B4 and TSN-U1; U1 has no limit at all, its neg case is a clean log). Each row names the gate that fails when a rule loses a case.

| Rules | Cases in | Gate that fails when a case is missing |
|---|---|---|
| G1 .. G5, G10, S1 .. S4, C1, C7 | `tests/port.rs` `cases()` (K::Neg / K::AtLimit / K::Over) and `guard_band_at_a_second_cycle_and_with_credit`, `overrun_counter_boundary` | `port::coverage` |
| G6 .. G9, C2 .. C6 | `tests/config.rs` (`gate_list_rules`, `cbs_config_rules`, `gated_idle_slope`, `c6_one_unit_over_the_rate`) and the table in `every_configuration_rule_has_its_negative_limit_and_exact_case` | that test (round 4) |
| U1 | `tests/config.rs::the_pin_rule_reports` | the test itself |
| V1 .. V5 | `tests/vlan.rs` `v1_` .. `v5_` | one test per rule; V2, V4, V5 are tables, so "exact" is one entry off |
| F1 .. F8 | `tests/psfp.rs` per-rule cases | `psfp::coverage` |
| P1 .. P5 | `tests/preempt.rs` `cases()` | `preempt::coverage` |
| BR1, BR2, E1 .. E4 | `tests/bridge.rs` `cases()` (exactly 3 per rule) | `bridge::coverage` |
| B1 .. B5 | `tests/bmca.rs` `cases()` plus the second edges of announceReceiptTimeout (2 .. 255) | `bmca::coverage` |
| A1 .. A18 | `tests/gptp.rs` `cases()` plus `a8_and_a18_...`, `a14_...`, `a16_...` | `gptp::coverage` |

## Gaps found in round 4 and closed

* G6 .. G9 and C2 .. C6 had at-limit and exact cases but not a gross-negative case for each, and nothing would have noticed a missing one (`port::coverage` skips them by name). The table test now holds all
  three cases for each of the nine rules and checks that the nine are in the catalogue.
* U1 had only the reporting case; the empty-log negative is asserted.
* The source mutation of `bridge`, `bmca`, `preempt`, `sched` and `monitor` found untested edges (priority1 255, the `supersedes` test of 10.3.5, the one-based port numbers of the vectors, the
  Passive comparison, class 0 in the whole-port check, an odd IPV, express delay for addFragSize, hold-window loop edges, the frame builder layout, every flag bit of the PSFP loader,
  mPackets of exactly four octets). Each is named, with its test, in `mutation-results/round4-source-mutation.md` (`tests/round4.rs`, `tests/monitor.rs`).

## Not covered by a ps-exact case, and why

* TSN-G5 (OverrunCount), TSN-G10 (ConfigChangeError) and the counters of TSN-F8 count events: their "exact" case is one count off, which is the unit of the rule, not a picosecond.
* The structural rules V1 .. V5, C4, B1, B3, B4 and F7 compare tables, orderings or outcomes, not times; their exact case is one entry, element or frame off.
