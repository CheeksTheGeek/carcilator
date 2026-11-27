<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AXI channel signals

Five channels, each with its own VALID/READY pair [H A3.2.1, Table A3-1; L A2.3]. "M" = Manager drives, "S" = Subordinate
drives. Global: `ACLK` (all signals sampled on its rising edge), `ARESETn` (active LOW) [H A2.1; L A2.1].

| Channel | Signals (source) |
|---------|------------------|
| Write address (AW) | `AWID` M, `AWADDR` M, `AWLEN` M, `AWSIZE` M, `AWBURST` M, `AWLOCK` M, `AWCACHE` M, `AWPROT` M, `AWQOS` M (AXI4+), `AWREGION` M (AXI4+), `AWUSER` M (AXI4+), `AWVALID` M, `AWREADY` S [H A2.2]. AXI5 adds `AWATOP`, `AWIDUNQ` (and the out-of-scope MMU/MPAM/MTE/TRACE/LOOP/NSAID ones) [H Table C1-2; L B1.1.1] |
| Write data (W) | `WID` M (**AXI3 only**), `WDATA` M, `WSTRB` M, `WLAST` M, `WUSER` M (AXI4+), `WVALID` M, `WREADY` S [H A2.3]. AXI5 adds `WPOISON` (out of scope) |
| Write response (B) | `BID` S, `BRESP` S, `BUSER` S (AXI4+), `BVALID` S, `BREADY` M [H A2.4]. AXI5 adds `BIDUNQ` |
| Read address (AR) | `ARID`, `ARADDR`, `ARLEN`, `ARSIZE`, `ARBURST`, `ARLOCK`, `ARCACHE`, `ARPROT`, `ARQOS` (AXI4+), `ARREGION` (AXI4+), `ARUSER` (AXI4+), `ARVALID` M, `ARREADY` S [H A2.5]. AXI5 adds `ARIDUNQ` |
| Read data (R) | `RID` S, `RDATA` S, `RRESP` S, `RLAST` S, `RUSER` S (AXI4+), `RVALID` S, `RREADY` M [H A2.6]. AXI5 adds `RIDUNQ` (and `RPOISON`, out of scope) |

## Widths and encodings

| Signal | AXI3 | AXI4 | AXI5 | Source |
|--------|------|------|------|--------|
| `AxLEN` | 4 bits (burst length = `AxLEN[3:0]+1`, 1-16) | 8 bits (length = `AxLEN+1`; INCR 1-256, other types 1-16) | 8 bits, same as AXI4 | [H A3.4.1] [L A3.1.2] |
| `AxSIZE` | 3 bits, 2^size bytes, 1..128 | same | same (`Size` must not exceed data width) | [H Table A3-2] [L Table A3.2] |
| `AxBURST` | 2 bits: 00 FIXED, 01 INCR, 10 WRAP, 11 reserved | same | same | [H Table A3-3] [L Table A3.9] |
| `AxLOCK` | 2 bits: 00 normal, 01 exclusive, 10 locked, 11 reserved | **1 bit**: 0 normal, 1 exclusive (no locked) | 1 bit, 0 normal / 1 exclusive | [H Tables A7-1, A7-2] [L A6.3] |
| `AxCACHE` | 4 bits, C/B/RA/WA meaning | 4 bits, renamed Modifiable/Bufferable/Allocate/Other-Allocate; legal values {0,1,2,3,6,7,A,B,E,F}, others reserved | AXI4 encodings (L A4.2 memory attributes) | [H A4.2, Table A4-5] [L A4.2] |
| `AxPROT` | 3 bits: [0] privileged, [1] non-secure, [2] instruction | same | same (`AxPROT` plus PAS/NSE additions out of scope) | [H A4.7] [L A4.5] |
| `AxQOS` | absent | 4 bits, default 0b0000 | 4 bits | [H A8.1.1] [L A4.8] |
| `AxREGION` | absent | 4 bits, optional | 4 bits | [H A8.2.1] [L A4.7] |
| `AxUSER`, `WUSER`, `BUSER`, `RUSER` | absent | optional, implementation width | `USER_REQ_WIDTH` 0..128, `USER_DATA_WIDTH` 0..DATA_WIDTH/2, `USER_RESP_WIDTH` 0..16; a width of 0 removes the signal | [H A8.3.1, Table A8-1] |
| `xRESP` | 2 bits: 00 OKAY, 01 EXOKAY, 10 SLVERR, 11 DECERR | same | same | [H Table A3-5] [L A3.3] |
| `WSTRB` | `DATA_WIDTH/8` bits, `WSTRB[n]` covers `WDATA[8n+7:8n]` | same | same | [H A3.4.4] |
| `WID` | present, equals the `AWID` of the data's transaction | absent | absent | [H Table A5-1] |
| `AWATOP` | absent | absent | 6 bits: 000000 non-atomic, 01exxx AtomicStore, 10exxx AtomicLoad, 110000 AtomicSwap, 110001 AtomicCompare; `e` (bit 3) endianness, [2:0] ADD,CLR,EOR,SET,SMAX,SMIN,UMAX,UMIN | [H E1.1.6] [L A6.4.6] |
| `xIDUNQ` | absent | absent | 1 bit, active HIGH, on AR/AW and R/B | [H E1.13] [L A5.2] |

`DATA_WIDTH` is 8 to 1024 bits (byte-multiple power of two) and `ID`, `ADDR_WIDTH` (1..64) are properties of the interface
[L A3.1.5, Table A3.16].

Defaults when an optional signal is omitted (AXI4): `AxLEN`=0, `AxSIZE`=full bus width, `AxBURST`=INCR, `AxLOCK`=0,
`AxCACHE`=0b0000 (the AXI4-Lite value), `AxPROT`=0, `AxQOS`=0, `AxREGION`=0 [H A9.3; L A3.1.1 tables A3.1, A3.4, A3.8].

## Interface classes used by this repo

`Proto::Axi3`, `Proto::Axi4`, `Proto::Axi5` (full), `Proto::Axi4Lite`, `Proto::Axi5Lite` ([lite.md](lite.md)).
