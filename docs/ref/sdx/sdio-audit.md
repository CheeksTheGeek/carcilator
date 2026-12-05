<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SDIO 3.00 audit

Generated from `sdx::rev::SDIO_AUDIT` (`SDX_WRITE_CATALOGUE=1`): the table of contents of the SDIO Simplified Specification 3.00 against the models. Revisions: `SdioRev` (1.00, 1.10, 2.00, 3.00); `SDX-S4` is the only rule introduced after 1.00 (TPLFE_ENABLE_TIMEOUT_VAL, 1.10).

| Section | Source | Status |
|---------|--------|--------|
| CMD5 / R4 initialisation, CMD3 / CMD7 | SDIO 3.1 - 3.3 | applied: SDX-S12, SDX-S13 |
| Combo card: memory commands next to I/O commands, modified R6, SDIO reset (CMD0 / RES) | SDIO 3.4, 4.2, 4.3, 4.4 | n/a: the memory side of a combo card is the Physical Layer card (periph::sd, sdx::phys); the two are not combined in one model; the RES reset is SDX-S3 |
| Bus width, block sizes, data transfer abort | SDIO 4.5, 4.8, 4.9 | applied: SDX-S15, SDX-S20 |
| CMD52 (R5), CMD53 byte / block mode, fixed / incrementing address | SDIO 5.1 - 5.3 | applied: SDX-S9, SDX-S10, SDX-S11, SDX-S14, SDX-S15 |
| Register access time (1 s) | SDIO 6.2 | applied: SDX-S8 |
| Interrupts: enable, level sensitive hold, clear | SDIO 6.3, 8.1.1, 8.1.2, 8.1.7 | applied: SDX-S5, SDX-S6, SDX-S7 |
| Interrupt Period definition, block gap interrupt, terminated transfer interrupt cycle, asynchronous interrupt | SDIO 8.1.3 - 8.1.6, 8.2 | n/a: 'not included in the Simplified Specification': the period is defined here as the clock edges outside a data transfer (README); S4MI = 0 |
| Suspend / resume (bus release request, BS / BR) | SDIO 6.4, 6.9 0Ch, 9 | applied: SDX-S18, SDX-S19 |
| Resume sequence, read wait (DAT2), CMD52 during data transfer details | SDIO 6.5, 9, 10 | n/a: chapters 9 (rest) and 10 are not included in the Simplified Specification; resume and read wait are not modelled |
| CCCR registers | SDIO 6.9, Table 6-1 | applied: SDX-S1, SDX-S2, SDX-S3, SDX-S4 |
| FBR registers, CIS pointers, block size registers | SDIO 6.10 | applied: SDX-S15, SDX-S16 |
| CIS: tuple chain, CISTPL_MANFID / FUNCID / FUNCE | SDIO 6.11, 16 | applied: SDX-S16, SDX-S17 |
| Code Storage Area (CSA) | SDIO 7 | n/a: optional per function; the function register map is defined here without a CSA |
| Power control, high speed mode, UHS-I bus speed select registers | SDIO 11, 12 | n/a: analog power budgets and bus timing; the registers read 0 in the model |
| Form factors, voltages, embedded SDIO | SDIO 13, 14, 17 | n/a: mechanical and electrical |
| SPI mode of an SDIO card: mode selection, modified R1, R4 / R5 in SPI format, tokens, interrupt pin, CRC on | SDIO 2.2.1, 3.3, 4.10, 5.2.2, 8.1.1, Table C-2; PD 7.2, 7.3 | applied: SDX-I1, SDX-I2, SDX-I3, SDX-I4, SDX-I5, SDX-I6, SDX-I7, SDX-I8, SDX-I9, SDX-I10 |
| SPI timing (NCR / NAC in bytes), I/O abort of an SPI write, suspend / resume and read wait in SPI | PD 7.5, SDIO 6.4, 6.5, 6.9 ASx | n/a: PD 7.5 timing diagrams are removed in the Simplified Specification (NCR = 8 bytes defined here); suspend / resume and read wait do not apply to SPI (SDIO 6.4, 6.5); the abort 'does not work for SPI write operations' (6.9) |
| Standard function application specifications: Bluetooth Type-A, Wireless LAN, iSDIO, NFC interface, Extended Security, ASSD extension, SD Extensions API | Parts E2, E7, A1, A5 and the Part 1 addenda | n/a: application layers above the SDIO function interface (and file-system / security APIs); the interface under them is this item |
