<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SD Host Controller audit

Generated from `sdx::rev::SDHC_AUDIT` (`SDX_WRITE_CATALOGUE=1`): the SD Host Controller Simplified Specification **3.00** (archive) and **4.00 / 4.10 / 4.20** (the 4.20 PDF, read in round 3) against the model; the version that introduced each rule is the `HC since` column of `rules.md`.

| Feature | Source | Status |
|---------|--------|--------|
| Register map (offsets 000h .. 0FEh), capabilities, version | SDHC 3.00 2.1.1, Table 2-1, 2.2.25, 2.2.34 | applied: SDX-H5, SDX-H6 |
| Command flow: Argument 1, Transfer Mode, Command, response registers, Present State inhibits | SDHC 3.00 2.2.4 - 2.2.9, 3.7 | applied: SDX-H1, SDX-H8 |
| Clock control: Internal Clock Enable / Stable, SD Clock Enable | SDHC 3.00 2.2.14, 1.12 | applied: SDX-H7 |
| Software reset | SDHC 3.00 2.2.16 | applied: SDX-H6 |
| Interrupt status, status enable, signal enable (RW1C) | SDHC 3.00 2.2.17 - 2.2.22 | applied: SDX-H5 |
| PIO data transfer through the Buffer Data Port: writes (Buffer Write Enable / Ready, block fill, excess ignored) | SDHC 3.00 1.7.1, 2.2.8, 2.2.9 bit 10, 3.7.2.1 | applied: SDX-H9, SDX-H10, SDX-H11 |
| PIO reads through the Buffer Data Port, SDMA (system address) | SDHC 3.00 2.2.8, 1.13 / 3.7 | n/a: modelled and exercised by the driver (scoreboard of the data); no rule beyond the register rules above |
| ADMA2: descriptor table (Valid / End / Int / Act, Nop / Tran / Link), length field, alignment, ADMA Error | SDHC 3.00 1.13 | applied: SDX-H2, SDX-H3, SDX-H4 |
| Auto CMD23 (Auto CMD Enable 10b), Argument 2, response in REP[127:96], Auto CMD Error Status | SDHC 3.00 1.15, 2.2.1, 2.2.5, 2.2.7, 2.2.9, 2.2.17 / 2.2.18, 2.2.23 | applied: SDX-H12, SDX-H13, SDX-H14, SDX-H15, SDX-H16, SDX-H17, SDX-H18 |
| Auto CMD12 (Auto CMD Enable 01b) | SDHC 3.00 1.11, 2.2.5, 2.2.7 | n/a: modelled (Transfer Complete after its response, response in REP[127:96], Auto CMD Error Status bits of its response error); the register placement is SDX-H16, no further rule |
| Host Control 2: Host Version 4 Enable, 64-bit Addressing, CMD23 Enable, ADMA2 Length Mode; Capabilities 64-bit System Address Support for V3 / V4; DMA Select in Version 4 mode | SDHC 4.20 2.2.11, 2.2.25, 2.2.26, Table 2-35 | applied: SDX-H19, SDX-H20, SDX-H21 |
| 32-bit Block Count (offset 000h) and the 16-bit / 32-bit selection; Auto CMD12 with the 32-bit count | SDHC 4.20 1.15, 2.2.1, 2.2.3, 2.2.5 | applied: SDX-H30, SDX-H34 |
| SDMA in Version 4 mode: the 64-bit ADMA System Address register | SDHC 4.20 2.2.1 (2), 2.2.31 (1), Table 2-35 | applied: SDX-H29 |
| ADMA2 in Version 4 mode: 128-bit descriptor lines (64-bit addressing), 64-bit lines (32-bit addressing), 16-bit and 26-bit data length | SDHC 4.20 1.13.2, 1.13.3.1 Figure 1-11, Tables 1-11 .. 1-13 | applied: SDX-H31, SDX-H32 |
| Auto CMD Auto Select (Auto CMD Enable 11b) and CMD23 Enable | SDHC 4.20 2.2.5 Auto CMD Enable (3), 2.2.25 bit 11 | applied: SDX-H33 |
| ADMA3: Integrated Descriptor, Command Descriptor (SD mode), the ST3 state machine, the trigger, Transfer Complete, CDEnd (4.20), the descriptor programming requirements | SDHC 4.20 1.13.4, 2.2.33, 2.2.30 | applied: SDX-H22, SDX-H23, SDX-H24, SDX-H25, SDX-H26, SDX-H27, SDX-H28, SDX-H35, SDX-H36, SDX-H37, SDX-H38, SDX-H39, SDX-H40 |
| Response error check (Response Interrupt Disable, Response Error Check Enable, R1 / R5, Response Error D11) | SDHC 4.20 2.2.5 bits 8 / 7 / 6, 2.2.19 D11, 1.13.4.4, 1.17.3 | applied: SDX-H41, SDX-H42 |
| Command Inhibit (CMD) held while a response error is indicated; Software Reset For CMD Line; Sub Command Flag / Sub Command Status; Command Not Issued By Error | SDHC 4.20 1.17.1, 1.17.2, 2.2.6 bit 2, 2.2.9 D28 / D27, 2.2.17 bit 1 | applied: SDX-H43, SDX-H44 |
| Host Controller Version register: 03h / 04h / 05h for 4.00 / 4.10 / 4.20 | SDHC 4.20 2.3.16, Table 2-63 | n/a: modelled (the model is configured as a 3.00, 4.00, 4.10 or 4.20 controller) and read by the driver program, which compares it with the version it was told: a scoreboard check, no rule |
| Command issuing during data transfer: any command without the DAT line (CMD52) while data moves, from 4.20 | SDHC 4.20 2.2.6, 1.17.4, Table 1-17 | n/a: not modelled: the host engine carries one SD transaction at a time (a command during a data transfer would need two concurrent transactions); the Sub Command Flag / Status and the hold of Command Inhibit (CMD) that make it usable are modelled (SDX-H43, SDX-H44) |
| UHS-II Command Descriptor (Act = 011b), UHS-II registers 080h .. 0FFh and 100h .. 1FFh, UHS-II ADMA3 | SDHC 4.20 1.13.4.2 (2), 2.3, 2.4, 3.13 | n/a: the UHS-II link of this crate is the symbol level model of sdx::uhs2 (no SD Host Controller register interface above it); a Command Descriptor of UHS-II type stops the model's ADMA3 with an ADMA Error |
| Version 4.10 additions without bus protocol content: PLL Enable, Host Regulator Voltage Stable, FX Event, preset value for UHS-II, Embedded Control register | SDHC 4.20 2.2.15 bit 3, 2.2.9 D25, 2.2.18 D13, 2.2.32, 2.4.4 | n/a: clock generator / regulator / platform registers: the model's clock control is the Internal Clock Stable follow of 20 us (SDX-H7) and no regulator exists |
| UHS-I: Host Control 2, tuning, preset values, driver strength, 1.8 V signalling | SDHC 3.00 2.2.24, 2.2.31, 3.6 | n/a: bus speed and signalling selection; the registers read 0 in the model |
| Shared bus, slot interrupt status, wakeup, card detect / write protect, bus power, block gap, test registers | SDHC 3.00 2.2.11 - 2.2.13, 2.2.32, 2.2.33 | n/a: platform features without SD-bus protocol content (single slot, no card detect line in the model) |
| Open RTL host controllers | - | n/a: nbdd0121/sdhci (SystemVerilog, Apache-2.0, pinned) is run unmodified against the sdx card model by tools/oss/sdhci_nbdd.sh; findings in docs/ref/oss-sdhci-nbdd.md |
