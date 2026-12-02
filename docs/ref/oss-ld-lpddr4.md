# LiteDRAM LPDDR4SimPHY against the LPDDR4 die model (WORK IN PROGRESS: does not pass)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/wip/ld_lpddr4.sh` (out of the `tools/oss/*.sh` gate on purpose), generator `tools/oss/gen/litedram_simphy.py`, bench `tools/oss/rtl/tb_ld_lpddr4.sv`, venv script
`tools/oss/litedram_env.sh` (uv, the pins of `tools/litedram/setup.sh`). Nothing generated is committed.

**State: FAIL, not root-caused to the end.** What exists and works:

* LiteDRAM's own generator has no branch for its LPDDR4 / LPDDR5 simulation PHYs (they are LiteDRAM's Verilator co-simulation PHYs, `litedram/phy/lpddr4/simsoc.py`); `litedram_simphy.py` builds that SoC
  without CPU, UART and Migen DRAM simulator and adds what the standalone generator gives its cores (Wishbone CSR slave, native user port, `init_done`, pads as `_o` / `_i` / `_oe` ports):
  `litedram_core.v` (960 KB, 1:8, sys 78.125 MHz, CK 625 MHz, `MT53E256M16D1`), CSR map, `sdram_phy.h` with the init sequence.
* Bench: five clocks of the simulation PHY from one 400 ps tick, CSR driver (the generated `init_sequence()`: reset, CKE, MRW MR1 / 2 / 3 / 11 / 12 / 13 / 14, ZQ start and latch), hardware control, read
  bitslip scan, masked writes through the native port. The die's RESET_n and CKE are held low by a board pull-down until the driver asserts reset (the generated core drives both high out of its
  own reset: DFII control resets to hardware control, JEDEC power-up forbids it; `+NOPWRGATE` shows `tINIT1` / `tINIT3`).
* The die model accepts the whole initialisation: no violation on the MRW writes or the ZQ calibration.

What fails: the first write burst. The model reports `tDQSS` (first DQS rising edge 12.8 ns = 8 tCK = one `sys` period before the window of WL = 8 tCK after the write command; `+WRPHASE=3` / `5` move
it to 11.2 / 13.6 ns, i.e. the offset follows the command phase, it does not go away), `tWPRE` (DQS low only 400 ps before the first edge, 2 tCK required), `X(write data)` and `WR(strobe)` at the same burst, so no
word is written and no read bitslip returns data (`read bitslip scan 0 .. 0 of 4`). Candidates not yet separated: (a) the simulation PHY is a functional PHY (its output enables are `delayed()` sys-cycle signals,
its DQS preamble is shaped by a pattern generator, its data / strobe serializers use `sys8x_ddr` / `sys8x_90_ddr`) and is not built to meet JEDEC write timing; (b) the clock phase relations of the bench
(all five clocks derive from one tick; the serialisers count slots from the reset release) are not the ones Verilator's clocker produces. A waveform of the first write (command phase, `dqs_oe`, `dq_oe`)
against the five clocks decides between them.

Not done: LPDDR5 (`litedram/phy/lpddr5/simphy.py` exists and would use the same generator with `LPDDR5SimPHY`).
