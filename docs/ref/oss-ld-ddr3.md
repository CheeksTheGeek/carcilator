# LiteDRAM DDR3 against the DDR3 component model (NOT DONE: what was established)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

State: **no bench runs yet.** This note records what was checked, so the next lane starts from facts.

* LiteDRAM's DDR3 PHYs: `S7DDRPHY` (K7 / A7 / V7: OSERDESE2 / ISERDESE2 / IDELAYE2 / ODELAYE2 / IOBUF / IOBUFDS / OBUFDS), `USDDRPHY` / `USPDDRPHY` (the PHY class supports DDR3 at 800 .. 1600 MT/s), ECP5, Gowin,
  and the Verilator-only `SDRAMPHYModel` (no pins). There is no DDR3 simulation PHY with pins (the `*SimPHY` classes exist for LPDDR4 / LPDDR5 only).
* The standalone generator (`litedram_gen`, litedram `17c5b519`) refuses `memtype: DDR3` with `sdram_phy: USDDRPHY` (`LiteDRAMUSDDRPHYCRG: assert memtype in ["DDR4"]`), so the UltraScale DDR3 route of the DDR4 flow
  would need a custom SoC like `tools/oss/gen/litedram_simphy.py`, not a yml. The 7-series route generates: `tools/litedram/x16_k7_ddr3_wb.yml` (one MT41K128M16, 2 Gb x16, DDR3-1600, sys 200 MHz, 1:4, K7DDRPHY, native
  port, Wishbone CSR) produces a 14 796-line `litedram_core.v` with `PLLE2_ADV` (VCO 1600 MHz; 400 / 200 / 800 / 800 at 90 degrees), 4 `BUFG`, `IDELAYCTRL`, 16 `IDELAYE2`, 45 `ODELAYE2`, 45 `OSERDESE2`,
  16 `ISERDESE2`, 16 `IOBUF`, 2 `IOBUFDS`, 1 `OBUFDS`, `FDCE` / `FDPE`. All of these are plain Verilog in the Vivado 2025.2 unisims (no SecureIP, unlike the OSERDESE3 / ISERDESE3 of the DDR4 flow);
  `tools/litedram/models/plle2_sim.v` is our stand-in for the PLL (written for this, not yet exercised), the rest would be staged and patched with `tools/litedram/patch_unisims.sh`.
* The generated `init_sequence()` translates with `tools/oss/gen/init_seq_sv.py` (it is the DDR3 one: control ODT|RESET_N, CKE, MR2 `0x218`, MR3 `0`, MR1 `6`, MR0 `0xd70`, ZQCL), so the DDR3 initialisation needs no
  hand-written driver.
* What is missing, and why it was not attempted: `K7DDRPHY` is not usable without BIOS-style calibration (read leveling through MPR over rdphase x bitslip x IDELAY taps, write leveling / write latency calibration through
  ODELAY, wrphase and bitslips), i.e. a port of `liblitedram/sdram.c` for the 7-series PHY (the existing `tools/litedram/cal_driver.svh` is the UltraScale+ / DDR4 port: 512 taps, DDR4 MR3 / MPR values), and each
  Carcilator build of such a bench costs 1 .. 2 hours on the loaded host (the LPDDR4 / LPDDR5 SimPHY builds of this lane: 2 min unloaded, 114 .. 160 min loaded; the DDR4 flow: 45 min on 2 cores). A scan-based
  shortcut (as for the LPDDR4 / LPDDR5 SimPHYs) does not apply: the read and write sides cannot be separated without MPR.
