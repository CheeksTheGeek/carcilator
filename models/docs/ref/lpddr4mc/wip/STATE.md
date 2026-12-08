<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR4 memory controller core (lane agx-lp4): state and resume note

Crate `crates/lpddr4-mc` (x16, one channel, 8 banks, BL16, one rank) against `crates/lpddr4` (JESD209-4E device model + checker). Structural twin of `crates/lpddr5-mc`.
Agilex backend: `crates/agilex-emif/src/back.rs` `Lpddr4Back`, `bench::run_lpddr4(_h)`, `crates/agilex-emif/tests/lpddr4.rs`.

## The DFI link (lane lp4phy, done)

DFI 6.0.1 dropped LPDDR4, so the link follows DFI 4.0 / 5.2 (docs/ref/dfi/versions.md, "LPDDR4"). `crates/dfi`: `MemType::Lpddr4` (2-clock command groups, CS high in the first, reference clock = 3 after the WRITE-1 / READ-1 group, 6-bit CA in `dfi_cmdaddr[5:0]`),
`McCycle::{reset_n, cke}` (per phase, unchecked). `crates/dfi-phy/src/lpddr4.rs` `Lpddr4Phy` (ratios 1:1 and 1:2; `new(lpddr4::Config, r)`, `link()`, `classify`): pass-through PHY, the controller does the reset / CKE / MRW initialization over `dfi_reset_n` / `dfi_cke`;
write data = a delay line (`tphy_wrlat = WL + 1 - 2`, strobe waveform with chained-burst release cancel per data clock), reads collected from the device per RD command and always returned as 8 words (zeros when the device is silent, `short_reads`), `tphy_rdlat` 24, rolling word pointer.
`Lpddr4Mc::step_dfi(&DfiOut) -> DfiIn` (+ `set_link`) is the DFI layer over the unchanged pin-level scheduler (`Lpddr4Mc::step() -> Cycle`); `link::Link` is now the closed loop controller + PHY + `dfi::Checker` (`Link::new` 1:2, `with_ratio`, `tick` = one DFI clock).
Agilex backend runs it at 1:1 (`bench::run_lpddr4_h` returns DFI rule ids as `DFI:<rule>` next to the device rules).
Tests: `tests/traffic.rs` (device AND DFI clean, DFI command counts = controller stats; 7 configs x 4 modes x 20 seeds at 1:2), `tests/dfi_link.rs` (1:1 sweeps, checker liveness, PHY update under load), `tests/faults.rs` (every fault caught by exactly its device rule with the DFI checker clean; tCCD pinned: device tCCD + DFI WR/RD data rules).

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

* Carcilator E2E (lane lp4phy): `crates/lpddr4-mc-carc` (`Lpddr4McCore`, `AgxLpddr4Core`; Cargo.toml generated from Cargo.toml.in by build.sh, git-ignored), `rtl/lpddr4_mc/{lpddr4_mc_core,tb_lpddr4_mc}.sv` (independent xorshift generator + associative-array scoreboard),
  `tools/lpddr4mc/{build.sh,run_all.sh}`; `dfi-phy-carc` / `dfi_phy.sv` gained MEM 3 (LPDDR4: `RC` ratio, `GRADE` = rate, `DENSITY_GB`, `TCK_PS`) and the `dfi_reset_n` / `dfi_cke` ports (unconnected, hence 0, for the other memories), `dfi_params lpddr4 <ratio> <tCK> <rate> <Gb>`.
  Result (docs/ref/lpddr4mc/e2e-results.txt, `tools/lpddr4mc/run_all.sh <scratch>`, ~15 min): 9 configurations (the 7 speed classes at DFI 1:2, two at 1:1) x (REFab clean + REFpb clean + 20-seed sweep) = 18 clean + 180 sweep runs, all `LPDDR4MC-E2E: PASS`, 0 DFI / 0 device violations, bench writes / reads = the DFI checker's;
  76 fault runs (53 `Short` runs: 18 limits on 3200 Mbps 8 Gb and on 4267 Mbps 8 Gb, 17 on 533 Mbps 1 Gb (no tRRD); 20 protocol runs: the 12 knobs on 3200 Mbps 8 Gb and actgap / refopen / rdclosed / refskip on the other two (chosen, the other eight were not run there); tCCD cascade on three) each reported by exactly its own device rule, DFI checker clean (tCCD: the data bus overlap rules too), 15 no-fault controls silent.
  Not separable (as in the unit tests): tRC, tFAW (implied), tRRD at 533 (= the four cycles of an ACT). tRAS at 533 binds only on rare row sequences: its fault run uses +SEED=3 (seeds 1, 2, 4, 5, 6 report nothing, seed 3 and, at ROWS=3, seed 5 hit).
* Agilex 5 LPDDR4 shell (lane lp4phy): `agx5_lpddr4` (238 ports, four AXI channels, one controller + `dfi_phy` MEM 3 per channel, only s0 driven; LPDDR4-3200 8 Gb at DFI 1:2). `check_ports.py` 0 differences, and `tools/agilexemif/check_guide.py LPDDR4 [shell.sv]` re-derives the 238 ports (names, directions) straight from the guide's text
  (Tables 70 to 100 of UG-817467), independent of docs/ref/memshell/*.json and of the generator: 0 differences against the JSON and the shell. `Lpddr4DfiBack` (agilex-emif) is the DFI-port form of `Lpddr4Back` (shared request queue `L4Queue`).
  E2E (docs/ref/agilexemif/e2e-results-lp4phy.txt): see the agilexemif STATE.

## Remaining (resume here)

0. KNOWN DEFECT of `Lpddr4Mc::step_dfi` (PHY initiated update): while `dfi_phyupd_req` / the acknowledge is up the scheduler is not stepped, so its clock (refresh debt, tREFI) falls behind real time by the length of every update; the device counts real time. Bounded per update by `tphyupd_resp`, unbounded over many updates, and no run is long enough to show it (the update tests request 6 updates, the E2E 3000 clocks apart at most). Fix: keep stepping the controller's clock (a no-issue step) while blocked. Do it with a rerun of both gates.

1. Controller features not implemented: BL32, MWR / partial writes (the Agilex backend does read-modify-write), MRR / MR4 temperature refresh multiplier, periodic ZQ calibration, self refresh,
   power down, CKE low, frequency set point switching, command bus / write leveling / read training, RFM, DQS oscillator, two channels (the device crate supports two), byte mode (x8),
   read / write DBI, ODT, data bus inversion, PPR, tRAS(max) forced close (the idle close at `close_after` cycles keeps rows far below it).
2. Mutation testing of `ctrl.rs` (tools/mutate/mutate.py), an SV reference controller (`rtl/lpddr4mc_ref*`), a rule-ID table per scheduler constraint with clause citations, version
   history, `docs/design/lpddr4-mc.md`.

Commands (from `models/`): `export CARGO_TARGET_DIR=/mnt/bulk/carc-target/agx-lp4 TMPDIR=/mnt/bulk/carc-scratch-models/agx-lp4/tmp; taskset -c 1-15,17-31 prlimit --as=$((16*1024*1024*1024)) -- timeout 1500 cargo test --release -p lpddr4-mc -p agilex-emif`;
`cargo clippy --release -p lpddr4-mc -p agilex-emif --all-targets -- -D warnings`.
