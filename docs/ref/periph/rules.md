<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Periph rule catalogue

Generated from the `Rule` enums by `tests/catalogue.rs` (`PERIPH_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable. `Source` is the document and section, or `defined here` (see README.md for the reasoning behind each such choice).

## I2C

I2C bus checker (`periph::i2c::Rule`). Timing rules are UM10204 rev 7.0 Tables 11 and 13 minimums/maximums; rise and fall times are not simulated.

| ID | Name | Source | Rule |
|----|------|--------|------|
| I2C-T1 | TsuSta | UM10204 Table 11 / 13 tSU;STA | SDA falls for a repeated START at least tSU;STA after SCL rose |
| I2C-T2 | ThdSta | UM10204 Table 11 / 13 tHD;STA | SCL falls at least tHD;STA after the (repeated) START |
| I2C-T3 | Tlow | UM10204 Table 11 / 13 tLOW | SCL stays LOW at least tLOW |
| I2C-T4 | Thigh | UM10204 Table 11 / 13 tHIGH | SCL stays HIGH at least tHIGH (high phases that contain a START are covered by tSU;STA + tHD;STA) |
| I2C-T5 | TsuDat | UM10204 Table 11 / 13 tSU;DAT | an SDA data change precedes the SCL rise by at least tSU;DAT |
| I2C-T6 | ThdDatMax | UM10204 Table 13 tHD;DAT max (Hs-mode) | Hs-mode: the SDA data change follows the SCL fall within tHD;DAT max (Table 11's minimum is 0 and cannot fail) |
| I2C-T7 | TvdDat | UM10204 Table 11 tVD;DAT max | F/S/Fm+: SDA data is valid within tVD;DAT max after the SCL fall (assuming the LOW period is not stretched, note [3]) |
| I2C-T8 | TvdAck | UM10204 Table 11 tVD;ACK max | F/S/Fm+: the acknowledge bit is valid within tVD;ACK max after the SCL fall (assuming no stretching) |
| I2C-T9 | TsuSto | UM10204 Table 11 / 13 tSU;STO | SDA rises for a STOP at least tSU;STO after SCL rose |
| I2C-T10 | Tbuf | UM10204 Table 11 tBUF | a START follows a STOP by at least tBUF (not specified for Hs-mode) |
| I2C-P1 | ByteLen | UM10204 3.1.5, 3.1.4 | every byte is eight bits plus the acknowledge clock: a START, repeated START or STOP does not occur inside a byte |
| I2C-P2 | StartByteAcked | UM10204 3.1.15, Table 4 note [2] | the START byte 0000 0001 is not acknowledged (dummy acknowledge stays HIGH) |
| I2C-P3 | CbusAcked | UM10204 3.1.12, Table 4 note [3] | an address byte 0000 001x (CBUS) is not acknowledged by I2C-bus devices |
| I2C-P4 | HsCodeAcked | UM10204 5.3.2 | an Hs-mode controller code 0000 1XXX is followed by a not-acknowledge |
| I2C-P5 | TenBitReadHeader | UM10204 3.1.11 | a 10-bit read header 1111 0XX1 follows a repeated START after the same XX was addressed for write |
| I2C-P6 | GcSecondZero | UM10204 3.1.13 | the second byte after the general call address is not 0000 0000 |
| I2C-P7 | NackContinue | UM10204 3.1.6 | after a not-acknowledge the controller generates a STOP or repeated START, not another clock pulse |
| I2C-P8 | HsCodeInHs | UM10204 5.3.2 | the first byte after the repeated START that follows an Hs-mode controller code is a target address, not another controller code 0000 1XXX (needs the dual checker) |
| I2C-T11 | HsRatio | UM10204 5.3.1 (SCLH HIGH to LOW ratio of 1 to 2), tolerance defined here | in Hs-mode (between the controller code's repeated START and the STOP) each SCL HIGH period is at most 5/8 of the LOW period that follows it (needs the dual checker) |

## SPI

SPI checker (`periph::spi::Rule`). SPI has no standard: every row is `defined here` unless it names the W25Q128JV datasheet; the numbers of the T rules are its AC characteristics.

| ID | Name | Source | Rule |
|----|------|--------|------|
| SPI-S1 | IdleAtCsFall | defined here (W25Q128JV 6.1 for modes 0 and 3) | SCLK is at its idle level (CPOL) when chip select falls |
| SPI-S2 | IdleAtCsRise | defined here (W25Q128JV 6.1 for modes 0 and 3) | SCLK is at its idle level (CPOL) when chip select rises |
| SPI-S3 | ClockWhileDeselected | defined here (W25Q128JV 4.1) | SCLK does not toggle while chip select is HIGH (an edge closer than tSHCH to the chip-select rise is SPI-T11) |
| SPI-S4 | WholeBytes | defined here (W25Q128JV 8: writes must end on a byte boundary), enabled by `whole_bytes` | a single-lane transfer contains a multiple of 8 SCLK cycles (counts cycles, so only meaningful when every phase is single-lane) |
| SPI-T1 | Tslch | W25Q128JV 9.6 tSLCH (3 ns) | the first SCLK edge follows the chip-select fall by at least tSLCH |
| SPI-T2 | Tchsl | W25Q128JV 9.6 tCHSL (3 ns) | chip select falls at least tCHSL after the previous SCLK edge |
| SPI-T3 | Tchsh | W25Q128JV 9.6 tCHSH (3 ns) | chip select rises at least tCHSH after the last SCLK edge |
| SPI-T4 | Tshsl | W25Q128JV 9.6 tSHSL1 (10 ns, reads) / tSHSL2 (50 ns, erase, program, write) | chip select stays HIGH at least tSHSL between transfers |
| SPI-T5 | Tdvch | W25Q128JV 9.6 tDVCH (1 ns) | a controller-driven lane is stable at least tDVCH before the sample edge |
| SPI-T6 | Tchdx | W25Q128JV 9.6 tCHDX (2 ns) | a controller-driven lane does not change within tCHDX after the sample edge |
| SPI-T7 | Tclqv | W25Q128JV 9.6 tCLQV (6 ns) | a target-driven lane changes only within tCLQV after the shift edge (after /HOLD returns HIGH, from that edge: defined here, revision F gives no /HOLD timing) |
| SPI-T8 | Tshqz | W25Q128JV 9.6 tSHQZ (7 ns), 4.1 | the target releases its lanes within tSHQZ after chip select rises |
| SPI-T9 | MinPeriod | W25Q128JV 9.6 FR (133 MHz) | the SCLK period is at least 1 / FR |
| SPI-T10 | Duty | W25Q128JV 9.6 tCLH, tCLL (45 % of the period) | SCLK HIGH and LOW times are each at least 45 % of the period |
| SPI-T11 | Tshch | W25Q128JV 9.6 tSHCH (3 ns), reading defined here | an SCLK edge follows the chip-select rise by at least tSHCH (read as the setup of the deselect against the clock; a later edge while deselected is SPI-S3) |
| SPI-T12 | Tclqx | W25Q128JV 9.6 tCLQX (1.5 ns) | a target-driven lane does not change earlier than tCLQX after the shift edge (output hold); disabled with tCLQX = 0 |
| SPI-T13 | Twhsl | W25Q128JV 9.6 tWHSL (20 ns), note 3; 9.9 | with SRP = 1 (`srp`), /WP (IO2, driven by the controller) is stable from at least tWHSL before chip select falls through a Write Status Register instruction (01h, 31h, 11h) |
| SPI-T14 | Tshwl | W25Q128JV 9.6 tSHWL (100 ns), note 3; 9.9 | with SRP = 1 (`srp`), /WP does not change within tSHWL after the chip-select rise that ended a Write Status Register instruction |
| SPI-X1 | Contention | defined here (W25Q128JV 4.2) | the controller and the target do not drive the same lane at the same time |

## UART

UART line checker (`periph::uart::Rule`, R rules) and 16550 software-interface rules (S rules).

| ID | Name | Source | Rule |
|----|------|--------|------|
| UART-R1 | StopBit | TL16C550D 10 (stop bit), LCR Table 7 | the stop bit of a character is HIGH (a LOW stop bit is a framing error) |
| UART-R2 | Parity | TL16C550D LCR bits 3-5 (parity) | the parity bit matches the data bits for the configured parity (odd, even, mark, space) |
| UART-R3 | BitTime | defined here (tolerance `tol_ppm` + one 16x tick) | every edge inside a character is at a whole number of bit times from the start edge |
| UART-R4 | StopTime | TL16C550D LCR Table 7 (1, 1.5, 2 stop bits) | the next start bit does not begin before the configured stop-bit time has elapsed |
| UART-R5 | BreakUnexpected | TL16C550D LSR bit 4 (break) | the line is not held LOW for a whole character time (a break) unless breaks are allowed |
| UART-S1 | ThrOverflow | TL16C550D 3 (THR / transmit FIFO), LSR bit 5 | a byte is not written to the transmitter holding register / FIFO while it is full |
| UART-S2 | RbrUnderrun | TL16C550D LSR bit 0 (data ready) | the receiver buffer is not read while LSR bit 0 (data ready) is clear |
| UART-S3 | DivisorZero | TL16C550D divisor latches (baud rate generator) | a character is not transmitted or received with a baud divisor of zero |
| UART-S4 | ThreEarly | TL16C550D FIFO interrupt mode operation (transmitter, rule 2) | in FIFO mode the THRE interrupt is not raised earlier than one character time minus the last stop bit time after the transmit FIFO emptied, unless two bytes were in the FIFO at once or it is the first one after FCR0 changed (observed against `Mirror16550`, tolerance `tol`) |
| UART-S5 | ThreLate | TL16C550D FIFO interrupt mode operation (transmitter, rule 1), tolerance defined here | the THRE interrupt that is due is raised within the tolerance of its due time |
| UART-S6 | IntrIdentification | TL16C550D Table 5 (interrupt control), FIFO interrupt mode operation | INTRPT and the IIR report the highest-priority enabled pending condition (line status, received data available at the trigger level, character time-out, THRE, modem status), within the tolerance |
| UART-S7 | StatusRegisters | TL16C550D LSR and MSR descriptions | LSR (DR OE PE FE BI THRE TEMT, FIFO error) and MSR (levels, delta bits, trailing-edge RI) report what the 16550 model reports for the same bus operations and serial input |

## JTAG

JTAG timing / TAP checker (`periph::jtag::Rule`). IEEE 1149.1 is not public: the source of each rule is the TI primer SSYA002C or `defined here`.

| ID | Name | Source | Rule |
|----|------|--------|------|
| JTAG-T1 | TmsSetup | defined here (TI primer p. 3-5: TMS sampled on the rising TCK edge) | TMS is stable at least tSU before the rising TCK edge |
| JTAG-T2 | TmsHold | defined here (TI primer p. 3-5) | TMS does not change within tH after the rising TCK edge |
| JTAG-T3 | TdiSetup | defined here (TI primer p. 3-5: TDI sampled on the rising TCK edge) | TDI is stable at least tSU before the rising TCK edge |
| JTAG-T4 | TdiHold | defined here (TI primer p. 3-5) | TDI does not change within tH after the rising TCK edge |
| JTAG-T5 | TdoDelay | defined here (TI primer p. 3-5: TDO changes on the falling TCK edge) | TDO (and its enable) change within tCO max after the falling TCK edge |
| JTAG-T6 | TdoOnTckHigh | TI primer p. 3-5, p. 3-9: TDO changes on the falling edge | TDO and its enable do not change while TCK is HIGH |
| JTAG-T7 | TckHigh | defined here | TCK stays HIGH at least tCH |
| JTAG-T8 | TckLow | defined here | TCK stays LOW at least tCL |
| JTAG-S1 | TdoEnable | defined here (widely documented: TDO is driven only in Shift-DR and Shift-IR) | TDO is driven exactly while the TAP is in Shift-DR or Shift-IR |
| JTAG-S2 | IrCapture01 | TI primer p. 3-9: the two least significant IR bits capture 01 | the first two bits shifted out after Capture-IR are 1 then 0 |
| JTAG-S3 | BypassDelay | TI primer p. 3-11, 3-12: BYPASS (all ones) selects a one-bit register capturing 0 | with BYPASS loaded in every device TDO is 0 for the first N clocks of a DR scan and then TDI delayed by N clocks |
