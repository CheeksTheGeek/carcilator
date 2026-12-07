<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UCIe checker (`chk.rs`) mutation survivors, round 8 (lane uciesurvB)

Input: the finished run `m1` of lane uciemut (1,622 mutants): the **240** survivors in `crates/ucie/src/chk.rs`; plus the two limits the previous lane recorded in `mutation-r8-repair.md` for
`phy.rs` (three mutants: `phy.rs:798` x2, `phy.rs:1651` x1). 243 mutants in all.
Method: `tools/mutate/mutate.py` with the regions of `m1` (`uciemut/regions.txt`), `--only <previous tsv>` on this tree under `prlimit --as=8589934592 -- timeout`, 8 workers, `--stage1` per
file with `mut_chk` first. Rounds (a round re-runs the survivors of the one before after new tests; `stage1-only` = only the quick test binaries decide, the survivors of those were then
confirmed by the whole suite in round r8):

| Run | Mode | Rows | Killed | Survived |
|---|---|---|---|---|
| r2 | stage 1 only | 199 (44 ids were outside the regions of the tree it was started with) | 99 | 100 |
| r3 | stage 1 only: the 44 + r2's survivors, regions of `m1` | 144 | 35 | 109 |
| r4 | stage 1 only | 109 | 32 | 77 |
| r5 | stage 1 only | 77 | 6 | 71 |
| r6 | stage 1 only | 71 | 14 | 57 |
| r7 | stage 1 only | 57 | 12 | 45 |
| r8 | **whole suite** | 45 | 3 | 42 |
| r9 | whole suite (the mailbox registers) | 2 | 1 | 1 |
| r10 | whole suite (the lane order) | 1 | 1 | 0 |

Total: 203 of 243 killed by `crates/ucie/tests/mut_chk.rs` (and, for the rows r2 shows killed by an older test, by the tests the tree already had: those are listed with the test that
killed them), 40 survivors, each argued below. **Zero unexplained.** The line numbers of `m1` are those of this tree: the three debug lines the note of the previous lane mentions
are not before the survivors (checked row by row: the text of every survivor matches its line in this tree), so no `-3` shift was applied; the `regions.txt` of the previous lane
(`uciemutA`) is 3 lines off for `chk.rs` from line 1597 on and was replaced by the one of `m1`.

## Item 2: the two recorded limits of the repair code are killed

* `phy.rs:798` (`rx.info & 3 == 0` of {MBINIT.REPAIRVAL apply repair req}): `repairval_apply_repair_acts_on_msginfo_bits_1_0_only` feeds module B's sideband queue by hand
  (`Phy::push_sideband`, the Rust sideband message injector) with the request at MsgInfo 1 / 2 / 3 (no repair of the Valid Receiver) and 4 / 8 / 0x10 / 0xfffc (MsgInfo[1:0] = 00b: repaired)
  while module A is in MBINIT.REPAIRVAL (the state that owns the message) and reads `Phy.adv.rx_val` (the register field 11:10). Kills `3->2` and `3->4`.
* `phy.rs:1651` (`sb_res.unwrap_or(0)` of the standard package {SBINIT Out of Reset}): `standard_package_sbinit_out_of_reset_msginfo_is_zero_on_the_wire` decodes A's sideband pins with
  the packet receiver of `sb.rs` (the "wire decoder" the earlier note asked for) and asserts MsgInfo 0000h in every {SBINIT Out of Reset}. Kills `0->1`.

No SystemVerilog plusarg was needed: both are Rust-die behaviours reachable from Rust.

## Tests (all in `crates/ucie/tests/mut_chk.rs`) and what they killed

Test support added outside the mutated file: `d2d.rs` gets `F2Flt::HdrXor` and `F2Flt::PdsXor` (header-bit defects of the Format 2 transmitter: invert chosen bits of byte 0 / 1 of the n-th
payload flit or PDS token, valid CRC) so that the reserved bits of a 68B header with Retry (UC-AD9) and of a PDS header without Retry (UC-AD17) can be driven one at a time; the existing
fault tests are unchanged.

