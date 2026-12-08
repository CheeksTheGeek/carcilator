<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UCIe repair code mutation survivors, round 8 (lane uciesurvA)

Input: the finished run `m1` of lane uciemut (1,622 mutants): the 174 survivors in `ckchk.rs` (104), `ckrepair.rs` (12), `mb.rs` (27), `phy.rs` (30) and `sbrepair.rs` (1). `chk.rs` survivors are another lane's.
Method: the same `tools/mutate/mutate.py` regions as `m1` (ids are `<file>:<line>:<class>:<change>@<line>:<col>`), re-run with `--only <previous tsv>` on this tree under
`prlimit --as=8589934592 -- timeout`, 8 workers, `--stage1` per file (now including `mut_repair` first), and the rows that survived were run again after every batch of new tests.

| Run | Rows | Killed | Survived | What changed before it |
|---|---|---|---|---|
| r1 | 174 | 0 | 174 | the tests of the tree as merged (they changed since m1 only in files this lane does not mutate) |
| r2 | 174 | 120 | 54 | `crates/ucie/tests/mut_repair.rs` first and second batch (decision layer, `CkTrack` scripted pins, `MbRx` / `MbTx`, register fields, Phy flags) |
| r3 | 54 | 8 | 46 | late (MBTRAIN.LINKSPEED) lane repair decision, malformed bursts counted once, SBINIT per pass |
| r4 | 46 | 1 | 45 | exit after a check round is not the plan-stage exit (`ckchk.rs:490`) |
| r5 | 10 (phy.rs of r4) | 1 | 9 | SBINIT with the dies starting 100 .. 4000 ticks apart (`phy.rs:1917`) |

**174 mutants: 130 killed, 44 survive and each has an equivalence argument below, 0 unexplained.** Per file: ckchk.rs 104 (78 killed, 26 argued), ckrepair.rs 12 (11, 1), mb.rs 27 (19, 8), phy.rs 30 (21, 9), sbrepair.rs 1 (1, 0).
The ids of the 44 are in `/mnt/bulk/carc-scratch-models/uciemutA/final_survivors.txt` (not in the repo: the argued ones are listed here by line and column).

## Tests added (`crates/ucie/tests/mut_repair.rs`, 47 tests)

| Group | Tests | Rules / clauses | Kills |
|---|---|---|---|
| decision layer | `cr5_check_ok_truth_table_for_every_pin`, `cr2_a_wrong_log_bit_of_the_first_receiver_is_judged`, `cr5_zero_or_four_check_rounds_break_the_rule`, `cr5_check_rounds_in_the_wrong_order`, `cr7_each_valid_log_is_judged_on_its_own` | UC-CR2, CR5, CR7; 4.5.3.3.3 step 22, 4.5.3.3.4 | ckrepair.rs 166/167 (`check_ok` arms), 248, 268, 272, 353; the `||` / `&&` chains are each driven to a state where exactly one operand is true |
| sideband select | `sr_select_looks_at_result_bits_3_to_0_only` | 4.5.3.2 step 6 | sbrepair.rs:23 |
| `Job::ui`, `MbTx` | `pattern_round_lengths_are_128_iterations_in_ui`, `mbtx_clock_round_is_128_iterations_of_clock_pattern_on_one_pin` | 4.5.3.3.3 step 2, 4.5.3.3.4 step 2 | mb.rs 44, 366, 368, 378, 380 (round length to the tick, `clock_pattern` phase, the extra pin only in its own round) |
| `MbRx` detectors | `mbrx_clock_runs_count_consecutive_good_iterations_exactly`, `mbrx_valid_runs_count_consecutive_iterations_exactly` | 4.5.3.3.3 step 3, 4.5.3.3.4 step 3 | mb.rs 633, 637, 638, 690 x3, 699, 779 (`8->9`, `>=`->`>`), 788, 789 |
| register 9.5.3.39 | `reg_*` (8 tests) | 9.5.3.39 bits 11:0 | ckchk.rs 377, 457, 458, 465 .. 468, 339, 403 (3 of 4), 414 |
| `CkTrack` pins | `cr2_*`, `cr1_*` (5), `check_*` (6), `a_second_pin_driven_from_the_last_edge...`, `a_fourth_check_round_is_reported`, `an_exit_after_a_check_round_is_not_the_plan_stage_exit` | UC-CR1, CR2, CR4, CR5 | ckchk.rs 40, 44, 45, 55, 57, 60, 64, 72, 79:34, 103, 107, 111, 112, 283, 316, 320, 490, 494, 496 |
| Valid rounds | `valid_flow_is_clean_for_every_detection_outcome` (16 detection cases), `valid_check_that_fails_may_exit_to_trainerror`, `a_trainerror_after_a_finished_valid_flow_changes_nothing`, `an_unfinished_valid_flow_is_not_judged`, `valid_round_driving_the_wrong_lane_is_a_pattern_violation` | UC-CR6, CR7 | ckchk.rs 528, 531:49, 551:35 |
| `phy.rs` | `adv_register_fields_read_zero_before_the_flow`, `adv_run_flag_follows_mbinit_repairclk_of_advanced_packages_only`, `a_failed_first_check_round_ends_the_flow_after_one_check_round`, `a_valid_repair_that_fails_its_check_reads_failed`, `lane_repair_decision_limits_two_lanes_per_group_of_32` (early and late path, x64 and x32), `sbinit_of_a_clean_advanced_package_pair_ends_at_a_fixed_tick`, `sbinit_takes_the_same_time_in_every_pass`, `sbinit_with_the_dies_starting_at_different_ticks`, `sideband_pattern_words_are_mirrored_even_when_messages_are_not`, `sideband_result_is_unset_for_a_standard_package` | 4.3.3.2, 4.5.3.2, 4.5.3.3.3 step 22, 4.5.3.3.4 step 11 / 13 | phy.rs 197, 536, 602, 624, 1241, 1242, 1257, 1258, 1378 (7 of 8), 1601, 1917 |

