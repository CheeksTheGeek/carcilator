<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Low-speed peripheral protocols: sources and "defined here" choices

The `crates/periph` models (I2C, SPI, UART, JTAG) are written from the public documents below. The rule catalogue is
[rules.md](rules.md) (generated from the `Rule` enums, gated by `crates/periph/tests/catalogue.rs`). PDFs are kept outside git in
`/mnt/ssd/carc-models-specs/periph/`.

## Sources

| Protocol | Document | File | Used for |
|----------|----------|------|----------|
| I2C | NXP UM10204 "I2C-bus specification and user manual", **rev 7.0, 1 October 2021** (the latest) | `UM10204.pdf` | sections 3.1.3-3.1.15 (protocol), 5.3 (Hs-mode), 6.1 Table 11 (Standard / Fast / Fast-mode Plus timing), 6.2 Table 13 (Hs-mode timing), Table 4 (reserved addresses) |
| SPI | none (SPI has no standard). The clock-mode convention is the Motorola SPI block guide's CPOL / CPHA (not obtained, so stated as "defined here"). | | modes, lane mapping, chip select |
| SPI NOR flash | Winbond **W25Q128JV** datasheet revision F, 2018-03-27 | `W25Q128JV.pdf` | the flash model and the SPI timing numbers (sections 4, 6, 7.1, 8, 9.6) |
| UART | TI **TL16C550D** datasheet SLLS597E (the register- and behaviour-compatible successor of the PC16550D; the PC16550D datasheet could not be downloaded: the TI and archive URLs returned 404 / 503) | `TL16C550D.pdf` | framing (LCR Tables 6, 7), registers (Tables 1-3), FIFO trigger (Table 4), interrupts (Table 5), time-out, LSR, MSR, loopback |
| JTAG | IEEE Std 1149.1 is not public. TI **SSYA002C** "IEEE Std 1149.1 (JTAG) Testability Primer" (1997) | `TI-ssya002c.pdf` | chapter 3: the 16-state TAP, IR / DR, BYPASS, IDCODE, EXTEST, SAMPLE/PRELOAD |

The 24Cxx EEPROM model has no datasheet behind it (none was obtained): its behaviour is the common 24xx-family behaviour and every
detail is "defined here".

## Time contract and what an end-to-end run can and cannot see