| Test | Killed | Mutants (`line:col change`) |
|---|---|---|
| `a_set_after_a_write_of_one_is_rg3_and_without_the_write_it_is_rl3` | 31 | `1608:24 ==->!=`, `1611:33 ==->!=`, `1611:76 0->1`, `1648:19 ==->!=`, `1648:31 ==->!=`, `1648:34 0x1c->27`, `1648:34 0x1c->29`, `1648:22 1->0`, `1648:22 1->2`, `1648:24 &&->||`, `1651:19 ==->!=`, `1651:31 ==->!=`, `1651:34 0x30->47`, `1651:34 0x30->49`, `1651:22 1->0`, `1651:22 1->2`, `1651:24 &&->||`, `1699:32 ==->!=`, `1699:72 ==->!=`, `1699:108 0->1`, `1699:35 0x1c->27`, `1699:35 0x1c->29`, `1699:75 0x30->47`, `1699:75 0x30->49`, `1700:50 !=->==`, `1700:39 ==->!=`, `1700:97 ==->!=`, `1700:100 0->1`, `1700:42 1->0`, `1700:42 1->2`, `1700:55 &&->||` |
| `a_fresh_checker_has_every_counter_at_zero` | 19 | `597:247 0->1`, `597:258 0->1`, `597:273 0->1`, `597:290 0->1`, `597:300 0->1`, `597:313 0->1`, `597:328 0->1`, `597:342 0->1`, `597:380 0->1`, `597:409 0->1`, `597:422 0->1`, `597:434 0->1`, `597:491 0->1`, `597:505 0->1`, `597:595 0->1`, `597:652 0->1`, `597:667 0->1`, `597:697 0->1`, `597:89 0->1` |
| `header_log_2_is_judged_in_active_with_a_format_and_nowhere_else` | 17 | `1602:43 !=->==`, `1602:24 ==->!=`, `1602:46 0->1`, `1602:124 0xf->14`, `1602:136 0xf->14`, `1602:93 0xf->14`, `1602:124 0xf->16`, `1602:136 0xf->16`, `1602:93 0xf->16`, `1602:114 1->0`, `1602:114 1->2`, `1602:119 13->12`, `1602:119 13->14`, `1602:131 14->13`, `1602:68 14->13`, `1602:131 14->15`, `1602:36 &&->||` |
| `internal_error_is_judged_at_its_register_only` | 16 | `1605:32 0x1->0`, `1605:32 0x1->2`, `1605:16 0x10->15`, `1605:16 0x10->17`, `1605:13 1->0`, `1605:13 1->2`, `1693:19 ==->!=`, `1693:34 0x10->15`, `1693:34 0x10->17`, `1693:22 1->0`, `1693:59 1->0`, `1693:22 1->2`, `1693:59 1->2`, `1693:64 2->1`, `1693:64 2->3`, `crates/ucie/src/chk.rs:1694:disable:disable RgHw` |
| `a_wrong_parity_byte_is_in_the_partners_parity_log_at_its_bit` | 14 | `1446:15 !=->==`, `1446:18 0->1`, `1447:19 1->0`, `1448:19 1->0`, `1612:33 ==->!=`, `1612:84 0->1`, `1612:16 0x38->55`, `1612:16 0x38->57`, `1612:13 1->0`, `1612:13 1->2`, `1612:72 32->31`, `1612:72 32->33`, `1704:59 0x38->55`, `1704:59 0x38->57` |
| `the_cxl_parameter_exchange_order_and_values` | 9 | `1871:74 0->1`, `1872:56 &&->||`, `1872:23 ||->&&`, `crates/ucie/src/chk.rs:1873:disable:disable CxlOrder`, `1891:74 0->1`, `1891:76 &&->||`, `1893:107 635->634`, `1893:107 635->636`, `crates/ucie/src/chk.rs:1925:disable:disable AdParam` |
| `the_sideband_repair_register_reads_what_the_checker_followed` | 8 | `1146:22 1->0`, `1146:22 1->2`, `1615:16 0x1134->4403`, `1615:16 0x1134->4405`, `1615:78 0xff_0fff->16715774`, `1615:78 0xff_0fff->16715776`, `1615:13 1->0`, `1615:13 1->2` |
| `runtime_link_testing_registers_are_judged_in_active_and_ignored_outside` | 8 | `1608:94 0x13->18`, `1608:94 0x13->20`, `1608:73 0x3->2`, `1613:96 0->1`, `1613:102 1->0`, `1613:102 1->2`, `1613:107 9->10`, `1613:107 9->8` |
| `the_functional_sideband_takes_hold_two_ui_after_the_later_out_of_reset_message` | 8 | `589:28 2->1`, `589:28 2->3`, `1161:22 >=->>`, `1162:33 >=->>`, `1162:36 2->1`, `1162:36 2->3`, `1173:35 2->3`, `1173:134 ||->&&` |
| `cxl_flits_are_counted_per_protocol_and_their_dlp_rules_hold` | 8 | `2518:15 &&->||`, `2518:30 &&->||`, `2518:58 &&->||`, `2525:21 >=->>`, `2525:24 2->1`, `2525:24 2->3`, `crates/ucie/src/chk.rs:2526:disable:disable CxlDlp`, `2529:138 0->1` |
| `the_announced_repair_names_exactly_the_failed_lanes_of_each_group_of_32` | 6 | `1995:92 ==->!=`, `1995:89 32->31`, `1995:45 32->33`, `1995:89 32->33`, `2040:78 &&->||`, `2042:95 1->0` |
| `each_reserved_header_field_is_ad2_alone` | 6 | `2529:135 !=->==`, `2529:106 3->4`, `2529:40 3->4`, `2529:109 ||->&&`, `2529:42 ||->&&`, `2529:91 ||->&&` |
| `the_clock_track_valid_repair_register_is_judged_in_active_after_the_flow_only` | 5 | `1615:51 ==->!=`, `1615:118 0->1`, `1615:137 0xff_0fff->16715774`, `1615:137 0xff_0fff->16715776`, `1615:63 &&->||` |
| `a_68b_flit_header_with_retry_has_two_zero_bits_and_no_ack_nak_11b` | 5 | `2740:46 3->2`, `2740:46 3->4`, `2740:51 3->4`, `2740:41 4->5`, `2740:24 6->7` |
| `a_request_begun_30_ticks_before_the_previous_response_arrived_is_the_limit` | 4 | `1954:48 <-><=`, `1954:46 30->29`, `1954:46 30->31`, `crates/ucie/src/chk.rs:1955:disable:disable LtOrder` |
| `a_reserved_bit_of_a_pds_header_without_retry_is_ad17` | 4 | `2453:49 0x7f->126`, `2453:32 0xf->14`, `2453:41 ||->&&`, `crates/ucie/src/chk.rs:2454:disable:disable NrHdr` |
| `an_adapter_pm_request_needs_active_and_every_flit_of_both_modules_acknowledged` | 3 | `1065:71 &&->||`, `1066:36 ||->&&`, `crates/ucie/src/chk.rs:1068:disable:disable PmRequest` |
| `a_new_protocol_flit_in_adapter_compliance_mode_is_cp1` | 3 | `2786:123 0->1`, `2786:127 1->0`, `2786:127 1->2` |
| `a_response_answers_only_the_request_it_belongs_to` | 3 | `1833:301 ==->!=`, `1833:145 &&->||`, `1833:324 &&->||` |
| `an_abandoned_request_is_answered_for_one_and_a_half_timeouts` | 3 | `1843:179 <=-><`, `1843:134 &&->||`, `1843:169 &&->||` |
| `repairval_apply_repair_acts_on_msginfo_bits_1_0_only` | 2 | `798:29 3->2`, `798:29 3->4` |
| `the_sr2_message_names_both_results` | 2 | `1130:141 0xf->14`, `1130:141 0xf->16` |
| `a_link_state_request_in_phy_only_mode_is_cp5_and_in_injection_mode_it_is_not` | 2 | `2614:18 1->0`, `crates/ucie/src/chk.rs:2615:disable:disable CpMode` |
| `a_clock_is_gated_exactly_four_ui_after_its_last_edge` | 2 | `2157:59 4->3`, `2157:59 4->5` |
| `standard_package_sbinit_out_of_reset_msginfo_is_zero_on_the_wire` | 1 | `1651:89 0->1` |
| `a_chunk_with_a_byte_of_two_where_the_insert_is_due_is_late_data` | 1 | `546:33 1->2` |
| `leaving_active_ends_the_parity_insert_filter` | 1 | `727:26 ==->!=` |
| `parity_feature_req_in_active_is_rl2_and_in_retrain_is_not` | 1 | `crates/ucie/src/chk.rs:1004:disable:disable RlOrder` |
| `a_flit_error_declared_at_a_transmitter_is_the_partners_to_handle` | 1 | `1464:32 1->0` |
| `the_first_ack_of_a_fresh_link_can_only_be_255` | 1 | `2919:120 255->254` |
| `a_results_request_without_a_pattern_is_no_lfsr_window` | 1 | `2950:34 &&->||` |
| `the_sideband_mirror_is_judged_again_after_a_reset` | 1 | `863:27 0->1` |
| `an_unknown_level_on_any_one_sideband_pin_is_pn1` | 1 | `1156:74 ||->&&` |
| `software_written_bits_of_the_link_testing_control_read_back_outside_active` | 1 | `1613:83 0->1` |
| `a_clock_pattern_of_the_wrong_length_is_reported_at_the_result_request` | 1 | `crates/ucie/src/chk.rs:1972:disable:disable TrClock` |
| `the_protocol_identifier_report_names_the_finalized_configuration` | 1 | `2756:60 0->1` |
| `the_per_lane_id_windows_of_reversalmb_and_repairmb_are_closed_and_counted` | 1 | `2937:34 ==->!=` |
| `the_mailbox_registers_are_not_judged_while_an_access_is_in_flight` | 1 | `1686:141 ||->&&` |
| `a_lane_order_that_flips_after_reversalmb_is_ln1` | 1 | `crates/ucie/src/chk.rs:2995:disable:disable LnReversal` |

