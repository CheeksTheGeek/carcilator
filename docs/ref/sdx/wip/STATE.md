<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# sd2 lane state

Round 2 SD follow-ups (items a - d) are complete except the gaps listed here. Nothing is half done; this note lists what a next round would do.

* Item c (SDIO SPI): no Carcilator SystemVerilog testbench (a bit level SPI engine, `sdx-carc` modules and `rtl/sdx_ref/tb_spi.sv` would be the next step); the byte level bench, checker and 11 fault runs are in `tests/sdio_spi.rs`.
* Item b (nbdd0121/sdhci): the 20-seed sweep of the RTL fails (2 of 20 pass); the root cause is not isolated (see `docs/ref/oss-sdhci-nbdd.md`: one candidate is the clk_i / SDCLK buffer handoff in the write path, another the SD clock stopped inside a block). A waveform of seed 1 (`+SDX_SEED=1 +NBDD_FAST_ID`) is the next step.
* ADMA3 / SD Host Controller 4.20 / Version 4 mode: out of scope by the task; the 4.20 PDF is readable now (13,454 lines of text).
* SD Express and the base-bus runs have no seed support in their host programs beyond the card timing (`sdx_sx` is excluded from the sweep).
