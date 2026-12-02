# ultraembedded/core_ddr3_controller against the DDR3 component model (WORK IN PROGRESS: stops after 7 operations)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/wip/ue_ddr3.sh` (out of the `tools/oss/*.sh` gate on purpose), PHY stand-in `tools/oss/rtl/oss_ddr3_phy.sv`, bench `tools/oss/rtl/tb_ue_ddr3.sv`. Nothing cloned is committed
(clone `/mnt/bulk/carc-scratch-models/oss3/ddr3c`, `https://github.com/ultraembedded/core_ddr3_controller` at `a03492a6000ca0185c615060b171bda64806a7bb`).

## Design and bench

`src_v/ddr3_axi.v` (+ `ddr3_axi_pmem.v`, `ddr3_axi_retime.v`, `ddr3_core.v`, `ddr3_dfi_seq.v`) is an AXI-4 DDR3 controller with a DFI interface that runs the DRAM in **DLL-off mode** at 100 MHz (MR0 `0120h` CL 6, MR1 `0001h`
DLL disable, MR2 `0008h` CWL 6). Its PHYs (`src_v/phy/xc7`, `ecp5`) are Xilinx / Lattice primitive designs and its testbench uses a vendor DDR3 simulation model, so neither is used: `oss_ddr3_phy.sv` is a
behavioural PHY written from the xc7 PHY's source (command pins registered at `clk_i`, CK inverted, 2:1 write serialisation with DQS a quarter clock behind the first beat, DQ captured a quarter clock after
each DQS edge, `rddata_valid` = `rddata_en` delayed `TPHY_RDLAT + 1`). The device is `ddr3_comp` (x16, 2 Gb, `+DLL_OFF_CLOCK`, tCK 10 ns). The bench is an AXI-4 master with a shadow memory (random INCR bursts of
1..16 beats, random byte strobes, 16 pages over all banks, read back with compare).

## Result so far

* **Model bug, FIXED: `INIT(clock stable)` demanded DES at the CKE-high edge.** JESD79-3F 3.3.1 step 3 says "a NOP or Deselect command must be registered ... before CKE goes high"; the controller idles
  with NOP (CS# low, RAS# / CAS# / WE# high) and was reported (`DES not registered at the CKE-high edge`). `crates/ddr3/src/modes.rs` accepts DES or NOP now; test `crates/ddr3/tests/nop_cke.rs` (the init with
  a NOP at the CKE edge is clean; with the old check it fails).
* With that fixed the model reports 0 violations on the power-up sequence (RESET_n low 250 us, 600 us start delay, MRS in the order MR2, MR3, MR1, MR0, ZQCL), the refreshes, and every command of the
  first operations; every byte that was read back before the stop compares equal.
* **Open: the controller stops serving requests after the 7th operation** (`random ops op 7`: 6 writes and 5 reads done, the AXI read of the 7th accepted, no R data ever). The model sees `Prea` and `Ref` at
  959 us and no read / write command after that; refreshes go on for a while (a REF at 18 ms) and the model's `tREFI(postpone)` rule reports 390 times from 22 ms on (refresh stops too: a stuck controller). Not yet
  separated: a deadlock of `ddr3_core` after a refresh that overlaps a pending read, or a defect of the bench's AXI driver or PHY stand-in (everything the controller read before is correct). The next step is a waveform of
  `ddr3_core.state_q` / `ram_req_w` / `id_fifo_space_w` over 953 .. 960 us.