The timing constants in `sbinit_*` (88,642; 8,642 per pass; the 40-value table of the asynchronous start) are "defined here": measured on the unmutated tree, they pin the SBINIT model (pattern detected after two words per combination, 4 iterations after the detection).
They change only when the model's sideband timing is changed on purpose.

## The 44 survivors and why they cannot be killed

`n` = survivors in the group. "Dead" = the value is overwritten or never read before it can matter; "neutral" = the changed value cannot change any observable (rule set, register, pin, tick).

### ckchk.rs (26)

| Mutants | n | Argument |
|---|---|---|
| `31:51` `last_edge: 0->1`, `207:27` `last_edge_any: 0->1` | 2 | `Det::last_edge` is read only when `edges > 0` (`feed`, the 4 UI silence test), and `edges` becomes non-zero only in the branch that also writes `last_edge = t`. `last_edge_any` is read in `close_clk` only to compare with a `known_t`, and `known_t` is set only after `win_first` (the first edge, which writes `last_edge_any`). Dead. |
| `31:68` `best: 0->1` | 1 | `best` is read only through `ckrepair::detect(best)` (`>= 16`) and in `check_clock` through `detect`; 1 and 0 are both below 16, and `best = max(best, run)` cannot lower it. Neutral. |
| `79:38` `1000->1001`, `1000->999` | 2 | `Det::iters` is compared only with `ITERS` (128) (`ClockTrace::driven.1 != ITERS`, UC-CR1). `good + 1000 +- 1` is never 128 (`good >= 0`), so the rule fires for the same traces. Neutral. |
| `101:21` `VDet::sample` `n >= 8` -> `n >= 7` | 1 | `n` is incremented before the test, so `n >= 1`; `n % 8 == 0` with `n >= 1` already means `n >= 8`. The first conjunct is redundant. |
| `158:14`, `159:14` `[Det; 4]` -> `[Det; 5]`; `162:16`, `163:16` `[VDet; 2]` -> `[VDet; 3]` | 4 | The extra element is built by `from_fn` / `Default`, is never indexed (every use is by `Pin::idx` 0..3 or Valid lane 0..1), and the loops that touch every element (`clear`, `flush`, the `iter_mut().chain` of `open_clk` / `close_clk`) are no-ops on an idle detector (`edges == 0`). |
| `295:36` `n > 0` -> `n >= 0`, `295:39` `n > 0` -> `n > 1`, `295:41` `&&` -> `||` (Valid `known_t`) | 3 | `known_t` only feeds `VRec::driven`, which `check_valid` compares as `(true, false, ITERS)` / `(false, true, ITERS)`. The mutants can differ from the original only on a lane that is known but has no sample, or only the first sample late; `n` counts samples, so such a round has `iters = 0` (no sample) and fails the same comparison (UC-CR6) whatever `driven` says. With a sample the original sets `known_t` on the tick of the first sample and every mutant sets it on that tick or earlier; `is_some()` at the end of the round is the same. |
| `319:34` `tested.map_or(0, ..)` default `0->1` | 1 | `max_by_key` over the four-element `ROUNDS` is always `Some`; the default is unreachable. |
| `382:72` `&&`->`||`, `382:93` `>`->`>=`, `382:96` `2->1` (`checked` in `REPAIRVAL done req`) | 3 | `checked` only decides whether `went_on = Some(true)` is stored on the last round. `went_on` is read only for round index 2 (`vrounds.get(2)`), so a store on index <= 1 (`len == 2`) is never read; a store on index >= 2 with a plan other than Repair changes only `ok` in `check_valid`, which is looked at only for `want == Repair`; for any other `want` the pair `(_, Some(_))` already adds UC-CR7, and for `want == Repair` with plan != Repair `t.plan != want` already adds UC-CR7. The rule set is the same. |
| `407:51` `==`->`!=`, `407:76` `&&`->`||`, `407:97` `>`->`>=`, `407:100` `2->1` and `2->3` (`checked` in the TRAINERROR branch) | 5 | The block stores `went_on = Some(false)`; the reader is `c.went_on.unwrap_or(false)`, so `Some(false)` and `None` are the same value, and the branch runs only while `!vdone`, so no `Some(true)` from `done req` is overwritten. The whole block is dead. |
| `403:88` `vrounds.len() >= 2` -> `>= 1` | 1 | With one Valid round the branch stores `vplan_after`, `vdone` and `val_failed = (1 > 2) = false`, and `judge_valid` returns at once (fewer than two rounds). `vplan_after` and `vdone` are read only by `judge_valid` and by this branch, and the module is in TRAINERROR: the next `begin()` (REPAIRCLK re-entry) replaces the whole `CkTrack`. |
| `482:105` `unwrap_or(0)` -> 1 on `plan_rounds[i].logged` | 1 | `judge_clock` starts with `if !self.plan_complete() { return }`, i.e. every `logged` is `Some`; the default is unreachable. |
| `531:74` `l.unwrap_or(0) >> 1 & 1` default 0 -> 1 | 1 | `(1 >> 1) & 1 == 0 == (0 >> 1) & 1`. Neutral (the first operand, `531:49`, is killed). |
| `551:54` `check.is_none() && plan == TrainError` -> `||` (ValidTrace `trainerror`) | 1 | The two versions differ only when `check` is `Some` and `plan` is `TrainError`, or `check` is `None` and `plan` is not. In the first, `check_valid` adds UC-CR7 through `(_, Some(_))`; in the second `plan` is `Repair` or `None` and `trainerror` true can only follow a TRAINERROR entry without a plan: `want == Repair` with `check == None` already adds UC-CR7, and `want` other than Repair has `trainerror == (want == TrainError)` checked against the same value in both. The set of rules returned is the same. |

