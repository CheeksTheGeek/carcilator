<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# TSN round 4: source mutation of bridge, monitor, bmca, preempt, sched

Driver `tools/mutate/mutate.py --pkg tsn` (8 workers, `--cap-as 8589934592`, `--timeout 600`, `--invert-regions`), files `crates/tsn/src/{bridge,monitor,bmca,preempt,sched}.rs`, each with a `--region` over its whole
length (`monitor.rs` has no emission statement of its own; its logic is reached only through the regions; the rule emission sites in the other files are covered by both the emission and the region mutants).
Mutant kinds: emission disable / condition false / guard inversion / literal +-1 / comparison twin / `&&` <-> `||`. Mutants run in DEBUG; before the run `cargo test -p tsn` (debug, no `--release`) passed
(no debug-only panic can falsely kill: the false-kill trap of the lane rules).

Raw results: `round4-pass1.tsv` (the first run, 405 mutants) and `round4-pass2-survivors-rerun.tsv` (the 153 survivors of pass 1 re-run after the tests below were added).

| | mutants | killed | build failure (not counted) | survived |
|---|---|---|---|---|
| pass 1 | 405 | 221 | 31 | 153 |
| pass 2 (re-run of the 153 survivors) | 153 | 141 | 0 | 12 |
| total | 405 | 362 | 31 | 12 |

The 12 survivors are all equivalent mutants and each has its argument below: **zero unexplained survivors**. The 31 build failures are type errors of the mutant (an array length `[u8; 8]` -> `[u8; 9]` that the
type of the struct field or a call rejects, `255 -> 256` in a `u8` comparison, `||` -> `&&` in the `load` panic path): the mutant does not compile, so there is nothing to kill.

## Tests added for the 141 killed survivors (`tests/round4.rs`, `tests/monitor.rs`, `tests/config.rs`)

| Survivor family | Test | Clause |
|---|---|---|
| `bmca.rs` `gm_capable` (`priority1 < 255`, `<=`, `< 254`) | `priority1_255_is_the_only_value_that_is_not_grandmaster_capable` | 802.1AS-2025 10.3.2 (priority1 255: not grandmaster-capable), 8.6.2.1 |
| `bmca.rs` `PriorityVector::octets` tail | `the_vector_octets_follow_10_3_4` | 10.3.4 (component order), 10.3.5 NOTE (compared as one number) |
| `bmca.rs` `supersedes` (`==`, `||`, `&&`) | `supersedes_follows_10_3_5` | 10.3.5 (replace when better or same time transmitter instance and port) |
| `bmca.rs` `system_vector` zeros | `the_system_priority_vector_is_ss_zero_cs_zero_zero` | 10.3.5 systemPriorityVector |
| `bmca.rs` `i + 1` port numbers in gmPath and timeTransmitter vectors | `the_port_numbers_of_the_vectors_are_one_based` | 10.3.5, 10.3.6.1 (Passive iff the timeTransmitter vector is not better than the received one) |
| `bmca.rs` report time 0 / one-based ports in messages | `bmca_reports_carry_time_zero_and_one_based_port_numbers` | 10.3.5, 10.3.6.1, 10.7.3.2 |
| `bridge.rs` class 0 in the whole-port gated idle-slope check | `the_whole_port_configuration_check_reaches_class_zero` | 8.6.8.2, Annex L (TSN-C6 through BR) |
| `bridge.rs` `eff & 7` | `an_odd_ipv_selects_its_own_class` | 8.6.6 c) .. e) |
| `bridge.rs` representative priority range 0..8 (`8->7`, `8->9`) | `the_egress_judge_sees_a_frame_in_the_queue_the_design_used`, `a_queue_no_priority_maps_to_is_a_br1_report_not_a_crash` | 8.6.6 (queue of the IPV), TSN-BR1 |
| `monitor.rs` `n >= 4` (`>`, `3`, `5`) | `a_final_mpacket_of_exactly_the_four_fcs_octets_completes_the_frame_and_one_of_three_octets_does_not` | 802.3-2022 Clause 99 (mPacket format: the final mPacket carries the FCS) |
| `monitor.rs` wire frame fields, availability of an unknown id | `the_reassembled_wire_frame_has_a_standard_preamble_and_an_unknown_id_has_availability_zero` | 802.3 Clause 99 / 802.1Q 6.7.2 (the reassembled frame is a normal frame) |
| `preempt.rs` express delay constant | `express_delay_is_80_octets_plus_the_additional_fragment_size` | 802.3-2022 99.3.5, 802.1Q 6.7.2 |
| `preempt.rs` `hold_windows` loop guards and cycle edge | `hold_windows_of_a_one_picosecond_cycle_and_of_a_zero_cycle`, `an_operation_that_starts_exactly_at_the_end_of_the_cycle_is_not_executed` | 802.1Q 8.6.8.4 Table 8-7, 8.6.9.2 |
| `preempt.rs` `prio & 7`, `map_or(0)` | `a_frame_without_fragments_is_reported_at_time_zero_and_priority_seven_is_its_own_entry` | 802.1Q 6.7.2 (status table per priority) |
| `sched.rs` constants, seed shift, hex operands, enq handle, sop operands | `the_column_the_origin_and_the_seed_shift_are_the_documented_numbers`, `the_gcl_scenario_is_read_as_written`, `the_psfp_scenario_enq_lines_carry_the_stream_handle` | defined here (README conventions: 6400 ps column, origin column 200, seed shift 5 x (seed mod 7)) |
| `sched.rs` PSFP / meter flag bits | `the_flag_bits_of_the_psfp_configuration_map_to_their_fields` | 802.1Q 8.6.5.2, 8.6.5.3, 8.6.5.5, 12.31 (StreamBlockedDueToOversizeFrameEnable, ClosedDueToInvalidRx / Octets enable, coupling flag, DropOnYellow, MarkAllFramesRedEnable) |
| `sched.rs` `port_cfg` (shaper configuration, latency, enable, kinds, reconfiguration base) | `the_port_configuration_of_a_scenario_is_the_10g_port_with_a_two_column_latency`, `operation_kinds_become_hold_and_release_and_a_reconfiguration_list_has_plain_operations` | 8.6.8.2 (idleSlope), 8.6.8.4 Table 8-7, 8.6.9 |
| `sched.rs` `frame_octets`, `identify`, `payload_prio`, `frames` | `the_frame_builder_and_the_identification_agree_on_the_layout`, `frames_are_numbered_from_one_and_shifted_by_the_seed` | 802.1Q Clause 9 (VLAN tag format), 802.3 (MAC frame format): DA, SA, TPID 0x8100, TCI, EtherType 0x88B5 |

