# alexforencich/verilog-i2c (i2c_master) against the 24C02 EEPROM target model

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/vi2c.sh`, bench `tools/oss/rtl/tb_vi2c.sv`. Nothing cloned is committed (clone `/mnt/bulk/carc-scratch-models/oss3/vi2c`,
`https://github.com/alexforencich/verilog-i2c` at `a65be4045e898a52e791c6ee71f8f79a7cd2e129`, MIT).

**Result: PASS** (`OSS vi2c: PASS`): in both runs 46 bytes read back from the EEPROM model are identical to what was written (20 ACK-polling transactions, 32 missed
acknowledges as the model is busy programming). The bus checker reports the documented findings below, and only those: `I2C-T3 I2C-T10 I2C-P7` at the
design's own prescale for 400 kHz (1231 violations), `I2C-P7` alone (16 violations) with a slower SCL and idle time left between transactions.

## Design, inspection, what runs

`rtl/i2c_master.v` only (an I2C controller with AXI-Stream command and data ports; the other files of the repository, `i2c_slave`, the Wishbone / AXI-Lite wrappers
and the cocotb tests, are not used). The design is unmodified. Controller side of the bench: a command sequencer (`issue`, `push`) for the design's command word
(address, start / read / write / write-multiple / stop) and data stream. Target side: `periph_i2c_tgt` KIND 1 (24C02: 256 bytes, 8-byte pages, write cycle 200 us),
`periph_i2c_mon` (UM10204 Fast-mode checker) on the wire-ANDed bus.

Sequence: page write of 8 bytes at 0x00 (pointer + 8 data bytes in one `write_multiple` transaction), ACK polling (address + pointer, repeated until the target
acknowledges), sequential read of 8 bytes (pointer write, repeated start, 8 reads, the last with STOP), a second page at 0x40, random-address reads
(`0x43`, `0x02`), a read across the erased / written boundary, a write that starts mid-page and wraps inside its page (0x5C), and a page at the top of the memory (0xF8).
Every byte read is compared with what the EEPROM must hold (pages wrap inside the page, unwritten bytes read 0xFF).

## Findings (design; rule IDs of docs/ref/periph/rules.md)

* **I2C-T3 `Tlow` (1231 times at prescale 63).** The design's formula for the SCL period is `prescale = Fclk / (4 * Fscl)`; for 100 MHz and 400 kHz that is 62.5, i.e.
  63 (397 kHz), and its SCL low time is 129 clocks = 1.29 us, below the Fast-mode minimum tLOW of 1.3 us (UM10204 Table 11). A 50 % duty cycle cannot meet tLOW at exactly 400 kHz;
  the second run uses prescale 68 (368 kHz, low 1.37 us) and the rule is gone.
* **I2C-T10 `Tbuf` (790 ns).** The core starts a new transaction one clock phase after the previous STOP; tBUF (1.3 us in Fast-mode) is the controller's job and is not enforced.
  With back-to-back commands every STOP -> START gap is 790 ns. The second run leaves 2 us idle between transactions (`+GAP_NS=2000`) and the rule is gone.
* **I2C-P7 `NackContinue` (16 times, both runs).** After a NACK of the address byte the core goes on with the transaction: `STATE_ADDRESS_2` strobes `missed_ack` and still
  enters `STATE_WRITE_1` (or `STATE_READ`), so the data byte of the command is clocked out after a not-acknowledge (UM10204 3.1.6: the controller must issue STOP or a
  repeated START). It happens at every ACK-polling attempt that meets a busy EEPROM. The data of the command is consumed by it, which the bench relies on (a flush
  of the AXI-Stream queue after each transaction would hide it otherwise).

No model change was needed. `+PERIPH_PER_RULE=<n>` (new, `crates/periph-carc/src/common.rs`) prints the first n violations of each rule id instead of the first 40 overall;
without it the first run would show only I2C-T3.
