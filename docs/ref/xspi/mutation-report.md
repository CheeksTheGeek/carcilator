<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# xSPI mutation report

`tools/xspi/mutate.sh limits|source <out.tsv>`. Scope: the checker (`crates/xspi/src/checker.rs`) and the SFDP validator (`crates/xspi/src/sfdp.rs`); the device model is judged by
behaviour tests, the end-to-end runs and the independent SV references, not mutated.

## Part 1: timing limits moved by +-1 ps (`XSPI_MUTATE`, feature `mutation`)

17 limits x 2 directions = 34 runs of the whole test suite (`tools/xspi/mutate.sh limits`): **32 killed** (all by `tests/rules.rs`, tPERIOD also by the model / protocol / scripts tests),
**2 survived, both equivalent**: `tCSLDSL -1` and `tDSTCSL -1`. Both limits are 0 (Table 25: min 0); the mutation clamps at 0, so "-1" is the unmutated limit (marker applied, behaviour identical).

## Part 2: source mutants (`tools/mutate/mutate.py`, disable / condition / guard / literal / comparison / logic)

160 mutants of the final tree: **154 killed, 6 survived, all equivalent** (arguments below). Earlier rounds (182 mutants, 32 then 7 survivors) produced the tests
`unrelated_activity_does_not_move_setup_or_hold`, `releasing_the_bus_counts_as_the_end_of_the_hold_window`, `a_ds_that_is_never_released_is_caught_at_the_next_sample_after_tcshdst`,
`the_last_read_io_change_after_the_final_ds_edge_is_judged_against_trq`, `p7_sfdp_reads_are_4_byte_aligned` (odd addresses),
`p8_is_not_raised_for_clockless_pulses_unknown_commands_and_is_raised_after_one_edge`, and three simplifications that removed redundant code (second tCSHCKH branch implied by
tCSLCKH, the address fold reduced to its last byte, the redundant TruncCmd guard).

| Mutant | Why it is equivalent |
|---|---|
| `checker.rs:184 lit 0->1` (`p.c_oe != 1` in the controller-change test) | differs only when the controller drives nothing before and after a sample (both enables 0) and IO changes (the target drives). A pending hold edge cannot exist then: the controller's release is itself a counted change and consumed it; the setup reference is replaced by the controller's next drive start, which is also a counted change. |
| `:267 lit 0->1` and `:267 cmp > -> >=` (`edges > 0` before tCKLCSH) | `last_fall` is `Some` only after a falling edge, i.e. `edges >= 2`; the guard is redundant for every input. |
| `:276 lit 0->1` (`unwrap_or(0)` of the DS-low duration) | the value is only compared with tDSLCSH (>= 4000 ps) and printed; 0 and 1 are both below it. |
| `:284 cmp > -> >=` (`ti > e` at the end-of-data check) | `ti == e` gives `ti - e = 0`, never above tRQ: the two guards agree. |
| `:470 lit 0->1` (`unwrap_or(0)` of the last modifier byte) | only reached for commands with at least one modifier byte (`bytes` is non-empty), the default is never used. |

## Environment findings

* `tools/mutate/mutate.py --cap-as` referenced an undefined variable (`capk`) and crashed every worker at its first result; fixed (cap hit detected from the output).
* The debug-profile baseline of the mutation run exposed a shift overflow in the device and checker byte assembly (`u8 << 8` in the 8-lane modes; masked silently in release): fixed with `checked_shl`.
