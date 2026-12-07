# Open source designs run against the models: status

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Gate: every `tools/oss/*.sh` prints `OSS <name>: PASS`. A PASS means the design's traffic / data checks hold and the checker reports **exactly the documented findings** (design violations, each with our
rule ID, in the design's `docs/ref/oss-*.md`). Every design of the table passes its script; the findings (rule IDs of our checkers against the design) are the documented, exactly-gated part of the result.

| design (pinned in its script) | model it runs against | script | state | doc |
|---|---|---|---|---|
| verilog-pcie (AU250 / AU280 / P-Tile) | PCIe endpoint shells | `verilog_pcie.sh`, `verilog_pcie_au280.sh`, `verilog_pcie_ptile.sh` | PASS | `oss-verilog-pcie.md`, `oss-verilog-pcie-ptile.md` |
| LitePCIe | PCIe UltraScale+ shell | `litepcie.sh` | PASS | `oss-litepcie.md` |
| Corundum | PCIe / AXI shells | `corundum.sh` | PASS | `oss-corundum.md` |
| open-nic-shell | QDMA shell | `open_nic.sh` | PASS | `oss-open-nic.md` |
| xdma_uart | XDMA shell | `xdma_uart.sh` | PASS | `oss-xdma-uart.md` |
| LiteDRAM DDR4 (USPDDRPHY) and MIG | DDR4 model | `tools/litedram/`, `tools/mig/` (E2E gates) | PASS (before this session) | `litedram-ddr4.md` |
| ZipCPU/sdspi (SPI-mode SD host) | SD card model | `sdspi.sh` | PASS, SD-T8 | `oss-sdspi.md` |
| mczerski/SD-card-controller | SD card model | `sdc.sh` | PASS, SD-T6, SD-X2; **model bug fixed** (NAC gap in multiple block reads) | `oss-sdc.md` |
| alexforencich/verilog-uart | UART link model | `vuart.sh` | PASS | `oss-vuart.md` |
| alexforencich/verilog-i2c | I2C 24C02 target model | `vi2c.sh` | PASS, I2C-T3, T10, P7 | `oss-vi2c.md` |
| hdl-util/hdmi | HDMI link sink | `hdmi_util.sh` | PASS, HDMI-I3, A3 (+ B1 / A4 / B2 four-state); **model bug fixed** (HDMI-I3 polarity) | `oss-hdmi-util.md` |
| hamsternz/DisplayPort_Verilog | DP sink and checker | `dpv.sh` | PASS, DP-A2, D5, L6, L11; non-enhanced framing is a recorded model limitation | `oss-dpv.md` |
| ultraembedded/core_ddr3_controller | DDR3 component model | `ue_ddr3.sh` | PASS with data checking (1500 random operations + sweep); **the stop after 7 operations was our bench** (unaligned bursts the design does not support, its own `SIMULATION` assertions fire); **design finding: `tREFI(postpone)`** (refresh period 782 clocks = 7.82 us > tREFI, first after ~22.5 ms, gated in an idle-tail run); **model bug fixed** (INIT(clock stable) accepts NOP) | `oss-ue-ddr3.md` |
| LiteDRAM LPDDR4SimPHY | LPDDR4 die model | `ld_lpddr4.sh` | PASS as findings + data check: the simulation PHY as generated violates **`tDQSS`, `tWPRE`, `WR(strobe)`, `X(write data)`** on the first write (strobe toggles before / after the burst: functional PHY, root-caused); the data check (200 random full / masked writes, read bitslip scan, 0 violations) holds **only with the bench's DQS pad gate** `+DQSGATE`; fault run (flipped bit) caught; bench tDQSCK fixed | `oss-ld-lpddr4.md` |
| LiteDRAM LPDDR5SimPHY | LPDDR5 die model | `ld_lpddr5.sh` | PASS as finding + data check: as generated the SimPHY violates **`X_data`** (unleveled WCK2CK phase, a tie of the die's capture edge; LiteDRAM's init never levels WCK2CK); with the bench's command-path shift (`+CMDSHIFT=2500`) the data check holds (200 random full / masked writes, read bitslip scan) with 0 violations; fault run caught; **model bug fixed** (`ZQ_seq` fired for a ZQ latch in background mode) | `oss-ld-lpddr5.md` |
| ZipCPU/qspiflash `spixpress` | xSPI NOR flash model (1S-1S-1S, 03h Read Zero Latency) | `xspi_flash.sh` | PASS (ID, 64 KB erase, program, single and pipelined reads, NOR AND, status polling); **finding: XSPI-S4** (the last SCK pulse of a memory read rises on the CS# rise edge, 6 reads; clean with 14.5 ns CS# delay); **checker bug fixed** (XSPI-K4 measured across clock stops) | `oss-xspi-flash.md` |
| enjoy-digital/litesata (Migen / LiteX SATA host core) | Serial ATA CRC / scrambler (`crates/sata`); the core itself is not at the pins (transceiver PHY) | `litesata.sh` | NOT RUN AT THE PINS (no PASS against the models); its own unit tests pass: (50 passed, 37 subtests) + 40 random CRC sequences and the 65 535 Dword scrambler sequence identical to `crates/sata`; **not run against the device models** (stated) | `oss-litesata.md` |

Not done (stated, not hidden): LiteDRAM generated for DDR3 (`docs/ref/oss-ld-ddr3.md`: the USDDRPHY DDR3 core generates with `tools/oss/gen/litedram_us_ddr3.py` and shares the DDR4 core's CSR map; the DDR3 bench, the DDR3 constants / MPR of the calibration driver and the training values are not done).
DDR5: LiteDRAM has no DDR5 PHY or controller (litedram 2026.8: GENSDR, ECP5, Gowin, 7-series, UltraScale(+), LPDDR4, LPDDR5, RPC DRAM); GitHub searches for an open DDR5 controller
(`ddr5`, `ddr5 controller`, `ddr5 verilog`) return only verification testbenches without RTL (`Shehab-Naga/ddr5_phy`: "the RTL is not included") and DDR5 PHY write-path fragments (`abdelrhman-oun/DDR5_PHY_WriteOperation`, not a controller).
Display: an open DisplayPort source exists (hamsternz); no open eDP / DP2.x source was found.

Model bugs found by these designs and fixed (each with a test): HDMI-I3 polarity (`crates/hdmi/tests/packet_start.rs`), SD NAC gap between blocks (`crates/periph/tests/sd_block_gap.rs`), DDR3 `INIT(clock stable)`
accepting NOP (`crates/ddr3/tests/nop_cke.rs`), LPDDR5 `ZQ_seq` on a background-mode latch (`crates/lpddr5/tests/chk.rs`). No Carcilator bug needed a repro this time (`docs/ref/carcilator-findings.md` unchanged): the observations about Carcilator are behaviours of the LRM
(four-state X in the HDMI ACR header), of the frontend defining `VERILATOR` (hdl-util's serializer is removed), and of the `--two-state` flag.
