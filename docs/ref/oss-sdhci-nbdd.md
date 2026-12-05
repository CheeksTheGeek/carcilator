# nbdd0121/sdhci (SD Host Controller, SDHCI register set, PIO) against the SD card model

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/sdhci_nbdd.sh`, bench `tools/oss/rtl/tb_sdhci_nbdd.sv`, wrappers `tools/oss/rtl/sdhci_nbdd_prims.sv`, register bridge `crates/sdx-carc/src/nbdd.rs` (`NbddBridge`), driver `sdx::sdhci::Driver::run_pio`.
Nothing cloned is committed: clone `/mnt/bulk/carc-scratch-models/oss/sdhci_nbdd`, `https://github.com/nbdd0121/sdhci` at `e0587c599594906828b6f862259627343fcbe760` (Apache-2.0, SystemVerilog). The design is unmodified.

@@RESULT@@

## What was read before anything ran

`sdhci.core` (FuseSoC: a `lint` target, Verilator lint-only; file list = `rtl/sd_card_detect.sv`, `sd_clock_div.sv`, `sd_cmd_ctrl.sv`, `sd_cmd_intf.sv`, `sd_dat_ctrl.sv`, `sd_dat_intf.sv`, `sd_host_intf.sv`; dependencies `lowrisc:prim:ram_2p / flop / flop_2sync / pulse_sync`),
`verilator/lint_waiver.vlt` (one WIDTH waiver), `util/check_tool_requirements.py`, `tool_requirements.py`, `python-requirements.txt` (tool version checks for FuseSoC, not run), `vendor/lowrisc_ip/prim*/*.core` (the generated-wrapper recipe) and `vendor/lowrisc_ip/prim/util/primgen.py`
(**read, not run**). Nothing in the clone is executable by the flow: there is no simulation target, no testbench and no software in the repository. The clone was verified clean (`git status --porcelain` empty) before every build.

lowRISC `prim_flop`, `prim_flop_2sync` and `prim_ram_2p` are *generated* by `primgen.py` from the `prim_generic_*` implementations (one-to-one instantiation wrappers). The script does not run the clone's Python: `tools/oss/rtl/sdhci_nbdd_prims.sv` plays the role of primgen's output
(three wrappers that instantiate the unmodified `prim_generic_flop`, `prim_generic_flop_2sync`, `prim_generic_ram_2p`). `prim_pulse_sync.sv` and `prim_assert.sv` (included by the generic cells) are compiled as they are.

## The bench

* `sd_host_intf` is the top. Its register file is a 256 byte BRAM style port (`bram_en`, `bram_we[3:0]`, `bram_addr`, `bram_wrdata`, registered `bram_rddata`): a write is one cycle of `en` with the byte enables of the access, a read is one cycle of `en` and the data is valid after the next rising edge of `clk_i`.
  The bridge (`NbddBridge`, a Carcilator foreign module) changes its port at the falling edge of `clk_i` and samples `bram_rddata` at the next falling edge, and implements the driver's `RegIf` (offset, size, value) on that port. **The same `Driver` program runs against the behavioural model (`tests/sdhci_rules.rs`, `pio_only_program_runs_clean_on_the_model`) and against the RTL**.
* The RTL has no DMA (`Capabilities`: no SDMA, no ADMA2) and Auto CMD12 only (no Auto CMD23): the program is `run_pio`: init, ACMD6 (4-bit), PIO writes (CMD24; CMD25 + Auto CMD12; CMD23 + CMD25) and PIO read-backs (CMD17; CMD18 + Auto CMD12; CMD23 + CMD18), every block compared.
* Clocks: `clk_i` 100 MHz, `sd_base_clock` 50 MHz (2 x the 25 MHz SD base clock the controller advertises). The card is the periph SD card (`periph_sd_card`, SDHC, 4-bit) and the base protocol checker (`periph_sd_mon`), as `tools/oss/sdc.sh`; the host outputs reach the card 8 ns after the SD clock edge (the time contract of `docs/ref/sd/README.md`).
  The sdx rules of the 9.10 deltas are not exercised by this driver and `sdx_mon` is not attached.
* Card detect: `sdcd_ni` is held low (card inserted), `DebouncePeriod` 40 clocks.

@@FINDINGS@@
