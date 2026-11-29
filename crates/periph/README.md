<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# periph

Simulator-independent models of the low-speed peripheral protocols. Sources, the time contract and every "defined here" choice:
`docs/ref/periph/README.md`; the rule catalogue: `docs/ref/periph/rules.md`.

| Module | What |
|--------|------|
| `i2c` | `Controller` (7/10-bit addressing, repeated START, clock synchronisation and stretching, arbitration and retry, NACK handling, general call), `Target` engine with `RegBlock` and `Eeprom` (24Cxx) behaviours, `Checker` (UM10204 timing and protocol rules), `Bench` |
| `spi` | `Controller` (modes 0-3, MSB/LSB first, single/dual/quad phases, CS timing, `Phase::Hold` /HOLD periods with junk pulses for CPHA = 0, /WP held between transfers with `set_wp` and the tWHSL / tSHWL guard times), `Target` engine, `Flash` (W25Q128JV: 03h 0Bh 3Bh 6Bh BBh EBh 02h 32h 20h 52h D8h C7h 05h 35h 15h 01h 31h 11h 06h 04h 50h 9Fh 90h ABh B9h 66h/99h 5Ah 4Bh, busy timing, protection; suspend / resume 75h 7Ah, security registers 42h 44h 48h, individual locks 36h 39h 3Dh 7Eh 98h, /WP + SRP / SRL, non-volatile status bits with a persistence image, /HOLD in the engine), `Checker` (rules SPI-T13 tWHSL / SPI-T14 tSHWL for Write Status Register with SRP = 1: W25Q128JV 9.6 note 3), `Rig` |
| `uart` | `Tx` (5-8 data bits, parity none/odd/even/mark/space, 1/1.5/2 stop, break, baud error, per-character faults), `Rx` (16x oversampling), `Checker`, `U16550` register model (with the THRE interrupt delay rule), `Mirror16550` (the model in lock step with an RTL 16550 as a checker) |
| `jtag` | `State` (16-state TAP), `Tap` (IR/DR, BYPASS, IDCODE, EXTEST, SAMPLE/PRELOAD, user register, TRST), `Driver` (resets, IR/DR scans, chains), `Checker`, `Rig` |

Every checker is a set of named, cited `Rule`s (`I2C-T1`..., `SPI-T4`..., `UART-R1`..., `JTAG-S2`...). Tests (`cargo test -p periph`):

* `tests/<proto>_rules.rs`: every rule has a clean twin (every time exactly AT its minimum) and one mutation (1 ps off, or one defect) that
  must trigger that rule and no other;
* `tests/catalogue.rs`: `docs/ref/periph/rules.md` equals the `Rule` enums (regenerate with `PERIPH_WRITE_CATALOGUE=1`);
* `tests/<proto>_models.rs`: known-answer transactions, every mode / format / width, arbitration, stretching, errors, cadence independence.

The Carcilator side is `crates/periph-carc` (foreign modules), `tools/periph/` (shell generator, build, run_all) and `rtl/periph_ref/`.
