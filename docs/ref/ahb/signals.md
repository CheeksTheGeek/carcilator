<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AHB signals

All signals are prefixed `H`; `HRESETn` is the only active-LOW signal ([C 2.1]). Widths that vary are properties; width 0 = absent
([C 2]). "AHB-Lite" = the base set; "AHB5" = base plus the optional properties.

## Manager signals ([C Table 2-2])

| Signal | Width | Meaning | Source |
|--------|-------|---------|--------|
| HADDR | `ADDR_WIDTH` (recommended 10..64; fixed 32 in Issues A, B) | byte address | C 2.2 |
| HBURST | 3 (`HBURST_WIDTH` 0 or 3) | burst type, Table 3-4 | C 2.2, 3.6 |
| HMASTLOCK | 1 | the transfer is part of a locked sequence; same timing as the address phase | C 2.2, 3.3 |
| HPROT | 0, 4 or 7 (7 with `Extended_Memory_Types`) | protection / memory type | C 2.2, 3.8, 3.9 |
| HSIZE | 3 | transfer size, Table 3-2 | C 2.2, 3.4 |
| HNONSEC | 1, `Secure_Transfers` | HIGH = Non-secure, LOW = Secure; address-phase signal, constant through a burst | C 2.2, 3.10 |
| HEXCL | 1, `Exclusive_Transfers` | the transfer is part of an exclusive access sequence | C 2.2, 10.3 |
| HMASTER | `HMASTER_WIDTH` (recommended 0..8), `Exclusive_Transfers` | Manager identifier (Manager with several exclusive-capable threads; the interconnect makes it unique) | C 2.2, 10.3 |
| HTRANS | 2 | IDLE 0b00, BUSY 0b01, NONSEQ 0b10, SEQ 0b11 | C 2.2, Table 3-1 |
| HWDATA | `DATA_WIDTH` (8..1024; <32 or >256 not recommended) | write data | C 2.2, 6.1.1 |
| HWSTRB | `DATA_WIDTH/8`, `Write_Strobes` | write strobes; data-phase signal with the validity of HWDATA; `HWSTRB[n]` covers `HWDATA[8n+7:8n]` | C 2.2, 3.5 |
| HWRITE | 1 | HIGH write; constant through a burst | C 2.2 |
| HAUSER / HWUSER | `USER_REQ_WIDTH` / `USER_DATA_WIDTH` | user attributes (address phase / write data phase) | C 11.1 |

## Subordinate signals ([C Table 2-3])

| Signal | Width | Meaning | Source |
|--------|-------|---------|--------|
| HRDATA | `DATA_WIDTH` | read data | C 2.3 |
| HREADYOUT | 1 | HIGH: the transfer has finished on the bus; LOW extends it | C 2.3 |
| HRESP | 1 | LOW OKAY, HIGH ERROR | C 2.3, 5.1 |
| HEXOKAY | 1, `Exclusive_Transfers` | exclusive transfer succeeded | C 2.3, 10.3.1 |
| HRUSER / HBUSER | `USER_DATA_WIDTH` / `USER_RESP_WIDTH` | user read data / response attributes | C 11.1 |

## Decoder and multiplexor ([C 2.4, 2.5])

`HSELx` (one per Subordinate; asserted in the same cycle as the address and control for any non-IDLE transfer; may be asserted or
deasserted for IDLE). The multiplexor drives the Manager's `HRDATA`, `HREADY`, `HRESP`, `HEXOKAY`; `HREADY` is also fed to every
Subordinate. Control of the multiplexor is retimed to the data phase ([C 2.4 note]).

## Properties of AHB5 ([C 1.2, 3.9, 3.10, 6.2, 7.1.1, 9.2, 10.1])

`Extended_Memory_Types`, `Secure_Transfers`, `Exclusive_Transfers`, `Write_Strobes` (Issue C), `Endian` (BE8 / BE32), `Stable_Between_Clock`,
`Multi_Copy_Atomicity`, `Check_Type`. Interoperability of `Write_Strobes`: Manager without / Subordinate with: tie `HWSTRB` HIGH on the
Subordinate; Manager with / Subordinate without: compatible only if the Manager issues no sparse writes ([C Table 3-3]).

## Signal validity ([C 8.2])

* Always valid: HTRANS, HADDR, HSEL, HMASTLOCK, HREADY, HREADYOUT, HRESP.
* Valid when HTRANS is not IDLE: HBURST, HPROT, HSIZE, HNONSEC, HEXCL, HMASTER, HWRITE, HAUSER.
* Valid during the data phase of a write: HWDATA, HWSTRB, HWUSER.
* Valid in the data phase of a write when HREADY is HIGH and HRESP LOW: HEXOKAY, HBUSER. Of a read, same condition: HRDATA, HEXOKAY, HRUSER, HBUSER.
* Signals that need not be valid may take any value (0 or X recommended); invalid byte lanes recommended 0 ([C 8.1]).

## Signal matrix and defaults ([C Appendix A, Table A-2])

Mandatory on both Manager and Subordinate: HCLK, HRESET(n), HADDR, HSIZE, HTRANS, HWDATA, HWRITE, HRDATA, HREADY, HRESP. Optional with the default to use for
an undriven input: HBURST (default 0x1 = INCR), HMASTLOCK (0), HPROT (0x03). Conditional on a property: HNONSEC (`Secure_Transfers`, default 0), HEXCL / HMASTER (0) /
HEXOKAY (`Exclusive_Transfers`), HWSTRB (`Write_Strobes`, default all ones). HREADYOUT and HSELx exist only on the Subordinate side. User signals are optional
conditional on their width properties. Parity check signals (Table A-3) are conditional on `Check_Type`: not modelled.