## Survivors, with their arguments

Every row below survived the whole suite (round r8 / r9 / r10). "Equivalent" = no run of the closed model (both Rust dies, the SV reference dies, the checker's own hooks) can tell the mutant
from the original; "limit" = not equivalent, would need a stimulus the repository has no source for (said so, never counted as killed).

### Equivalent

| Mutant | Argument |
|---|---|
| `359:19`, `360:20` `w1_ce: 0` / `w1_ctl: 0` -> 1 | Only bit 0 would be pre-set. The judged hardware bits of the two registers are bit 4 (Correctable Error Status 0x1c) and bit 9 (Error and Link Testing Control 0x30). `set_by_write` needs `diff & hw_mask & !(got & !expect & w1) == 0` with a nonzero `diff & hw_mask`; bit 0 never clears a bit 4 / 9 difference, so the result stays false (and bit 0 is no judged bit, `hw_mask` has no bit 0). |
| `409:21`, `858:28` `rmb_ids: 0` -> 1 (initial value, reset at RESET) | `rmb_ids` only counts Per Lane ID windows of REPAIRMB (+1 each) and is compared with the copy `rmb_apply = Some(rmb_ids)` taken at {Apply repair req}; the offset cancels. |
| `471:41` `pin_def: [PinDefects; 2]` -> `[..; 3]` | A type-level length; the code indexes 0 and 1 only. |
| `597:179` `neg_rate: 0` -> 1 | Assigned by `param_check` at the configuration response before any reader (`SPEEDIDLE done req` copies it), and the legal order has PARAM before SPEEDIDLE (the reverse is UC-LT rules at the message). |
| `1148:17` `sb_reg` `_ => 0` -> 1 | The arm is taken only while the Results or the functional pair of the sideband repair are unknown; `sb_reg` is read by `hw_bits` in ACTIVE with `ck.run`, which a real run reaches only after SBINIT (both Results and the pair set). With a clock repair of CKP the changed low bit would show; no real flow has both. (Hook-assumed ACTIVE is the only way in.) |
| `1602:108,111`, `1605:26,29`, `1608:88,91`, `1611:89,92`, `1612:97,100`, `1615:131,134` (`0 -> 1` in the `(0, 0, ignore)` tuples of the non-judged branch) | The second field (value) is multiplied by a mask of 0: unused. The first (mask bit 0) is judged only where bit 0 is not in the ignore mask; the ignore masks here (`0xf..`, `0x1`, `0x13`, all ones, `0xff_0fff`) all contain bit 0, and `diff = (got ^ expect) & !ignore` drops it before `diff & hw_mask`. |
| `1613:99` `(0, 1, 1 << 9)` | Value field of a zero mask: unused. (The mask field of the same tuple, `1613:96`, is killed by `runtime_link_testing_registers_are_judged_in_active_and_ignored_outside`, the ignore field of the Active tuple, `1613:83`, by `software_written_bits_of_the_link_testing_control_read_back_outside_active`.) |
| `1690:34` `d.unwrap_or(0)` -> `unwrap_or(1)` | `d` is `None` only for a 32-bit read completion without its data word; `PktRx` pairs a completion with data with its data word, a header-only completion never reaches this branch (`op == OP_CPL32` requires data). |
| `1700:53` `w1 != 0` -> `w1 != 1` | The two forms differ only for `w1 == 1`, i.e. software wrote exactly bit 0 to 0x1c / 0x30; bit 0 is no judged bit of either register (see 359), so `set_by_write` is false in both. |
| `1783:32` `m.name == "TRAINERROR Entry req"` -> `!=` | The whole condition is `is_req() || name == ..`; the changed form is true for every message but that one, i.e. also for responses. `CkTrack::send` matches request names only (`"MBINIT.REPAIRCLK init req"`, ..., `"TRAINERROR Entry req"`) and ignores the rest, so a response changes nothing. |
| `1995:45` `n / 32` -> `n / 31` | The only package widths with repair are n = 32 and 64: 32/31 = 1 = 32/32, 64/31 = 2 = 64/32. |
| `2042:58,82,95` `if n >= 64 { u64::MAX } else { (1 << n) - 1 }` | The mask only removes result bits above lane n; the consumer filters `(0..n)` itself, so any wider mask (`1 << n` -> `2 << n`, `0 << n`) or the `64 -> 63` edge (n is 8, 16, 32 or 64) gives the same failed-lane list. |
| `2157:87` `last_edge > 0` -> `>= 0` | `gated` starts true and is cleared only by an edge, which stores `last_edge = t >= 1`; the gating event also needs `!gated`, so `last_edge > 0` is implied. |
| `2157:90` `last_edge > 0` -> `> 1` | Differs only for a last edge at checker tick 1, the first tick after reset; every run has the sideband initialisation (thousands of ticks) before the first mainband clock edge. |
| `2488:17` `nr`: `f >= 2` -> `>= 1` | Format 1 is the Raw Format: there are no flit headers, `nr` is consulted only from the flit decoders. |
| `2509:63`, `2745:63` (the sequence number of a NOP flit without Retry, 0 -> 1) | A NOP flit has no sequence number (Table 3-2: no Retry); the value is read only for payload flits (`next_new`) and for Ack / Nak flits, which a no-Retry header never is (`an` is forced to Explicit). |
| `2919:55`, `2919:59` `acked == 0` -> `== 1`, `255 -> 254` | `acked` starts at 255 and is only set from an Ack / Nak with a nonzero sequence number (0 returns first), so `acked == 0` never holds: dead branch. (The twin for `last_new`, `2919:120`, is killed by `the_first_ack_of_a_fresh_link_can_only_be_255`.) |

### Limits (not equivalent; no stimulus in the repository)

| Mutant | Why it survives and what it would need |
|---|---|
| `1686:108` `mbx_t >= rt` -> `>` | Volatile mailbox Data / Status registers: differs only when a mailbox event is recorded at exactly the tick at which the read request was decoded. Needs a mailbox completion and a register read request decoded in the same tick (two sideband streams aligned to the tick). |
| `2950:38` `0x30 -> 0x2f / 0x31`, `2950:45` `0x3C -> 0x3b / 0x3d` | The LFSR pattern window range of `end_window` (MBTRAIN.VALVREF .. MBTRAIN.REPAIR). The two end states have no LFSR window (VALVREF carries the Valid pattern, REPAIR no pattern), `lf.on` can never be set there by either die; a kill needs a foreign pin-level LFSR window in those states. `the_per_lane_id_windows_of_reversalmb_and_repairmb_are_closed_and_counted` pins the number of windows (6) of a normal run, and `a_results_request_without_a_pattern_is_no_lfsr_window` kills the `&& -> ||` form. |

