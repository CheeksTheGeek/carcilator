<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209B for internal use; the specification itself is not reproduced. -->

# LPDDR1 pins, addressing and organisations (JESD209B §2)

Machine-readable addressing: `geometry.toml`. Citations use the printed page.

## Pins (§2.2 Table 3, p.6-7; Figures 1-2, p.4-5)
| symbol | dir | function |
|---|---|---|
| CK, CK# | in | differential clock; address/control sampled on the crossing of CK rising and CK# falling ("the positive edge"); data referenced to both crossings |
| CKE | in | clock enable; synchronous for everything except self refresh exit (asynchronous); low = precharge/active power-down, self refresh, deep power-down |
| CS# | in | chip select; high masks every command |
| RAS#, CAS#, WE# | in | command inputs |
| BA0, BA1 | in | bank address (ACTIVE, READ, WRITE, PRECHARGE) and register select for MRS (§4 Table 5 note 10) |
| A[n:0] | in | row address with ACTIVE; column address and auto-precharge (A10) with READ/WRITE; op-code with MRS |
| DQ | i/o | x16: DQ0-DQ15, x32: DQ0-DQ31 |
| DQS | i/o | x16: LDQS (DQ0-7), UDQS (DQ8-15); x32: DQS0-DQS3 (byte lanes). Single ended. Output with read data (edge aligned), input with write data (centered) |
| DM | in | write data mask, one per byte lane (x16: LDM, UDM; x32: DM0-DM3), sampled on both DQS edges; the pin loading matches DQ/DQS |
| TPD | in | optional test power-down pad; high asynchronously puts the die into deep power-down (§5.13). Not modelled (a test pad; gap) |
| TQ | out | optional temperature output, high at 85 degC or above (§3.2.4); valid tTQ after the first MRS; no high-impedance state |
| VDD, VDDQ, VSS, VSSQ | supply | 1.8 V +- 0.1 V nominal (§2.1, Table 12); 1.2 V I/O variant: VDDQ 1.14-1.30 V (JESD209A-1 Table 1) |
Packages (§2.2.1): 60-ball x16 and 90-ball x32 BGA; single die has one CS# and one CKE (the ball pairs CKE1/CS1 are NC or dual-die). Ballouts are in Figures 1-2 and not modelled beyond the pin list.

## Organisations (§2 p.2, §2.2 Table 2 p.3)
Densities 64 Mb to 2 Gb in x16 and x32, four banks. See `geometry.toml` for rows, columns and tREFI of each (1 Gb x32 has two variants; the 2 Gb x16 uses A11 as the top column bit).
Burst lengths 2, 4, 8 and optionally 16, sequential or interleaved (§2.1, §3.2.1.1); CAS latency 3, optionally 2 and 4.

## Speed grades (§2.3 p.9; Table 14)
LPDDR200 (100 MHz), LPDDR266 (133 MHz), LPDDR333 (166 MHz), LPDDR370 (185 MHz), LPDDR400 (200 MHz); the transfer rate is twice the clock. Per-grade values: `timing.toml`, `speed_bins.toml`.