Every pin-level model is `eval(t_ps, pins) -> pins`, time-driven. It acts on a pin edge when it sees it and on a timer when `t` reaches the
deadline it armed, so a coarse caller makes a model late and never early; calling twice with the same `(t, pins)` changes nothing. Every
protocol has a `cadence_independence` test running one scenario at several evaluation granularities (equal results, checker clean).
Under Carcilator each model is a combinational foreign module with a `wake` clock input (the testbench's 100 MHz clock): a model is at most
one wake period (10 ns) late. Consequence for fault injection: a controller timing fault of 1 ps (the unit-test size) disappears in
that jitter, so the Carcilator runs inject faults of two wake periods (20 ns); the unit tests inject exactly 1 ps.

## "Defined here" choices

I2C
* A bus is an ideal wired-AND of pull-low outputs; rise and fall times are not simulated; an undriven (X) line reads HIGH.
* Same-instant changes: the SCL edge is processed before the SDA change at the same instant (an SDA change together with an SCL rise is a
  START/STOP at tSU = 0, together with an SCL fall a data change at tHD;DAT = 0).
* Table 11's tHD;DAT minimum is 0 and cannot fail; the testable rules are tHD;DAT max of Hs-mode (Table 13) and tVD;DAT / tVD;ACK max of
  Table 11 (which apply only when the LOW period is not stretched: the checker assumes no stretching unless `assume_no_stretch` is cleared).
* Hs-mode (5.3): the Table 13 timing set (both capacitance columns) and the full entry / exit sequence. The controller (`Cmd::HsCode`,
  `Txn::hs_write` ...) sends S, the code 0000 1XXX at F/S speed, reads the not-acknowledge, and switches to Hs timing when SCL is seen
  HIGH before the repeated START (tH); the LOW before that Sr and its SCL rise are F/S, its tSU;STA / tHD;STA and everything up to the
  STOP are Hs; the STOP (tFS) returns to F/S timing (tBUF is the F/S one). Further Sr stay in Hs-mode (5.3.2). The SCLH current source
  is modelled as timing only: a flag (`Controller::current_source`, log `cs_log`) enabled at tH and whenever SCL is seen HIGH in Hs-mode,
  disabled after the Sr, after each acknowledge bit and at the STOP (no rise time is simulated). Defined here: SCLH HIGH:LOW is 1:2 (5.3.1),
  SDA changes 20 ns after the SCL fall in Hs-mode; an acknowledged code ends the transaction with a STOP and no Hs-mode.
  The dual checker (`Checker::new_dual`) switches its timing set at the Sr after a not-acknowledged code and back at the STOP; I2C-T11
  (HIGH at most 5/8 of the following LOW: the tolerance is defined here) and I2C-P8 (no second controller code after that Sr) exist only
  there, and the existing I2C-P4 flags an acknowledged code. An Hs-mode target differs from an F/S target only in speed (5.3.1): the RTL
  target recognises the code, enters Hs-mode at the Sr and leaves it at the STOP (`hs_o`), and only its acknowledge timing can break.
  Arbitration and clock synchronisation during the Hs part are not performed (5.3.1) and two controllers with Hs are not simulated.
* Controller defaults: SDA data changes 100 ns (Hs: 20 ns) after the SCL fall; the bus-free wait is tBUF (Hs: tHIGH); LOW = tLOW min, HIGH
  = the rest of the period; a lost arbitration releases both lines, waits for the winner's STOP and restarts the transaction.
* Joining a START within tHD;STA of another controller's START (3.1.8) is modelled; the "undefined" combinations of 3.1.8 are not.
* NackContinue (I2C-P7) is judged at the SCL fall of the extra pulse (an SCL rise followed by START/STOP is the Sr/STOP preamble).
* EEPROM (24Cxx): page write wraps inside the page, the write starts at the STOP (a repeated START abandons the data), the device NACKs
  its address during tWC (acknowledge polling), 24C04/08/16 carry memory address bits in the device address, `WP` NACKs data bytes.
  Against RTL (`rtl/periph_ref/i2c_ctrl_eeprom.sv`, Fast-mode timing at 100 MHz): page writes of 1 to PAGE+2 bytes (wrapping), acknowledge
  polling (a round must see at least one NACKed poll, otherwise no write cycle was seen), and the sequential read of the whole page against
  a shadow memory the controller keeps with the same wrap rule.
* Register block target (`RegBlock`, the model of `rtl/periph_ref/i2c_target_regs.sv`): the register map is defined here.

SPI
* CPOL = idle level of SCLK; CPHA = 0 samples on the leading edge and shifts on the trailing edge, CPHA = 1 the reverse (modes 0-3);
  the sample edge is rising for modes 0 and 3, falling for 1 and 2.
* Lane mapping: single = IO0 (controller to target) and IO1 (target to controller); dual and quad carry the bits of a clock in
  descending order on increasing lane numbers (IO0 is the lowest bit of the chunk; this is the W25Q numbering: quad IO0 carries bits 4 and
  0). LSB-first uses the same lane mapping on chunks taken from the low end of the byte (the flash itself is MSB-first only).
* An undriven lane reads 0; the controller drives IO2 and IO3 (/WP, /HOLD) HIGH in single and dual phases.
* An SCLK edge is processed before a lane change at the same instant.
* Chip select: SCLK idle at CS fall and rise (the datasheet states it for modes 0 and 3), no edges while deselected; the number of clocks
  being a multiple of 8 is an optional rule (`whole_bytes`, single-lane transfers only: the flash applies it to program/erase/write).
* Flash: the SFDP content is defined here (a valid JESD216 header and the density in the first basic-table words; the datasheet defers to an
  application note). Status bits are all volatile. WEL is cleared when a program/erase/status write is accepted; an ignored instruction
  leaves WEL set. Program/erase times are the typical column of 9.6 divided by a scale factor (`FlashTiming::scaled`); the maximum column is
  available. Suspend/resume, security registers, individual block locks, /HOLD and /WP are not implemented (gaps).
* The checker does not check tCLQX (output hold, 1.5 ns), tSHCH (covered by SPI-S3) or the 3.0-3.6 V versus 2.7-3.0 V frequency split;
  FR = 133 MHz.

UART
* The receiver is a 16x oversampling receiver (start re-check at 8 ticks, bits every 16 ticks, only the first stop bit checked); after a
  framing error or break it waits for the line to be HIGH before hunting for the next start bit.
* Line checker tolerances: an edge may be off its bit boundary by `tol_ppm` (3 %) of the elapsed time plus one 16x tick; the next start
  bit may come early by the same tolerance of the frame time plus one tick; a LOW line longer than a character time plus that slack is a
  break (exactly one character time of zeros with a LOW stop bit is a framing error of 0x00).
* 16550: the THRE interrupt one-character-delay rule (TL16C550D, FIFO interrupt mode operation, transmitter rule 2) is modelled: in FIFO
  mode the interrupt is delayed by one character time minus the last stop bit time unless two bytes were in the transmit FIFO at once
  since it was last empty, and the first one after FCR0 changes is immediate. Defined here: the FIFO "becomes empty" when its last
  byte moves into the shift register; "the last stop bit time" is one bit time (also for 1.5 / 2 stop bits); a second write within
  one bit time of a write to an idle transmitter counts as "two bytes at once" (the datasheet's td15 is 8-24 16x-clock cycles); enabling
  IER1 with an empty FIFO raises the interrupt at once and counts as the first one after an FCR0 change; a transmit-FIFO reset (FCR1)
  raises it at once; a write to the THR cancels a pending delayed interrupt. The baud clock is ideal (`divisor * 16 * clk_ps`); auto flow
  control is not implemented (it is not part of the 16550).
* 16550 under Carcilator (`rtl/periph_ref/uart16550.sv` against `U16550Host`): the bus is synchronous (strobes for one clock, `rdata`
  registered, the host changes outputs on the falling clock edge); modem pins are logical (HIGH = asserted); time comparisons between
  the RTL and the model (INTRPT rise and fall, the modem output pins) have a tolerance of two bit times (`Mirror16550`), register values
  are compared exactly, so the script reads status only at quiescent points; UART-S4 fires when INTRPT rises while the model holds the
  THRE interrupt back by more than the tolerance, UART-S5 when a due THRE interrupt is missing for more than the tolerance, UART-S6 for
  every other INTRPT / IIR disagreement, UART-S7 for LSR / MSR disagreements.

JTAG
* All numeric timing (set-up / hold of TMS and TDI, tCO, TCK high and low) is defined here: the public primer states only the edges.
* Registers update on the falling TCK edge in the Update states; TDO is high impedance outside Shift-DR and Shift-IR; an instruction code
  the device does not implement selects BYPASS; the instruction register captures 0001 (low bits 01, the rest 0).
* A TCK edge is processed before a TMS / TDI / TDO change at the same instant.
