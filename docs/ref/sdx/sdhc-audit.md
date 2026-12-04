<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SD Host Controller audit

Generated from `sdx::rev::SDHC_AUDIT` (`SDX_WRITE_CATALOGUE=1`): the SD Host Controller Simplified Specification **3.00** (the newest that could be read) against the model. The 4.20 PDF of the task is a 0-byte file: ADMA3 and the Version 4 features are blocked.

| Feature | Source | Status |
|---------|--------|--------|
| Register map (offsets 000h .. 0FEh), capabilities, version | SDHC 3.00 2.1.1, Table 2-1, 2.2.25, 2.2.34 | applied: SDX-H5, SDX-H6 |
| Command flow: Argument 1, Transfer Mode, Command, response registers, Present State inhibits | SDHC 3.00 2.2.4 - 2.2.9, 3.7 | applied: SDX-H1, SDX-H8 |
| Clock control: Internal Clock Enable / Stable, SD Clock Enable | SDHC 3.00 2.2.14, 1.12 | applied: SDX-H7 |
| Software reset | SDHC 3.00 2.2.16 | applied: SDX-H6 |
| Interrupt status, status enable, signal enable (RW1C) | SDHC 3.00 2.2.17 - 2.2.22 | applied: SDX-H5 |
| PIO data transfer through the Buffer Data Port (reads), SDMA (system address) | SDHC 3.00 2.2.8, 1.13 / 3.7 | n/a: modelled and exercised by the driver (scoreboard of the data); no rule beyond the register rules above |
| ADMA2: descriptor table (Valid / End / Int / Act, Nop / Tran / Link), length field, alignment, ADMA Error | SDHC 3.00 1.13 | applied: SDX-H2, SDX-H3, SDX-H4 |
| Auto CMD12; Auto CMD23, Auto CMD Error Status | SDHC 3.00 1.11, 2.2.23 | n/a: Auto CMD12 is modelled (Transfer Complete after its response); Auto CMD23 and the Auto CMD Error Status register are not |
| ADMA3 (integrated descriptor), 64-bit addressing of Version 4 mode, Host Version 4 Enable, SDMA changes of 4.00 | SDHC 4.00 - 4.20 | n/a: BLOCKED: defined only in the 4.x specifications; the 4.20 PDF is a 0-byte file and the archive set ends at 3.00; nothing is invented |
| UHS-I: Host Control 2, tuning, preset values, driver strength, 1.8 V signalling | SDHC 3.00 2.2.24, 2.2.31, 3.6 | n/a: bus speed and signalling selection; the registers read 0 in the model |
| Shared bus, slot interrupt status, wakeup, card detect / write protect, bus power, block gap, test registers | SDHC 3.00 2.2.11 - 2.2.13, 2.2.32, 2.2.33 | n/a: platform features without SD-bus protocol content (single slot, no card detect line in the model) |
| Open RTL host controllers | - | n/a: a candidate (nbdd0121/sdhci, SystemVerilog, Apache-2.0, PIO SDHCI register set over a BRAM style interface) was found and pinned; it is not run in this session (docs/ref/sdx/README.md) |
