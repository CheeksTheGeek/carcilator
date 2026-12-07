<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# DDR5 controller core: mutation report (lane ddr5mc2, 2026-12-07)

Driver: `tools/mutate/mutate.py --pkg ddr5-mc` over every line of `crates/ddr5-mc/src/{ctrl,params,fault}.rs` (`--region` for each file, `--invert-regions`: literal +-1, comparison
twins, `&&`/`||`, negated guards), `cargo test --release -p ddr5-mc` per mutant, 8 workers, `--cap-as 8 GiB`, timeout 300 s. Results: `docs/ref/ddr5mc/mutation-results.tsv`.

| | count |
| --- | --- |
| mutants | 318 |
| killed | 256 |
| does not compile (not counted) | 15 |
| survived, all explained below | 47 |
| unexplained | 0 |

The first round (the 15 tests the previous lane left, debug profile) survived 73 of the first 121 mutants; the 37 tests of the final tree kill 256. Killing tests added by this lane:

* `tests/exact.rs`: the smallest gap between the two commands each limit relates, over the issued-command trace of busy traffic, must equal the limit (tRCD, tRAS (Pre, PREab, PREsb), tRP, tRRD_S/L, tCCD_L,
  tCCD_L_WR, tCCD_S, tRTW, tWTR_S/L, tRTP, tWR, tRFC, tRFCsb, tREFSBRD, tFAW on x16); the `Short` knob is exactly one nCK; `RefSkip`/`RefBurst` produce exactly the counts they name;
  `Params` equals the device's own `nck` for four grades/widths.
* `tests/behav.rs`: the initialization sequence (words, order, every wait, first command four DFI clocks after `dfi_init_complete`, device registers), refresh every tREFI to the clock (REFab, and REFsb
  in bank order), postponement to exactly `max_postpone + 1`, RFM after exactly RAAIMT activations (32 / 16 in FGR), RFM off, address/queue checks and defaults, `idle`, the address map, the counters
  against the command words, response contents and clocks, the open-time guard (lone request; busy row; late write with an empty queue), PHY update at 64 phases, scheduling preferences.

## Model bugs this exposed (fixed, not papered over)

1. The controller and the device checker both related a column command only to the *previous* write/read. JESD79-5 Tables 255-257 and the tWTR_L window relate every two commands of a bank group:
   WR BG0, WR BG1, WR BG0 at tCCD_S spacing is 16 clocks between the two BG0 writes against tCCD_L_WR2 = 24. `tests/exact.rs` saw a 16-clock minimum; the checker (`crates/ddr5/src/device.rs`)
   said nothing. Fixed in both: the controller keeps the last read/write per bank group (`ctrl.rs`), the device keeps `bg_wr` and checks tCCD_L_WR/WR2 and tWTR_L against it when another group's
   write came in between (reads need no state: tCCD_L <= 2 x tCCD_S). New cases in `crates/ddr5/tests/chk_cases/data.rs` (x8 WR2, x4 WR, x8 partial write, tWTR_L), each with a negative one nCK inside.
2. A row past the open-time limit (`max_open_trefi` x tREFI1) kept taking row hits: a write stream pushed the recovery of the last write ahead of the clock for ever, so the guard that closes the row
   could not fire (only visible with refresh stopped or in REFsb mode, where the periodic PREab does not close the row). A row past the limit now takes no more hits.

## Survivors (47), all explained

