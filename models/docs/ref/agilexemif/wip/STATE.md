<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Agilex 5 / Agilex 7 M-Series EMIF shells (lane agilexemif): state and resume note

Design: docs/design/agilex-emif.md. Rules: docs/ref/agilexemif/rules.md (AGX5-*: 20, AGX7M-*: 21). Crate `crates/agilex-emif`; foreign modules `crates/ddr4-mig-carc/src/agilex.rs`
(`AgxDdr4Mc`) and `crates/ddr5-mc-carc/src/agilex.rs` (`AgxDdr5Core`), shared pin code `crates/agilex-emif/carc_pins.rs.inc`; SV: `rtl/agilex_emif/{agilex_ddr4_core,agilex_ddr5_core,tb_agilex}.sv`;
tools: `tools/agilexemif/{gen_shell.py,check_ports.py,agx_widths.py,build.sh,run_all.sh,faults.txt}`.

## Done

* Item 1 Agilex 5 (DDR4 and DDR5) and item 2 Agilex 7 M-Series (DDR4 and DDR5): port-exact generated shells (80 / 120 / 62 / 60 ports compared both ways against the guides' tables), the 256-bit AXI4
  front end, the DDR4 (`ddr4-mig`) and DDR5 (`ddr5-mc`) beat backends, the port monitor, 16 shell faults + 10 master faults, Rust tests (`cargo test --release -p agilex-emif`: 12 tests: rule table 20 + 21 cases x negative / at-limit / picosecond-exact, 26 shell-fault and 16 master-fault isolation runs on both families, clean traffic 20 seeds x 2 families on a flat memory and 3 seeds x 2 families on the DDR4 and DDR5 controllers (DDR5 device checker clean); clippy -D warnings clean),
  Carcilator E2E (`tools/agilexemif/run_all.sh <scratch> [config]`), results in docs/ref/agilexemif/e2e-results.txt: ALL PASS on 4 configurations, 180 runs (agx5_ddr4 45, agx7m_ddr4 46, agx5_ddr5 44, agx7m_ddr5 45): clean fast + composed (DDR4), reserved-burst directed run, 22 / 23 fault runs each (monitor reports exactly the rule; shell faults fail the SV reference, master faults leave it passing), 20-seed sweeps, 0 DDR4 / DFI / MIG / DDR5 device violations.
* Gate traps hit: xargs -L1 joins a line with trailing blanks to the next one (jobs.txt lines are stripped); `grep VIOLATION` also matches `DDR4 VIOLATIONS: 0` (the gate greps `^AGX: VIOLATION`); the TB must wait past the core reset (200 ns) before the awvalid pulse of MFAULT=10.
* Command: `CARC_TAG=agilexemif POOL=3-10 JOBS=6 tools/agilexemif/run_all.sh /mnt/bulk/carc-scratch-models/agilexemif` (builds four models, ~15 min each in parallel when started by hand with
  `tools/agilexemif/build.sh <config> <dir>`; then `SKIP_BUILD=1` with the SAME scratch dir).

* LPDDR4 (lane lp4phy): `agx5_lpddr4` (238 ports re-derived from the guide text by check_guide.py, shell 0 differences; four AXI channels, controller `crates/lpddr4-mc-carc` `AgxLpddr4Core` + `dfi_phy` MEM 3 per channel at DFI 1:2, LPDDR4-3200 8 Gb; `rtl/agilex_emif/agilex_lpddr4_core.sv`, build.sh LPDDR4 branch). E2E: 64 runs ALL PASS (clean, reserved-burst, 22 fault runs each caught by exactly their rule, DataFlip 20 seeds, 20-seed sweep, 0 DFI / device violations), docs/ref/agilexemif/e2e-results-lp4phy.txt.
* LPDDR5 (lane lpddr5e2e): `agx5_lpddr5` (242 ports, four AXI channels s0..s3, one LPDDR5 controller + `dfi_phy` MEM 1 per channel; only s0 is driven) and `agx7m_lpddr5` (77 ports); `check_ports.py`: 0 differences for all six configs; widths of the LPDDR5 `mem_*` pins in agx_widths.py (`LPDDR5_MEM`, defined here);
  `crates/lpddr5-mc-carc/src/agilex.rs` (`AgxLpddr5Core`), `rtl/agilex_emif/agilex_lpddr5_core.sv`, `tools/agilexemif/build.sh` LPDDR5 branch (agx5: BG 1:4 6400 Mbps, agx7m: 16B 1:2). E2E: 89 runs, ALL PASS (clean, reserved-burst, 20-seed sweeps, 22 / 23 fault runs each caught by exactly their rule, 0 DFI / device violations), docs/ref/agilexemif/e2e-results.txt.
  Attribution trap (FIXED in lane agx-lp4): D13 DataFlip used to also fire STRB-1 / ORD-1 when the flipped lane value equalled what a masked write (or another same-ID burst) would have stored, because the monitor
  attributed a mismatch by VALUE. `chk.rs` now treats every hypothesis (strobe ignored, reserved / failed-exclusive write executed, reorder, FIXED / WRAP as INCR) as a statement about the WHOLE beat: it must fit every lane the transfer
  reads, and it is firm only when it explains at least two differing lanes (a single corrupted lane cannot be that). A one-lane explanation is reported as DATA-1 and re-attributed to the rule only once that rule is proven by a firm
  report elsewhere in the run (`Monitor::proven` / `ambig`; truly indistinguishable single-lane runs stay DATA-1). The per-configuration seed pin (`agx5_lpddr5:+SEED=2`) and the `<config>:<plusarg>` syntax of faults.txt / run_all.sh are gone;
  run_all.sh runs DataFlip at every seed of the sweep (`fD13s<seed>`, checked `DataFlip sweep: 20 seeds, 0 wrong`). Rust: `rules.rs` `single_lane_coincidence_is_not_a_strobe_violation`,
  `single_lane_coincidence_with_a_reorder_is_not_ord`, `faults.rs` `data_flip_is_data_at_every_seed` (2 families x 20 seeds).

* LPDDR4 backend (lane agx-lp4): `back::Lpddr4Back` over `crates/lpddr4-mc` (x16, LPDDR4-3200 8 Gb; one 32-byte beat = one BL16 burst; RMW for partial strobes), `bench::run_lpddr4(_h)`, `tests/lpddr4.rs` (clean 2 families x 3 seeds,
  26 shell faults + 16 master faults each caught by exactly their rule with the LPDDR4 device checker clean). Since lane lp4phy it runs on the DFI LPDDR4 PHY (`lpddr4_mc::Link`, 1:1) and the DFI checker is part of the verdict (`DFI:<rule>` entries of `run_lpddr4_h`).

## Not done (resume here)

1. Agilex 5 second DDR5 channel is instantiated (s1 pins, mem_1 outputs tied) but only s0 is driven by the testbench; no run exercises s1.
2. ECC: not modelled. Agilex 5: ECC error buffer through the IOSSM mailbox (Chapter 13, Tables 252-253), x32 + ECC components, in-line ECC for LPDDR (Table 29 area); M-Series: ECC events and
   source IDs (around the "Source ID" text, M-Series line ~2690), x40 / x72 lockstep with `wuser` / `ruser`. `ddr4-mig`'s SECDED(72,64) is NOT the guides' ECC and was not relabelled.
3. Lockstep (Agilex 5 Tables 10-11, M-Series lockstep section), 6-bit secondary-controller ID, HPS EMIF, `s0_axi4_clock_in` ASYNC mode, `s0_axi4lite_*` IOSSM sideband (outputs tied 0), auto-precharge
   and ALLSTRB hints (awuser[1:0] / aruser[0]: accepted, no effect), QoS priority, address-map tables (Agilex 5 Tables 234-237: the controllers' own maps are used).
4. DDR4 channel width: the guides' 256-bit port is an x32 DDR4 channel; `ddr4-dfi` has 8 or 9 lanes only, so the channel is x64 (64 DQ pins, 32-byte beat = half of the 64-byte word).
5. DDR5 `mem_*` pins are not driven by a device model (the device is behind the DFI in `dfi_phy`): outputs tied, inouts undriven.
6. Mutation testing (tools/mutate/mutate.py over `chk.rs` and `front.rs`), an independent SV reference *controller*, a compliance-spec map: not done.
7. Guide inconsistencies to confirm against a newer revision: M-Series `s0_axi4_aruser` printed `inout`; `arlen` text "0 and 128 255"; `awlock` "2-bit" with 'b0 / 'b1 values.

## Decisions "defined here" (each is a rule text in rules.md)

Reserved burst: not executed, SLVERR; exclusive monitor granularity = the burst's byte range, a failed exclusive write does not update memory (AXI4 A7.2.4); reads are answered in accept order;
writes are posted (B after the last beat is handed to the controller); Agilex 5 FIXED executed per AXI4 (the guide does not restrict it); Agilex 5 awlock ignored; unaligned Agilex 5 access executed with AXI4 lane
semantics ("might result in a data error" in the guide); widths of every port the guide gives no width for (agx_widths.py).

## Cleanup

`/mnt/bulk/carc-target/agilexemif*`, `/mnt/bulk/carc-scratch-models/agilexemif` (logs, builds) deleted when the lane finished except the E2E result file copied into the repo.