### ckrepair.rs (1)

| Mutant | Argument |
|---|---|
| `175:11` `clock_pattern`: `p < 32` -> `p < 31` | UI 31 is odd: the `p < 32` branch gives `Level::from_bool(31 % 2 == 0) = Lo`, and the `else` branch is `Lo`. Same level for every UI. |

### mb.rs (8)

| Mutant | Argument |
|---|---|
| `101:203` `clk_edges: 32 -> 31` (`MbFlt` default) | The pattern drives `on && pos % 2 == 0`; position 31 is odd, so it is low whether `on` (31 < 32) or not. Same pins at every position. |
| `188:36` `[Level::Z; 4]` -> `[Level::Z; 5]` in `permute` | `ph` is indexed by `Pin::idx` (0..3) and read back as `ph[0..3]`; the fifth element is never touched. |
| `591:25` `[Streak; 4]` -> 5, `595:25` `[Streak; 2]` -> 3 | Same: every access is by pin index 0..3 / lane 0..1 (`clk_runs` is `from_fn` over 4, `val_runs` reads 0 and 1); `clear()` replaces the arrays by `Default`. |
| `634:24` `clk_quiet: [0; 4]` -> `[1; 4]` | `clk_quiet` is only acted on when `clk_edges[i] > 0`, and the edge that makes it positive writes `clk_quiet[i] = 0`. The initial value is dead. (The neighbour `clk_edges: [0; 4]` is not: a fresh detector with 1 edge makes the first burst malformed; that mutant, `633:24`, is killed.) |
| `743:18` `self.t += 1` -> `+= 0` and `+= 2` | `MbRx::t` is only copied into `last_edge_tick`, which nothing reads (both are private; a search of `crates/ucie` finds no other use). Dead store. |
| `779:36` `val_n[k] >= 8` -> `>= 7` | As `ckchk.rs:101`: `val_n` is incremented first and `% 8 == 0` already implies `>= 8`. |

