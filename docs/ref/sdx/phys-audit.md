<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Physical Layer revision audit

Generated from `sdx::rev::AUDIT` (`SDX_WRITE_CATALOGUE=1`). The feature list is the revision history and table of contents of the 9.10 text; the revisions are those of the archive set (1.01 .. 9.00) plus 9.10.
Status: **applied** = checked by the listed sdx rules; **base** = already in `periph::sd`; **n/a** = not a digital rule of the bus protocol (reason given).

| Introduced | Feature | Source | Status |
|------------|---------|--------|--------|
| 2.00 | SDHC: CMD8 / R7, HCS / CCS, 512-byte block addressing | PD revision history (2.00), 4.3.13, 4.3.14 | base: periph::sd::Core with CardCfg::sdhc (defined here, docs/ref/sd/README.md) |
| 2.00 | Speed Class 2 / 4 / 6, Class 10: measurement procedure (AU, RU, write performance) | PD 4.13.1 | n/a: a throughput measurement, not a rule of the bus protocol; the SD Status fields it reports are SDX-V3 |
| 3.01 | SDXC: CSD version 2.0 up to 2 TB, exFAT | PD revision history (3.01), 5.3.3 | base: periph::sd::regs::Csd::high_capacity; the CSD of a card read by CMD9 is checked by SDX-U12 for SDUC |
| 3.01 | UHS-I: 1.8 V signalling (CMD11), SDR12 .. SDR104 / DDR50, tuning (CMD19), current limit | PD 3.9, 4.2.4 | n/a: electrical signalling levels and sampling-point tuning; the tuning block is 64 bytes of a fixed pattern with no protocol rule beyond the data framing |
| 4.10 | Function Extension: extension register space, CMD48 / CMD49 (single block) | PD 5.7.1, 5.7.2.1, 5.7.2.2 | applied: SDX-E1, SDX-E2, SDX-E3, SDX-E4, SDX-E5, SDX-E6 |
| 4.10 | Function Extension: CMD58 / CMD59 (multi block), data port | PD 5.7.2.4, 5.7.2.5 | applied: SDX-E2 |
| 4.10 | UHS-II interface | PD 3.10, UHS-II Addendum 1.02 | applied: SDX-L1, SDX-L2, SDX-L3, SDX-L4, SDX-L5, SDX-L6, SDX-L7, SDX-L8, SDX-L9, SDX-L10, SDX-L11, SDX-L12, SDX-L13 |
| 4.10 | UHS Speed Grade 3, Power Limit (XPC) | PD 4.13.3, 3.5 | n/a: a measurement procedure and a current limit (analog) |
| 5.10 | Video Speed Class: CMD20 sub-commands, busy limits | PD 4.13.4.7 | applied: SDX-V1, SDX-V2 |
| 5.10 | SD Status (ACMD13): DAT_BUS_WIDTH, SPEED_CLASS | PD 4.10.2 | applied: SDX-V3 |
| 6.00 | Cache and Self-Maintenance (performance enhancement function) | PD 4.17, 4.18, 5.8.2, Table 5-30 | applied: SDX-P1, SDX-P2 |
| 6.00 | Command Queue: CMD43 .. CMD47, Task Status, queue modes | PD 4.19 | applied: SDX-Q1, SDX-Q2, SDX-Q3, SDX-Q4, SDX-Q5, SDX-Q6, SDX-Q7, SDX-Q8, SDX-Q9, SDX-Q10, SDX-Q11 |
| 6.00 | Discard / FULE (CMD38 arguments), Card Ownership Protection, Application Performance Class | PD 4.12, 4.3.7.6, 4.16 | n/a: performance classes are measurements; COP and Discard change the content of existing commands (CMD42, CMD38) that periph::sd leaves 'not implemented' |
| 7.10 | SD Express (PCIe / NVMe): CMD8 PCIe bits, interface detection, PCIe training sideband (PERST#, CLKREQ#, REFCLK) | PD 3.7, 4.3.13, Table 3-13, Figure 3-25 | applied: SDX-X1, SDX-X2, SDX-X3, SDX-X4, SDX-X5, SDX-X6 |
| 7.10 | SD Express: the PCIe link itself (TLPs, NVMe) | PD 3.7, 8.3 | n/a: the PCIe / NVMe protocols are not part of the SD specification (see crates/pcie*) |
| 7.10 | SDUC: ACMD41 HO2T / CO2T mutual recognition | PD 4.20.2 | applied: SDX-U1, SDX-U2, SDX-U3 |
| 7.10 | SDUC: CSD version 3.0, 28-bit C_SIZE | PD 4.20.1, 5.3.4 | applied: SDX-U12 |
| 7.10 | SDUC: CMD22 address extension, 38-bit addressing, CMD20 Set Free AU | PD 4.20.3, 4.20.5 | applied: SDX-U4, SDX-U5, SDX-U6, SDX-U7, SDX-U8, SDX-U13 |
| 7.10 | SDUC: ACMD22 64-bit count, no ACMD23, CMD12 in tran | PD 4.20.4, 4.20.6 | applied: SDX-U9, SDX-U10, SDX-U11 |
| 7.10 | SDUC: SD Status SUS_ADDR extension, CMD44 upper address bits | PD 4.20.5.5, 4.19.5 | applied: SDX-U6 |
| 7.10 | CPRM security optional | PD revision history (7.10) | n/a: security applications are a separate specification (Part 3) |
| 8.00 | Full-size SD Express interfaces (PCIe 4.0 x1, x2, PCIe 3.1 x2) | PD revision history (8.00), 3.7 | n/a: PCIe link configuration, outside the SD pins; the SD-side sideband is SDX-X3 .. SDX-X6 |
| 9.00 | Extension commands on a locked card (rule of the Security and Boot function) | PD 4.3.7.5.2 | n/a: needs the lock / unlock state machine (CMD42), not modelled by periph::sd |
| 9.00 | Boot partitions, RPMB, TCG, Write Protect Until Power Cycle | PD 4.21, 4.3.9, 5.8.3 | n/a: security and partition functions (ACMD53 / ACMD54 RPMB, TCG storage) are separate specifications |
| 9.10 | SD Express Speed Class | PD revision history (9.10), 4.13.5 | n/a: a measurement over the PCIe interface |