| group | mutants | argument |
| --- | --- | --- |
| E1 `NONE = -(1 << 40)` (23:20, 23:25) | 4 | a sentinel for "never happened"; any value below `-(longest limit)` behaves the same, the first command comes thousands of clocks after the reset (init waits tDLLK etc.), `NONE + limit` never reaches it. `1->0` makes it 0: still below the first command clock |
| E2 `mr0_value` `22->21` (params 117) | 1 | `(rl - 22) / 2` vs `(rl - 21) / 2` in integer division: equal for every even CL, and every DDR5 CL of the bins is even |
| E3 MR4 values `0x11/0x01` (239) | 4 | the device keeps only OP[4:3] of an MRW to MR4 (`device.rs`: `keep \| (op & 0x18)`); OP[2:0] is the read-only refresh-rate field. The values `0x10/0x12/0x00/0x02` write the same register contents; `tests/behav.rs` checks OP[4] (FGR) |
| E4 `seq` start and step (252, 331 `1->2`) | 2 | only the order of sequence numbers is used; the offset and the step do not change it (`1->0` is killed: age order is lost) |
| E5 initial values overwritten before use: `refab_busy`, `next_tick`, `rfm_ba`, `init_seen_at` (260, 266, 276, 283) | 4 | `refab_busy` is read only with `last_refab = NONE`; `next_tick` is assigned when initialization ends and read only after; `rfm_ba` is assigned when `rfm_latched` is set; `init_seen_at` is assigned with `init_seen` and read only behind it |
| E6 RAAMMT 96 and its guard (274 x2, 559:65) | 3 | unreachable: an ACT stream cannot take a bank from RAAIMT (32 / 16) to 96 (80 / 64 more ACTs of one bank) because from RAAIMT the bank is latched for RFM: in all-bank mode every ACT is blocked, in same-bank mode the bank address is blocked, and the RFM is out within tens of clocks; a REF decrements by RAAIMT. `tests/traffic.rs` pins that the device never sees RAAMMT with RFM on |
| E7 priority of the open-time guard `(0,0,0,0)` (552) | 4 | the first tuple element 0 beats every other class (>= 1); the remaining three elements only order two guard candidates against each other |
| E8 `m - t_act < max_open` `<` to `<=` (555) | 1 | one clock at the boundary of a margin (the limit is 2 tREFI1 of the 5 tREFI1 the device allows); a column command in that one clock is as legal as in the clock before |
| E9 scheduling priorities (556 x4, 558 x4, 559 x3, 563) | 12 | the class numbers (col 1, ACT 2, PRE 3), the same-direction / other-bank-group / other-ACT-bank-group preferences and the tie break only order commands that are all legal at the same clock: legality is enforced by `e_act/e_col/e_pre/e_refab/e_refsb` (`tests/exact.rs`: every limit met exactly, never exceeded; the device and DFI checkers silent on every run). The preferences are measured in `the_scheduler_batches_directions_and_alternates_bank_groups` (3% direction switches, 1-2% same-bank-group successions); flipping each one leaves a saturated run's statistics unchanged because at most clocks only one candidate is legal, so these mutants are not separable by any test of the protocol |
| E10 `slots.resize(i + 1)` `1->2` (574) | 1 | one more empty `Slot`: the deque is popped one per clock and an empty slot is the default |
| E11 `faw` window length 8 (594) | 3 | only the 4th most recent ACT is read; any length from 4 up is the same |
| E12 `_ => p.tmpc + 2` (734) | 2 | unreachable arm: the initialization uses only ZQ start/latch and DLL reset as MPC |
| E13 `for q in 0..2` `2->3` (762) | 1 | the DFI ratio is 1:2: the third phase of `rddata_valid` is constant 0 |
| E14 `[0u16; BURST_UIS]` `0->1` (769) | 1 | every element is overwritten by the eight words of the burst |
| E15 PHY update deadline (784 x3) | 3 | a safety net the traffic cannot reach: the acknowledge is decided by the scheduled data enables having drained; over 64 update phases of busy traffic `tests/behav.rs` asserts the worst drain plus the deadline's two clocks is below `tphyupd_resp` |

E9 is the weakest argument (a performance preference, not a protocol rule); it is stated as what it is.

## The ddr5 crate's mutation on the lines this lane changed (bench interamble, device)

`tools/mutate/mutate.py --pkg ddr5` with regions over `crates/ddr5/src/bench.rs` (write interamble, 296-342) and `device.rs` (the per-bank-group write history, the write-preamble overlap
check). Results: `docs/ref/ddr5/mutation-results/lane-ddr5mc-2026-12-07.tsv` (the tsv holds the first round; the x4 / partial-write cases killed `device.rs:1382` afterwards). 82 mutants: 35 killed
(new tests: `crates/ddr5/tests/interamble.rs`, four cases in `chk_cases/data.rs`), 6 do not compile, 41 survive. 16 of the survivors are on lines this lane and the previous one did not change (the BL32
bookkeeping, the DQ/DM scheduling of a burst, the pre-existing preamble pattern check) and are out of scope here. 25 are on lines the previous lane changed:

* `bench.rs` 307, 310, 311, 312, 315, 330, 333, 335, 337 (23): the static tail of the previous burst (low postamble, DQS Z, DQ/DM unknown) and which of its events a following burst drops. At the pins
  the only consumers are the device's preamble check (DQS sampled at fixed mid-UI points; a Z level is accepted where a low bit is expected) and data capture at the DQS edges; the events in question are
  static levels equal to the next burst's own first events or sit between samples. The interamble tests (every spacing from tCCD_S to +11, all three MR8 preamble lengths, both bank group relations,
  data read back) pass with them. Argued, not proven: open for a waveform-level oracle (the device has no rule on DQS between bursts).
* `device.rs` 2740 (2: `<` to `<=`, `&&` to `||` in the overlap condition): same observation points; `<=` moves the boundary by one UI at which both levels are equal. Argued, not proven, like the 23 above.

These 25 are the open item of this lane (see STATE.md): the ddr5 mutation catalogue is not at zero unexplained on the interamble lines.

The `tphyupd_resp` line of `crates/dfi-phy/src/ddr5.rs` (3 mutants over `-p dfi-phy -p ddr5-mc`): all killed.
