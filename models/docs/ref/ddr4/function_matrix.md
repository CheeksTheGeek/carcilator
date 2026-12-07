<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->

# DDR4 function matrix

Source: JESD79-4C §13.8 Tables 176 and 177 (printed p.254). Transcribed from the page image (the text extraction loses column alignment). V = supported, "-" = not supported (blank in the spec). The NOTE column is empty for every row in both tables.

## Table 176 - Function matrix by organization (p.254)

| Function | x4 | x8 | x16 |
|---|---|---|---|
| Write Leveling | V | V | V |
| Temperature controlled Refresh | V | V | V |
| Low Power Auto Self Refresh | V | V | V |
| Fine Granularity Refresh | V | V | V |
| Multi Purpose Register | V | V | V |
| Data Mask | - | V | V |
| Data Bus Inversion | - | V | V |
| TDQS | - | V | - |
| ZQ calibration | V | V | V |
| DQ Vref Training | V | V | V |
| Per DRAM Addressability | V | V | V |
| Mode Register Readout | V | V | V |
| CAL (command address latency) | V | V | V |
| WRITE CRC | V | V | V |
| CA Parity | V | V | V |
| Control Gear Down Mode | V | V | V |
| Programmable Preamble | V | V | V |
| Maximum Power Down Mode | V | V | - |
| Boundary Scan Mode | - | - | V |
| Additive Latency | V | V | - |
| 3DS | V | V | - |

Rows: 21. (The ZQ calibration row label carries a stray dash in the printed table.) Boundary Scan Mode is shown only for x16 here, consistent with the TEN pin being required on x16 and optional on x4/x8 of 8 Gb and above (§2.7 Table 3 TEN row, and Table 1 note 7).

## Table 177 - Function matrix by speed (p.254)

Columns: DLL-off mode (equal or slower than 250 Mbps); DLL-on mode at 1600/1866/2133 Mbps; at 2400 Mbps; at 2666/3200 Mbps.

| Function | DLL off, <= 250 Mbps | DLL on 1600/1866/2133 | DLL on 2400 | DLL on 2666/3200 |
|---|---|---|---|---|
| Write Leveling | V | V | V | V |
| Temperature controlled Refresh | V | V | V | V |
| Low Power Auto Self Refresh | V | V | V | V |
| Fine Granularity Refresh | V | V | V | V |
| Multi Purpose Register | V | V | V | V |
| Data Mask | V | V | V | V |
| Data Bus Inversion | V | V | V | V |
| TDQS | - | V | V | V |
| ZQ calibration | V | V | V | V |
| DQ Vref Training | V | V | V | V |
| Per DRAM Addressability | - | V | V | V |
| Mode Register Readout | V | V | V | V |
| CAL | - | V | V | V |
| WRITE CRC | - | V | V | V |
| CA Parity | - | V | V | V |
| Control Gear Down Mode | - | - | - | V |
| Programmable Preamble (= 2tCK) | - | - | V | V |
| Maximum Power Down Mode | - | V | V | V |
| Boundary Scan Mode | V | V | V | V |
| 3DS | V | V | V | - |

Rows: 20 (20 functions; Additive Latency is not listed in Table 177).

Observations as printed: Control Gear Down Mode is shown supported only at 2666/3200; the 2tCK programmable preamble from 2400 up; 3DS is listed for DLL-off through 2400 and not at 2666/3200. Table 177 does not distinguish density or width.

## UNRESOLVED

- None. No density-by-feature matrix exists in §13.8; only the by-organization and by-speed tables above.
