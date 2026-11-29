<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# periph-carc

The `periph` models as Carcilator foreign modules (`Cargo.toml` is generated from `Cargo.toml.in` by `tools/periph/build.sh`; the crate
is not a workspace member). Every module is COMBINATIONAL (no `carc_clock`), evaluated on every input change with `io.time()`, plus a `wake`
input on a free-running clock for the models' own timers (a model is at most one wake period late, never early). Open-drain I2C lines are
`*_lo` pull-low outputs that the testbench wire-ANDs; SPI lanes are `*_o` / `*_oe` pairs resolved in the testbench.

| Protocol | Modules | Reference RTL (`rtl/periph_ref/`) |
|----------|---------|-----------------------------------|
| I2C | `I2cController` (register-block / EEPROM scripts with a scoreboard, Hs-mode with `HS`), `I2cTarget` (register block, 24C02, 24C256), `I2cMonitor` (dual F/S + Hs checker with `HS`) | `i2c_target_regs.sv` (16 registers, general call, clock stretching, Hs-mode), `i2c_ctrl_eeprom.sv` (RTL controller: page write, ACK polling, sequential read), `tb_i2c.sv` |
| SPI | `SpiController` (memory / flash / flash-feature scripts), `SpiFlash` (W25Q128JV, persistence image `+SPI_IMAGE`), `SpiMonitor` | `spi_target.sv` (all four modes, ID / single / dual / quad read, write), `tb_spi.sv` |
| UART | `UartLink` (stimulus + scoreboard), `UartMonitor` | `uart_loop_fifo.sv` (16x receiver, FIFO, transmitter), `tb_uart.sv` |
| 16550 | `U16550Host` (register-bus master with a scripted test, the `Mirror16550` checker, a 16550 model as serial peer, defect injection) | `uart16550.sv` (16550-compatible UART with FIFOs, IIR priorities, modem, loopback, THRE delay), `tb_u16550.sv` |
| JTAG | `JtagDriver` (scan script + scoreboard), `JtagTap` (model TAP, second device of a chain), `JtagMonitor` | `jtag_tap.sv` (IDCODE, BYPASS, SAMPLE/PRELOAD, EXTEST, user register), `tb_jtag.sv` |

Build one testbench: `tools/periph/build.sh <i2c|spi|uart|u16550|jtag> <name> <out dir> [-G PARAM=VAL ...]`; run the whole gate:
`tools/periph/run_all.sh` (fault runs are selected by plusargs and must show the expected rule ID; see the header of `run_all.sh`).
Unit tests and clippy: `tools/periph/test.sh`.

## Plusargs

`+FAULT=n` (RTL fault of the reference design, in each testbench header), `+I2C_FAULT=`, `+SPI_FAULT=`, `+UART_FAULT=`, `+UART_PPM=`,
`+I2C_SEED=` `+SPI_SEED=` `+UART_SEED=` `+JTAG_SEED=`, `+I2C_N=` ..., `+PERIPH_QUIET` (count violations without printing), `+PERIPH_STRICT`
(the first violation is fatal).

## Findings

See `docs/ref/carcilator-findings.md`: the periph modules use the facts recorded there (every output set on every evaluation, no `inout`
on foreign modules). A foreign module receives X before the drivers' time-0 outputs reach it: the SPI, UART and JTAG monitors skip
observations while a clock-like line is X (otherwise an idle-high clock looks like an edge at time 0).
