<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AXI4-Lite and AXI5-Lite

## AXI4-Lite [H B1]

* Signals: `AWADDR`, `AWPROT`, `WDATA`, `WSTRB`, `BRESP`, `ARADDR`, `ARPROT`, `RDATA`, `RRESP` plus the five VALID/READY pairs
  and `ACLK`/`ARESETn` [H Table B1-1].
* Burst length is 1 (`AxLEN`=0); all accesses are the full data width (`AxSIZE` = bus width); data width is **32 or 64 bits**;
  accesses are Non-modifiable, Non-bufferable (`AxCACHE`=0); `AxLOCK`=0 (no exclusive access); `WLAST`/`RLAST` are defined
  to be 1 (absent); no EXOKAY response [H B1.1, B1.1.1, B1.1.2].
* No IDs: all transactions in order with one fixed ID value [H B1.1.4]. A Lite Subordinate used on a full AXI interface
  reflects `AWID`/`ARID` [H B1.2.1, B1.2.2].
* Write strobes are supported: a Subordinate may use them, ignore them (treat as full width) or error on unsupported
  combinations; a memory Subordinate must support them fully. A write with all strobes LOW is legal [H B1.1.3].
* Multiple outstanding transactions allowed; a Subordinate may restrict via handshakes [H B1.1.4].
* Conversion from full AXI: split bursts to length 1 (INCR/WRAP: aligned subsequent addresses, FIXED: same address), combine
  responses (sticky error, first error wins), strobes and IDs unchanged, `AxCACHE` dropped, `RLAST` regarded as 1, any
  exclusive write must fail [H B1.3.1].

## AXI5-Lite [H C2; L B2.1.5]

Subset of AXI5 with burst length 1, any data width up to 1024 bits, size up to the bus width, Device Non-bufferable, IDs
mandatory, responses may be reordered across IDs, no exclusive accesses, strobes mandatory [H C2.1, C2.2 Table C2-1]. This repo
models it as `Proto::Axi5Lite` (Lite rules with any width and IDs, in-order or reordered responses).

The Lite checker rules (`LT-*`) are listed in [rules.md](rules.md).
