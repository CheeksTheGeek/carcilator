<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR4 memory controller core (lane agx-lp4): state and resume note

Crate `crates/lpddr4-mc` (x16, one channel, 8 banks, BL16, one rank) against `crates/lpddr4` (JESD209-4E device model + checker). Structural twin of `crates/lpddr5-mc`.
Agilex backend: `crates/agilex-emif/src/back.rs` `Lpddr4Back`, `bench::run_lpddr4(_h)`, `crates/agilex-emif/tests/lpddr4.rs`.

## The DFI gap

`crates/dfi-phy` has DDR4, DDR5, LPDDR5 and LPDDR6 PHYs and NO LPDDR4 PHY, and no DFI LPDDR4 link description exists in `crates/dfi`. So the controller does not sit on a DFI. It returns
the command bus pins of one CK cycle (`Lpddr4Mc::step() -> Cycle`) and `link::Link` is an ideal pin driver around `lpddr4::Device` (CKE / CS / CA centred on the rising edge, the write
waveform (two clocks of DQS preamble, DQ / DMI centred on every DQS edge, releases cancelled when the next burst is chained), the read capture at every CK edge while the device drives
DQ and DQS). A DFI LPDDR4 PHY (and a DFI 4.0 / 5.x LPDDR4 mapping) would be a new `dfi_phy::lpddr4` module; the controller would then stop owning the waveform.

## Done

* `src/params.rs`: every limit is a `lpddr4::Timings` row at the running clock (tRCD, tRPpb / ab, tRAS, tRRD, tFAW, tPPD, tCCD, tRTP, tWR, tWTR, tRFCab / pb, tpbR2pbR, tMRD, tMRW, tZQCAL,
  tZQLAT, tINIT5, tREFI, tDQSCK(max)); RL / WL / nWR / nRTP from the latency band of the clock (`Tables 100/101`); MR1 / MR2 (nWR, RL, WL codes of the band).
* `src/ctrl.rs`: per-bank FIFO queues; `e_act / e_pre / e_prea / e_col / e_refab / e_refpb` earliest-legal-time functions over a SHADOW of bank, refresh, bus state (ps, never read from the
  device); priority refresh > column (same direction first, then oldest) > ACT > PRE; open page or auto-precharge page policy; REFab (soft when idle or urgent at `max_postpone`, PREab / PRE drain)
  or REFpb round robin over banks 0..7 (`pb_batch`), debt in tREFI/8 units; init = reset low, CKE low tINIT3, CKE high, tINIT5, MRW MR1, MRW MR2, MPC ZQ Start, tZQCAL, MPC ZQ Latch, tZQLAT.
* `src/fault.rs`: `Short(Lim)` (21 limits), `ActGap`, `MrwGap` (a split ACT / MRW pair, never executed), `RefSkip`, `RefBurst`, `RefOpen`, `RdClosed`, `ActOpen`, `PbRepeat`, `MrReserved`,
  `MrBand`, `Rfu`, `InitEarly`; `Fault::rule()` names the one device rule each must hit.
* Tests (`cargo test --release -p lpddr4-mc`, 6 tests): `tests/traffic.rs` (init at 7 configurations, clean traffic at 7, `seed_sweeps`: 7 configurations x {REFab open page, REFpb open page, REFab
  auto-precharge with no postponement, REFpb auto-precharge with a batch of 4} x 20 seeds x 1500 ops, 0 device violations, every read data-checked, refresh commands issued in every run)
  and `tests/faults.rs` (every `Short` limit at 7 configurations, 12 protocol knobs, control runs).
  7 configurations = (rate, Gb, tCK ps): 4267 8 468; 3200 8 625; 3200 16 625; 2133 4 938; 1600 2 1250; 1066 8 1875; 533 1 3750.
* Not separable by construction (the tests pin this down): tRC (= tRAS + tRP is implied: PRE is never earlier than tRAS and the ACT never earlier than tRP after it) and tFAW (= 4 x tRRD in
  Table 88, and a REFpb is spaced by tRRD too): a controller one clock short on these alone reports nothing. tCCD (= BL/2 bus time): a short overlaps two bursts, so the strobe / data rules of
  both fire too (`tCCD` is among them). tRRD when it is 4 nCK or less (533): that is the four cycles an ACT occupies on the command bus. tMRD when it equals tMRW (10 nCK, rates <= 1066):
  one gate violation is both rules.
* Controller model bug count: none found in `crates/lpddr4` (the checker flagged only my own shadow mistakes: chained write bursts must keep DQS driven, see `Link::drive_write`).

## Remaining (resume here)

1. Carcilator E2E for the controller and the Agilex 5 LPDDR4 shell: `crates/lpddr4-mc-carc` (foreign module, `Send`), `rtl/lpddr4_mc/{lpddr4_mc_core,tb_lpddr4_mc}.sv` (an independent
   xorshift generator + associative-array scoreboard; the pins of `Link` become module ports and the device model a second foreign module), `tools/lpddr4mc/{build.sh,run_all.sh}`,
   mirroring `tools/lpddr5mc` (see docs/ref/lpddr5mc/wip/STATE.md). Then the port-exact Agilex 5 LPDDR4 shell (the LPDDR4 section of the Agilex 5 EMIF guide: 238 ports) in
   `tools/agilexemif/gen_shell.py` + `agx_widths.py` + `check_ports.py` (new config `agx5_lpddr4`, `crates/lpddr4-mc-carc/src/agilex.rs` `AgxLpddr4Core`, build.sh LPDDR4 branch), as for
   `agx5_lpddr5` (docs/ref/agilexemif/wip/STATE.md).
2. Controller features not implemented: BL32, MWR / partial writes (the Agilex backend does read-modify-write), MRR / MR4 temperature refresh multiplier, periodic ZQ calibration, self refresh,
   power down, CKE low, frequency set point switching, command bus / write leveling / read training, RFM, DQS oscillator, two channels (the device crate supports two), byte mode (x8),
   read / write DBI, ODT, data bus inversion, PPR, tRAS(max) forced close (the idle close at `close_after` cycles keeps rows far below it).
3. Mutation testing of `ctrl.rs` (tools/mutate/mutate.py), an SV reference controller (`rtl/lpddr4mc_ref*`), a rule-ID table per scheduler constraint with clause citations, version
   history, `docs/design/lpddr4-mc.md`.
4. A DFI LPDDR4 PHY in `crates/dfi-phy` (see above).

Commands (from `models/`): `export CARGO_TARGET_DIR=/mnt/bulk/carc-target/agx-lp4 TMPDIR=/mnt/bulk/carc-scratch-models/agx-lp4/tmp; taskset -c 1-15,17-31 prlimit --as=$((16*1024*1024*1024)) -- timeout 1500 cargo test --release -p lpddr4-mc -p agilex-emif`;
`cargo clippy --release -p lpddr4-mc -p agilex-emif --all-targets -- -D warnings`.
