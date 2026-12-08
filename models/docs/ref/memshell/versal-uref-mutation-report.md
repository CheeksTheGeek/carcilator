<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation of `crates/versal-uref/src/chk.rs` (the user refresh port monitor)

Command: `python3 tools/mutate/mutate.py --pkg versal-uref --files crates/versal-uref/src/chk.rs --region crates/versal-uref/src/chk.rs:1-255:chk --workers 6 --cargo-args=--release --stage1 "chk.rs=rules" --cap-as 8589934592`
(stage 1 = `tests/rules.rs`, then the whole suite: `faults`, `dram`). Debug baseline checked first: `cargo test -p versal-uref` (debug) passes. No `cap-timeout` kills.

| | mutants | killed | do not compile | survived |
|---|---|---|---|---|
| round 1 (`versal-uref-mutation-round1.tsv`) | 128 | 95 | 19 | 14 |
| round 2, the 14 survivors after 5 new tests (`versal-uref-mutation-round2.tsv`) | 14 | 14 | 0 | 0 |
| **total** | **128** | **109** | **19** | **0** |

The 19 that do not compile are `&&` -> `||` inside `if a && b && let Some(..) = ..` chains (a `let` cannot be an operand of `||`).
Survivors of round 1 and the test that kills each: the `ch` / `rank` placeholders of `report(..)` calls and the exact instant (`a_report_carries_its_instant_and_position`); a register write that keeps a channel disabled ending the changeover clock (`another_register_write_does_not_end_the_changeover_clock`);
the late-REF credit and the pending-count bookkeeping after UR-11 (`a_late_refresh_is_not_also_a_count_and_pays_only_its_own_credit`, `a_refresh_without_a_count_is_not_counted_as_serviced`); the ack clock of a request raised at the instant the previous ack falls
(`a_request_raised_as_the_ack_falls_has_its_own_ack_deadline`). Unexplained survivors: **0**; equivalent mutants: none were needed.
`model.rs` and `bench.rs` are not mutated (they are the system under test of the fault-isolation tests, not a checker).