### phy.rs (9)

| Mutant | Argument |
|---|---|
| `190:107` `AdvRepair::default` `ck_chk: 0 -> 1` | `ck_chk` is written `= 0` in `P_CLK_APPLY` before its first read (`P_CLK_CHK_PAT`, `P_CLK_CHK_RES` run only after the apply), and `adv` is replaced by `AdvRepair::default()` at the start of every pass (phy.rs:1590). Dead initial value. |
| `1235:36` `ck_phase = 1` -> `0` / `2` | `ck_phase` is read only in `P_CLK_PAT` (the four plan rounds, before the apply); the check rounds use `P_CLK_CHK_PAT`. After the apply nothing reads it before the next pass resets `adv`. Dead store (value 2 is also still non-zero). |
| `1378:56` `g.n / 32` -> `g.n / 31` | `g.n` is 64 or 32 for an Advanced Package module (`Geometry::ADV64`, `ADV32`); `64 / 31 == 64 / 32 == 2` and `32 / 31 == 32 / 32 == 1` in integer arithmetic. The other mutants of that expression (`/ 33`, the `0..` start, the group index, the limit, `==`->`!=`) are killed by `lane_repair_decision_limits_two_lanes_per_group_of_32`. |
| `1462:81` `ck_bad.map_or(0, ..)` default `0 -> 1` | `MBINIT.REPAIRCLK apply repair req` is sent only after `P_CLK_APPLY`, and `ck_bad` is set to `Some(p)` on every path that leads to it (phy.rs:1212). The default is unreachable. |
| `1651:89` `sb_res.unwrap_or(0)` -> 1 in {SBINIT out of Reset} | `sb_res` is `Some` before the message in every Advanced Package pass (phy.rs:1642), so the default is only used by a standard package. There the partner ignores `MsgInfo` (phy.rs:902 stores it only for `adv()`) and the checker reads it only for `adv()` (`chk.rs:1801`). No consumer in the repository can observe it; a test would need to decode the word on the wire. Recorded limit, not killable without a wire decoder. |
| `609:24` `sbpat[k] = 0` -> `1` on a word that is not the pattern | The count matters only before the combination is detected (`sb_rx_sel.is_none()`), and before that a live combination carries nothing but pattern words from the partner: the partner sends messages only after it detected our pattern and four more iterations, so every die hears at least four pattern words in a row. A dead combination carries constant words (never the pattern). The mutant therefore never sees a non-pattern word followed by a pattern word. Checked by `sbinit_with_the_dies_starting_at_different_ticks` (A 100 .. 4000 ticks ahead, 960-tick words) and by the golden tick of `sbinit_of_a_clean_..`; both are unchanged under the mutant. |
| `798:29` `rx.info & 3 == 0` -> `& 2` / `& 4` (REPAIRVAL {apply repair} of the partner) | The only sender of the message in this repository is `Phy` itself with `MsgInfo` 0 (phy.rs:1463). The mutants differ from the original only for `MsgInfo[1:0] != 0`, which the model never sends; a test would need a source of foreign sideband messages. Recorded limit (the SystemVerilog reference's REPAIRVAL info was not examined here). |

## Findings

No model bug was found. Two gaps in the existing tests, both closed here: nothing pinned the clock pattern's phase (the first driven level is high) nor the exact length of a pattern round (6,144 UI); and nothing read register 9.5.3.39 through the checker's own `reg()` (every field mutant of `CkTrack::reg` survived).
