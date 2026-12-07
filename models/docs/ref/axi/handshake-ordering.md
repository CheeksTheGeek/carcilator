<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Handshake, dependencies, IDs, ordering, responses, sideband

## Clock and reset

* One clock `ACLK`; inputs sampled on its rising edge; outputs change only after it. No combinatorial path between the
  inputs and outputs of a Manager or Subordinate interface [H A3.1.1, A3.2.1; L A2.1.1].
* `ARESETn`: active LOW, may assert asynchronously, deassertion synchronous to a rising edge [H A3.1.2; L A2.1.2].
* During reset a Manager drives `ARVALID`, `AWVALID`, `WVALID` LOW and a Subordinate drives `RVALID`, `BVALID` LOW; every
  other signal may take any value [H A3.1.2].
* The earliest point a Manager may drive `xVALID` HIGH after reset is a rising edge **after** the edge at which `ARESETn`
  is first sampled HIGH (so `xVALID` is LOW at the first edge that samples `ARESETn` HIGH) [H A3.1.2, Fig A3-1].

## VALID / READY handshake [H A3.2.1, A3.2.2; L A2.3]

* A transfer happens at a rising edge where both VALID and READY are HIGH.
* A source must not wait for READY before asserting VALID. Once VALID is HIGH it stays HIGH until the handshake edge, and
  the information (all payload signals of that channel) is held stable until then.
* A destination may wait for VALID before asserting READY, may assert READY before VALID, and may deassert READY while
  VALID is LOW.
* Defaults: `AWREADY`/`ARREADY` HIGH is recommended; `WREADY` HIGH only if the Subordinate can always take a beat;
  `BREADY`/`RREADY` HIGH only if the Manager can always take the response / data. `RVALID` only in response to a request.
* `WLAST` is HIGH on the final write transfer, `RLAST` on the final read transfer. WDATA/RDATA recommended zero on inactive
  lanes.

## Dependencies between channels [H A3.3, A3.3.1; L A2.3.2]

* Read data follows its address: `RVALID` is asserted only after both `ARVALID` and `ARREADY` (an earlier edge). The
  Subordinate does not wait for `RREADY`.
* Write response follows the last write transfer (`WLAST` accepted). **AXI4 and AXI5** additionally require the Subordinate
  to see `AWVALID`, `AWREADY`, `WVALID`, `WREADY` (and `WLAST`) before `BVALID`; an **AXI3** Subordinate that responds
  before accepting the address is legal AXI3 and not AXI4/5 [H A3.3.2].
* The Subordinate does not wait for `BREADY`. Managers do not wait for `AWREADY`/`WREADY` before `AWVALID`/`WVALID`, and
  must be able to supply all write data of a transaction without dependency on other transactions, and accept all read data
  of a transaction [H A3.3].
* AXI5 atomics: `RVALID` for an atomic waits for `AWVALID`+`AWREADY`; the Manager does not wait for `RVALID` before `WVALID`
  [H E1.1.9].
* Write data may precede, accompany or follow its write address; no other relationship is defined [H A3.3].

## IDs and ordering

* Transactions with the same ID stay ordered; different IDs have no ordering restriction (reads complete in any order
  across IDs, writes responses likewise) [H A5.1, A6.5.3, A6.6; E A5.3; L A5.1, A5.5, A5.6].
* Subordinates reflect `AWID` on `BID` and `ARID` on `RID` [H A5.1, A5.2.1; L A5.5, A5.6].
* Read data of one ID is returned in request order. Read data with different IDs may be interleaved beat by beat; AXI5
  property `Read_Interleaving_Disabled` = True promises the Subordinate does not (and a Manager does not support
  interleaved data) [H A5.2.1, E1.12; L A5.6.1].
* **Write data order:** a Manager issues write data in the order it issues the addresses [H A5.2.2; L A5.5]. In **AXI3**
  a Subordinate may support write data interleaving (depth > 1) where data of different `WID` interleave; the first data
  item of each transaction still arrives in address order, data of the same `AWID` is not interleaved, and a Subordinate with
  interleaving must keep accepting data [E A5.3.3]. AXI4 and later removed `WID` and interleaving [H A5.2.2].
* No ordering between reads and writes even with equal IDs; a Manager that needs it waits for the last read data / the write
  response [E A5.3.4; H A6.3].
* Interconnects append Manager bits to IDs and strip them on responses [H A5.2.3].
* Memory ordering model (Device / Normal, Peripheral regions, observation / completion), multi-copy atomicity, early
  responses: [H A6]; these are system guarantees not visible on one interface (see `NC-*` in [rules.md](rules.md)).
* Subordinate ordering of memory writes/reads, interconnect ordering requirements: [H A6.6.1, A6.6.2].

## Responses [H A3.4.5, Table A3-5; L A3.3]

| Code | Name | Meaning |
|------|------|---------|
| 00 | OKAY | normal success; also failed exclusive; also exclusive to a Subordinate without exclusive support |
| 01 | EXOKAY | exclusive access success; only legal as response to an exclusive read or write |
| 10 | SLVERR | access reached the Subordinate, which reports an error |
| 11 | DECERR | interconnect cannot decode a Subordinate |

* One `BRESP` for the whole write burst; `RRESP` per read beat, so a read burst may mix OKAY/SLVERR/DECERR beats.
* All data transfers are still performed on error: an N-beat read returns N beats each with the error response [H A3.4.5].
* AXI4-Lite and AXI5-Lite have no EXOKAY [H B1.1.1; C2.7].

## QoS, region, user

* `AxQOS` 4 bits, default 0b0000 = no QoS scheme, higher = higher priority recommended; AXI ordering takes precedence
  over QoS ordering [H A8.1; L A4.8].
* `AxREGION` 4 bits identifies up to 16 regions; it must be constant within any 4 KB address space; downstream of an
  address decode only; a Subordinate must behave correctly for any value [H A8.2.1].
* User signals: optional, undefined function; presence and width by `USER_REQ_WIDTH`, `USER_DATA_WIDTH`, `USER_RESP_WIDTH`;
  same validity as the channel's other signals; recommended identical response bits on every beat [H A8.3].
* Memory attributes: `AxCACHE` encodings of AXI3 and AXI4 [H A4.2-A4.4]; AXI3 forbids RA/WA without C; AXI4 legal values
  {0,1,2,3,6,7,A,B,E,F}, others reserved [H Table A4-5]. Non-modifiable transactions cannot be split/merged except
  INCR > 16 beats [H A4.3.1].
