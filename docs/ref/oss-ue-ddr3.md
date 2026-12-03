# ultraembedded/core_ddr3_controller against the DDR3 component model (PASS)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/ue_ddr3.sh` (in the `tools/oss/*.sh` gate; prints `OSS ue-ddr3: PASS`), PHY stand-in `tools/oss/rtl/oss_ddr3_phy.sv`, bench `tools/oss/rtl/tb_ue_ddr3.sv`. Nothing cloned is committed
(clone under `$OSS/ddr3c`, `https://github.com/ultraembedded/core_ddr3_controller` at `a03492a6000ca0185c615060b171bda64806a7bb`).

## Design and bench

`src_v/ddr3_axi.v` (+ `ddr3_axi_pmem.v`, `ddr3_axi_retime.v`, `ddr3_core.v`, `ddr3_dfi_seq.v`) is an AXI-4 DDR3 controller with a DFI interface that runs the DRAM in **DLL-off mode** at 100 MHz (MR0 `0120h` CL 6, MR1 `0001h`
DLL disable, MR2 `0008h` CWL 6). Its PHYs (`src_v/phy/xc7`, `ecp5`) are Xilinx / Lattice primitive designs and its testbench uses a vendor DDR3 simulation model, so neither is used: `oss_ddr3_phy.sv` is a
behavioural PHY written from the xc7 PHY's source (command pins registered at `clk_i`, CK inverted, 2:1 write serialisation with DQS a quarter clock behind the first beat, DQ captured a quarter clock after
each DQS edge, `rddata_valid` = `rddata_en` delayed `TPHY_RDLAT + 1`). The device is `ddr3_comp` (x16, 2 Gb, `+DLL_OFF_CLOCK`, tCK 10 ns). The bench is an AXI-4 master with a shadow memory (random INCR bursts of
1, 2, 4, 8 or 16 beats aligned to their size, random byte strobes, 16 pages over all banks, read back with compare, 1500 operations and a final sweep).

## Result

`OSS ue-ddr3: PASS`: 1500 random operations plus a sweep of all 16 pages (1021 bursts written, 1508 reads, 30 557 bytes compared), `DDR3 VIOLATIONS: 0` over the traffic run (about 3 ms of simulated time) (power-up, MRS, ZQCL, the refreshes,
every ACT / RD / WR / PRE), and the design's own `SIMULATION` assertions (`ddr3_axi_pmem.v`) enabled (`-DSIMULATION`). The data check can fail: `+PHY_FLIP_WR=3` flips one DQ bit of the third write in the PHY stand-in and the
bench must report `UE-DDR3: FAIL page .. word .. byte .. read .. want ..` (the script requires it).

## The stop after 7 operations was the bench, not the controller (root cause)

The earlier lane saw the controller stop after the 7th operation (the AXI read accepted, no R data; the earlier lane's 390 `tREFI(postpone)` reports from 22 ms on were taken as a sign of a stuck controller, they are not, see the next section). Separation, with a trace of `ddr3_core`
(`state_q`, `refresh_q`, `cmd_accept_w`, `ram_req_w`, id-FIFO count) and of the AXI handshakes (`+TR_FROM_US=950 +TR_TO_US=1300` of `tb_ue_ddr3.sv`):

* The controller was **not** deadlocked: after the 7th operation `state_q = IDLE`, `ram_req_w = 0`, id-FIFO count 0, the refresh timer ran and the `PRE all` + `REF` at 959 us were issued normally; the model reported 0 violations.
  It was idle because it had nothing left to do: the AXI read had been accepted with a start at word 3 of a 16-byte chunk (core request address `0x10e60`, the burst start `0x10e6c`), the AXI front end (`ddr3_axi_pmem.v`) issued **two** 128-bit chunk reads
  (`rd_remain_q <= arlen[7:2]`: `(arlen >> 2) + 1` chunks from the chunk containing the start), whose R beats were 1 + 4 = 5 (seen in the trace), and the response counter waits for the burst's further beat(s) that no chunk carries.
* The stimulus was outside what the design supports. The design asserts it itself: under `SIMULATION`, `ddr3_axi_pmem.v` prints `ERROR: Non-aligned bursts not supported yet` and `$fatal`s when `awlen != 0 / arlen != 0`
  and `addr & ((len + 1) * 4 - 1) != 0`, i.e. a multi-beat burst has to start aligned to its own size. The bench had issued random unaligned INCR bursts of 1..16 beats (legal AXI, unsupported by this design). Building the
  unchanged bench with `-DSIMULATION` reproduces the assertion at the first unaligned burst (before the hang), which is the evidence that it is the bench.
* Fix (ours): the bench issues bursts of 1, 2, 4, 8 or 16 beats aligned to their size; `-DSIMULATION` is part of the build so the design's assertions would fire on a stimulus defect instead of a silent stall.
  The controller itself needed no change. The one-line summary for the design: it is a sound DDR3 controller for aligned bursts and it does not support unaligned multi-beat INCR bursts (documented in its source,
  not in its README; it hangs the AXI master that issues one instead of returning an error).

## Design finding: the refresh period is longer than tREFI (rule `tREFI(postpone)`)

The 390 `tREFI(postpone)` reports of the earlier run (first at 22 480 160 000 ps) have nothing to do with the stop: the passing run of this lane, given a 40 ms idle tail (`+IDLE_US=40000`, a plusarg that only
keeps the clocks and the controller running), reports the same `DDR3 RULE-COUNT tREFI_postpone: 390`, first at 22 480 160 000 ps, with the data compare passing. The cause is in the design: `ddr3_core.v`
reloads `refresh_timer_q` with `DDR_REFRESH_CYCLES = (64000 * DDR_MHZ) / 8192 = 781` when it reaches zero, so the timer period is 782 clocks = 7.82 us at 100 MHz, while tREFI is 7.8 us (JESD79-3F §4.15, refresh
at TC <= 85 C). Measured REF-to-REF spacing under traffic (`+TR_FROM_US=1200 +TR_TO_US=1260`, REF commands on the DFI): 7.71 / 7.81 / 7.87 / 7.77 / 7.86 / 7.79 / 7.97 us, mean 7.83 us. The refreshes therefore
fall behind by about 20 ns each; the model's rule (at most 8 refreshes postponed, JESD79-3F Figure 60) is first exceeded after about 22.5 ms. This is a defect of the design against the standard (a DRAM that
is refreshed too slowly loses data after a while; the 64 ms retention budget still holds for hundreds of milliseconds, so nothing is lost in a short run). The gate runs it: a 26 ms idle tail must report exactly
`tREFI_postpone` (and no other rule), first after 20 ms, with the data compare passing. Fixing the design would be `DDR_REFRESH_CYCLES - 1` as the reload value.

## Model bug fixed on the way (earlier lane)

**`INIT(clock stable)` demanded DES at the CKE-high edge.** JESD79-3F 3.3.1 step 3 says "a NOP or Deselect command must be registered ... before CKE goes high"; the controller idles with NOP (CS# low,
RAS# / CAS# / WE# high) and was reported (`DES not registered at the CKE-high edge`). `crates/ddr3/src/modes.rs` accepts DES or NOP now; test `crates/ddr3/tests/nop_cke.rs` (the init with a NOP at the CKE edge is clean).
Re-verified this session: with the old check restored (`cs_n != high`) the test fails (`nop_at_the_cke_high_edge_is_legal ... FAILED`); with the fix it passes.
