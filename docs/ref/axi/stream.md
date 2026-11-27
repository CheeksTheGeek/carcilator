<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AXI4-Stream (and AXI5-Stream) [S]

## Signals [S 2.1, Table 2-1]

| Signal | Source | Width | Notes |
|--------|--------|-------|-------|
| `ACLK`, `ARESETn` | clock / reset | 1 | [S 2.8] |
| `TVALID` | Transmitter | 1 | |
| `TREADY` | Receiver | 1 | optional; default HIGH when omitted [S 3.1.1] |
| `TDATA` | Transmitter | `TDATA_WIDTH` (integer bytes, 0 allowed) | low-order bytes are the earlier bytes of the stream [S 2.4.1] |
| `TSTRB` | Transmitter | `TDATA_WIDTH/8` | data byte (HIGH) vs position byte (LOW) when TKEEP HIGH; absent = TKEEP; must be absent if `TDATA` absent [S 3.1.2, 3.1.5] |
| `TKEEP` | Transmitter | `TDATA_WIDTH/8` | HIGH: byte transmitted; LOW: null byte, removable; absent = all HIGH [S 2.5, 3.1.2] |
| `TLAST` | Transmitter | 1 | packet boundary; absent: tie HIGH unless the topology is known [S 2.6, 3.1.3] |
| `TID` | Transmitter | `TID_WIDTH` | stream identifier [S 2.7] |
| `TDEST` | Transmitter | `TDEST_WIDTH` | routing [S 2.7] |
| `TUSER` | Transmitter | `TUSER_WIDTH` | per-byte: `TUSER[x*m+m-1 : x*m]` for byte `x` (m bits per byte) [S 2.9] |
| `TWAKEUP` | Transmitter | 1 | AXI5-Stream only [S 2.3] |

## Rules

* Handshake: a transfer occurs when `TVALID` and `TREADY` are both HIGH at a rising edge; a Transmitter does not wait for
  `TREADY` before asserting `TVALID`; once HIGH `TVALID` stays HIGH until the handshake and the information (data, qualifiers,
  `TLAST`, `TID`, `TDEST`, `TUSER`) stays unchanged; a Receiver may wait for `TVALID` and may toggle `TREADY` freely
  [S 2.2, 2.2.1].
* Reset: during reset `TVALID` LOW; a Transmitter starts driving `TVALID` HIGH only at a rising edge after the edge that sampled
  `ARESETn` HIGH [S 2.8.2, Fig 2-4].
* Byte types: TKEEP/TSTRB = 11 data byte, 10 position byte, 00 null byte, **01 reserved, must not be used** [S 2.5.3, Table 2-3].
  A transfer with all TKEEP LOW is allowed (and may be suppressed when TLAST is LOW) [S 2.5.1].
* A transfer with `TLAST` HIGH and no data/position bytes is legal (ends a packet, flushes buffers) [S 2.6.1].
* Packets: start is the first transfer of a (`TID`,`TDEST`) pair after reset or after the previous packet of that pair ended;
  all bytes of a packet share `TID`/`TDEST`; number of packets (assertions of `TLAST`) is preserved end to end; transfers
  never reorder [S 2.6, 4.2]. Streams (different `TID`/`TDEST`) may interleave per transfer unless `Continuous_Packets` [S 2.7, 4.1].
* `Continuous_Packets` = True (AXI4-Stream and AXI5-Stream): no interleaving (while `TLAST` LOW, `TID` and `TDEST` do not change
  in the next transfer); no `TSTRB`; no null bytes inside a packet: `TLAST` LOW means every TKEEP bit HIGH, `TLAST` HIGH allows null
  bytes only above all data bytes [S 3.3].
* Width conversion / merging / packing (not a single-interface rule): preserve data and position byte order and count; merge only
  equal `TID` and `TDEST`; never merge across `TLAST`; downsizing puts `TLAST` on the last output transfer; upsizing preserves
  `TLAST` [S 2.4.3].
* `TWAKEUP` (AXI5-Stream): glitch-free; may be asserted any time before or after `TVALID`; if `TWAKEUP` and `TVALID` are HIGH
  in the same cycle then `TWAKEUP` stays HIGH until `TREADY` [S 2.3].
* Interface parity protection (`Check_Type` = Odd_Parity_Byte_All, AXI5-Stream, signals `*CHK`) [S 5]: out of scope.
