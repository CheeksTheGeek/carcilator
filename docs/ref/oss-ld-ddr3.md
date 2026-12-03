# LiteDRAM DDR3 against the DDR3 component model (NOT DONE: the core generates; no bench runs)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

State: **no bench runs yet; this item is open.** What was established, so the next lane starts from facts:

* LiteDRAM's DDR3 PHYs: `S7DDRPHY` (K7 / A7 / V7: OSERDESE2 / ISERDESE2 / IDELAYE2 / ODELAYE2, all plain Verilog in the Vivado 2025.2 unisims), `USDDRPHY` / `USPDDRPHY` (the PHY class supports DDR3 at 800 ..
  1600 MT/s), ECP5, Gowin, and the Verilator-only `SDRAMPHYModel` (no pins). There is no DDR3 simulation PHY with pins (`*SimPHY` exists for LPDDR4 / LPDDR5 only).
* **The UltraScale route generates.** `litedram_gen` refuses `memtype: DDR3` with `USDDRPHY` only because `LiteDRAMUSDDRPHYCRG` asserts `memtype in ["DDR4"]` (the CRG does nothing memtype-specific).
  `tools/oss/gen/litedram_us_ddr3.py` shows that CRG a DDR4-tagged copy of the configuration (LiteDRAM unmodified); with `tools/litedram/x16_us_ddr3_wb.yml` (one MT41K128M16, 2 Gb x16, sys 200 MHz, 1:4, native
  port, Wishbone CSR) it produces `litedram_core.v` with the same primitive set as the DDR4 flow (the `tools/litedram` stand-ins for the SecureIP SERDES and the MMCM, the staged unisims, `gen.sh`'s POR and
  glitch patches apply unchanged). Its CSR map is identical to the DDR4 core's (`csr.csv` diff: only the date), so the shared `tools/litedram/cal_driver.svh` register tasks apply. Constants that differ from the
  DDR4 core (`sdram_phy.h`): `SDRAM_PHY_CWL 8` (DDR4: 9), `SDRAM_PHY_WRPHASE 0` (3), `DDRX_MR_WRLVL_RESET 6` (769), `SDRAM_DDR3` instead of the DDR4 MR3 value; CL 11, 4 phases, 2 modules, 512 delay taps, 8 bitslips
  as for DDR4.
* The generated `init_sequence()` is the DDR3 one (control ODT|RESET_N, CKE, MR2 `0x218`, MR3 `0`, MR1 `6`, MR0 `0xd70`, ZQCL) and translates with `tools/oss/gen/init_seq_sv.py`.
* **What is missing:** the bench (`tb_litedram_ddr4.sv` ported to the DDR3 pins, `ddr3_comp` from `tools/ddr3/gen_shell.py 16 2048 DDR3-1600K`, `crates/ddr3-carc`), a copy of `cal_driver.svh` with the DDR3 constants above
  and a single-pattern DDR3 MPR check (`mpr_check_module` checks the three DDR4 patterns 0x55 / 0x33 / 0x0f; DDR3 has one, MR3 A2 enable without the DDR4 MR3 bits), and the training values: the BIOS flow
  against the real model took hours of simulation for DDR4 (`litedram-ddr4.md`: the full run's 54 000 s bound), so a `+FAST_CAL` start from the DDR4 taps (write delay 80, read bitslip 4 / delay 256) with a narrow MPR
  scan would be the way. Each Carcilator build of the bench is 45 min on 2 cores unloaded (1 .. 2 h loaded). The init-only smoke run (`+INIT_ONLY`: JEDEC init, hardware control, 40 us of refresh) was not run either.