## Equivalence arguments for the 12 surviving mutants

1. `bridge.rs:43` `oper_list_at(Ps::MAX / 2)` -> `MAX / 3`, `MAX / 1` (2 mutants): the instant only has to lie after the last configuration change; every list of a configuration ever
   written takes effect at a time far below `MAX / 3`, so the same (last) operational list is returned.
2. `bridge.rs:94` `(0..8u8).find(..)` start `0 -> 1` (`@94:40`) and `unwrap_or(0)` -> `unwrap_or(1)` (`@94:122`): `find` returns some priority that the Traffic Class Table maps to the queue `q` the design used. The
   egress judge derives the class from that priority again, so any member of the class gives the same class; starting at 1 only chooses another member of the same class, or, when priority 0 is the sole member,
   falls to `unwrap_or(0)`, which is the same priority 0. When no priority maps to `q` (design error already reported as BR1) the frame is placed by priority 0 or 1: the egress judge then sees a frame in a class
   different from `q` in both cases and reports the same rule ids (S4); only the message differs.
3. `monitor.rs:79` `self.cur.is_some() || self.merge.pending()` -> `&&`: the two conditions are the same state seen by two judges. `tests/monitor.rs::pending_is_true_while_either_the_frame_or_the_merge_judge_is_interrupted`
   asserts `r.pending() == r.merge.pending()` for a first fragment, a whole frame, a bad FCS, an orphan continuation, a bad mCRC before and after its continuation, and a bad FCS in a continuation; the
   mutant differs only in a state in which they disagree, and none was found.
4. `bmca.rs:24` `[0u8; 14]` -> `[1u8; 14]`: all 14 octets are assigned on the next 6 statements (0, 1, 2, 3..5, 5, 6..14), so the initial fill is never read.
5. `preempt.rs:111` `ready < he` -> `ready <= he`: at `ready == he` the body sets `ready = he`, which is the value it already has.
6. `sched.rs:154` default `cool: 100` -> 99 / 101 (2 mutants): the default applies only to a scenario without a `cool` line. `tests/round4.rs::every_scenario_of_the_files_states_its_cooldown`
   proves that every scenario of `sched.txt` and `sched_seeds.txt` has one (header count equals `cool` line count).
7. `sched.rs:210` `GateMachine::enable(0, l)` -> `enable(1, l)`: `enable` and `config_change` only look at `now` when the base time is before it (8.6.9.3.1 b), c)); every scenario base is at least column 200
   (1.28 us), asserted by `the_port_configuration_of_a_scenario_...` (`l.base > 1`, `config_change_errors == 0`).
8. `sched.rs:213` `shift_cols(seed) * 6400 / 1000` with `6400 -> 6401` and `1000 -> 999` (2 mutants): `shift_cols` takes the values 0, 5, ..., 30 (a multiple of 5 below 31), and the integer divisions
   give 0, 32, 64, 96, 128, 160, 192 for `x * 6401 / 1000` and `x * 6400 / 999` as well; the other direction (`6399`, `1001`) differs and is killed.

`sched.rs` `[bool; 8]` (`@114`) and similar array-length mutants that compile are killed by the length assertion in `the_gcl_scenario_is_read_as_written`.

## Reproduce

```
cd models   # in a worktree of /root/carcilator
cargo test -p tsn                                  # debug first
CARGO_TARGET_DIR=/mnt/bulk/carc-target/<lane>-mut MUT_CORES="1-7,17-23" \
  tools/mutate/mutate.py --pkg tsn --files crates/tsn/src/bridge.rs crates/tsn/src/monitor.rs crates/tsn/src/bmca.rs crates/tsn/src/preempt.rs crates/tsn/src/sched.rs \
  --region crates/tsn/src/bridge.rs:1-113 --region crates/tsn/src/monitor.rs:1-132 --region crates/tsn/src/bmca.rs:1-200 --region crates/tsn/src/preempt.rs:1-138 --region crates/tsn/src/sched.rs:1-301 \
  --invert-regions --workers 8 --cap-as 8589934592 --timeout 600 --out round4.tsv
```
