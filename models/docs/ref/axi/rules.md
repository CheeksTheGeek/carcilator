<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Rule catalogue

One row per normative rule the checker implements. `ID` is stable; `Name` is the variant of `amba::check::Rule` (and of
`amba::stream::StreamRule` for `ST-*`). A test (`tests/rule_catalogue.rs`) parses this file and fails if a row has no `Rule`, a
`Rule` has no row, or a `Rule` has no negative test. Protocols: `all` = AXI3, AXI4, AXI5 (full); `3`, `4+` (AXI4 and AXI5), `5`,
`Lite` (AXI4-Lite and AXI5-Lite). Sources: see [README.md](README.md). "Hygiene" rows are not in the specification: they catch
simulation-only defects (undriven values, hangs).

## Checked rules: AXI memory-mapped

| ID | Name | Protocols | Source | Rule |
|----|------|-----------|--------|------|
| RST-1 | ValidLowInReset | all, Lite | H A3.1.2 | During reset `ARVALID`, `AWVALID`, `WVALID` (Manager) and `RVALID`, `BVALID` (Subordinate) are LOW |
| RST-2 | ValidAfterResetEdge | all, Lite | H A3.1.2 Fig A3-1 | `xVALID` is LOW at the first edge that samples `ARESETn` HIGH (VALID may rise only after it) |
| HS-1 | ValidDrop | all, Lite | H A3.2.1, A3.2.2; L A2.3 | `xVALID` HIGH stays HIGH until the handshake: it is not deasserted while `xREADY` was LOW |
| HS-2 | PayloadStable | all, Lite | H A3.2.1; L A2.3 | While `xVALID` is HIGH and `xREADY` LOW every payload signal of the channel (ID, ADDR, LEN, ..., DATA, STRB, LAST, RESP, USER) is unchanged next cycle |
| HS-3 | XValid | all, Lite | hygiene | `xVALID` is never X/Z after reset |
| HS-4 | XReady | all, Lite | hygiene | `xREADY` is never X/Z while `xVALID` is HIGH |
| HS-5 | XPayload | all, Lite | hygiene | control payload (ID, ADDR, LEN, SIZE, BURST, LOCK, CACHE, PROT, RESP, LAST, STRB) is not X/Z while `xVALID` is HIGH |
| HS-6 | XData | all, Lite | hygiene | `WDATA`/`RDATA` bytes of active lanes are not X/Z while valid (inactive lanes may be X) |
| REQ-1 | BurstReserved | all | H Table A3-3; L Table A3.9 | `AxBURST` is not 0b11 |
| REQ-2 | SizeExceedsBus | all | H A3.4.1; L A3.1.1 | `2^AxSIZE` does not exceed the data bus bytes |
| REQ-3 | WrapLen | all | H A3.4.1; L A3.1.2, A3.1.4 | WRAP burst length is 2, 4, 8 or 16 (AWATOP compare is exempt: length 1 is allowed, AT-*) |
| REQ-4 | WrapAlign | all | H A3.4.1; L A3.1.4 | WRAP start address is aligned to `2^AxSIZE` (AtomicCompare WRAP exempt) |
| REQ-5 | Axi3LenField | 3 | H A3.4.1 | AXI3: `AxLEN[7:4]` are zero (length 1-16) |
| REQ-6 | FixedLen | 4+ | H A3.4.1; L A3.1.2 | FIXED burst length is at most 16 (AXI3 is covered by REQ-5) |
| REQ-7 | Cross4K | all | H A3.4.1; L A3.1, A3.1.3 | the container `[Aligned, Aligned + N*L)` of an INCR burst does not cross a 4 KB boundary (and a Max_Transaction_Bytes boundary when configured) |
| REQ-8 | Axi3LockReserved | 3 | H Table A7-1 | AXI3: `AxLOCK` is not 0b11 |
| REQ-9 | CacheReserved | 4+ | H A4.4, Table A4-5 | AXI4/5: `AxCACHE` is one of {0,1,2,3,6,7,A,B,E,F} |
| REQ-10 | CacheAxi3Alloc | 3 | H A4.2 | AXI3: `AxCACHE[2]` (RA) and `[3]` (WA) are not set while `[1]` (C) is clear |
| REQ-11 | RegionPer4K | 4+ | H A8.2.1 | `AxREGION` is constant within a 4 KB address page (across all transactions) |
| EX-1 | ExclAlign | all | H A7.2.4; L A6.3.3 | exclusive: address aligned to `N*L` |
| EX-2 | ExclPow2 | all | H A7.2.4; L A6.3.3 | exclusive: `N*L` is a power of two |
| EX-3 | ExclMax128 | all | H A7.2.4; L A6.3.3 | exclusive: `N*L` is at most 128 bytes |
| EX-4 | ExclLen16 | all | H A7.2.4; L A6.3.3 | exclusive: at most 16 beats |
| EX-5 | ExclWriteBeforeReadDone | all | H A7.2.2; L A6.3.2 | an exclusive write is not issued while an exclusive read with the same ID is outstanding |
| EX-6 | BExokayNonExcl | all | H A3.4.5, A7.2.5 | `BRESP` = EXOKAY only for an exclusive write |
| EX-7 | RExokayNonExcl | all | H A3.4.5, A7.2.5 | `RRESP` = EXOKAY only for an exclusive read (never for a normal read, never for an atomic's R beats) |
| EX-8 | RExclMix | all | H A7.2.5; L A6.3.4 | the beats of one exclusive read do not mix OKAY and EXOKAY |
| LK-1 | LockedIdMismatch | 3 | H A7.3 | AXI3: all transactions of a locked sequence use the same ID |
| LK-2 | LockedStartOutstanding | 3 | H A7.3 | AXI3: a locked sequence starts with no other transactions outstanding |
| W-1 | WlastMismatch | all | H A3.2.2, A3.4.1 | `WLAST` is HIGH exactly on the beat `AWLEN+1` of its transaction (checked when the address is known; data may lead the address) |
| W-2 | WstrbLanes | all | H A3.4.4; L A3.2.1 | `WSTRB` is HIGH only for the byte lanes (`Lower..Upper`) the beat uses (narrow and unaligned transfers) |
| W-3 | WidMismatch | 3 | H Table A5-1; E A5.3 | AXI3 without write interleaving: `WID` equals the `AWID` of the transaction the data belongs to |
| W-4 | WriteInterleave | 3 | E A5.3.3 | AXI3: write data of different transactions interleaves only when `write_interleave_depth` > 1, never beyond that depth, never two bursts of one ID |
| W-5 | WriteDataNoAddr | all | H A3.3 | at end of test: write data with no address (a transaction never completed its address phase), see SYS-2 for the converse |
| B-1 | BBeforeWlast | all | H A3.3.1 | `BVALID` only after the transaction's `WLAST` was accepted (at an earlier edge) |
| B-2 | BBeforeAw | 4+ | H A3.3.1 (AXI4/5 dependency), A3.3.2 | `BVALID` only after the address handshake of the transaction (AXI3 Subordinates may respond earlier: legacy) |
| B-3 | BUnexpected | all | H A5.2; L A5.5 | `BVALID` for an ID with no outstanding write |
| R-1 | RUnexpected | all | H A5.2.1; L A5.6 | `RVALID` for an ID with no outstanding read (or atomic with read data) |
| R-2 | RLastMismatch | all | H A3.2.2, A3.4.1 | `RLAST` is HIGH exactly on the beat `ARLEN+1` of its transaction |
| R-3 | RBeforeAr | all | H A3.3.1 | `RVALID` is not asserted until the AR handshake of its transaction completed at an earlier edge |
| R-4 | RInterleaveDisabled | 5 | H E1.12; L A5.6.1 | with `Read_Interleaving_Disabled` the beats of a read burst are contiguous |
| AT-1 | AtopReserved | 5 | H Table E1-2; L A6.4.6 | `AWATOP` is a defined encoding (`11xxxx` other than 110000/110001 reserved) |
| AT-2 | AtopSize | 5 | H E1.1.3; L A6.4.3 | outbound byte count `N*L` is 1/2/4/8 (Store, Load, Swap) or 2/4/8/16/32 (Compare) |
| AT-3 | AtopAlign | 5 | H E1.1.3; L A6.4.3 | address aligned to the data size (Compare: to half the total size) |
| AT-4 | AtopBurst | 5 | H E1.1.3; L A6.4.3 | Store/Load/Swap burst INCR; Compare: lower half INCR, upper half WRAP |
| AT-5 | AtopLenSize | 5 | H E1.1.3; L A6.4.3 | `AWLEN` > 0 requires `AWSIZE` = bus width |
| AT-6 | AtopStrb | 5 | H E1.1.3; L A6.4.3 | strobes HIGH inside the data window and LOW outside |
| AT-7 | AtopIdNonAtomic | 5 | H E1.1.4; L A6.4.4 | an atomic's ID is not used by an outstanding non-atomic transaction (AR or AW), and vice versa |
| AT-8 | AtopIdDup | 5 | H E1.1.4; L A6.4.4 | two outstanding atomics do not share an ID |
| AT-9 | AtopLock | 5 | H E1.1.5; L A6.4.5 | `AWLOCK` is 0 for atomics |
| AT-10 | AtopReadBeats | 5 | H E1.1.7, E1.1.8; L A6.4.7 | Load/Swap return `AWLEN+1` read beats, Compare half (min 1), Store none; `RLAST` on the last |
| UQ-1 | UnqOutstanding | 5 | H E1.13; L A5.2 | `xIDUNQ` asserted only with no outstanding transaction of that ID |
| UQ-2 | UnqReuse | 5 | H E1.13; L A5.2 | no request reuses the ID of an outstanding transaction that asserted `xIDUNQ` |
| UQ-3 | UnqRespMismatch | 5 | H E1.13; L A5.2 | `BIDUNQ`/`RIDUNQ` of every response beat equals the request's `xIDUNQ` |
| LT-1 | LiteLen | Lite | H B1.1; C2.1 | Lite: `AxLEN` = 0 |
| LT-2 | LiteSize | Lite | H B1.1.1, B1.1.2 | AXI4-Lite: `AxSIZE` = full bus width (AXI5-Lite: at most the bus) |
| LT-3 | LiteLock | Lite | H B1.1.1 | Lite: `AxLOCK` = 0 |
| LT-4 | LiteCache | AXI4-Lite | H B1.1.1 | AXI4-Lite: `AxCACHE` = 0b0000 |
| LT-5 | LiteExokay | Lite | H B1.1.1; C2.1 | Lite: no EXOKAY response |
| LT-6 | LiteId | AXI4-Lite | H B1.1.4 | AXI4-Lite with IDs present: one fixed ID value |
| LT-7 | LiteWidth | Lite | H B1.1.2 | AXI4-Lite data width is 32 or 64 bits (configuration check, reported at the first sample) |
| SYS-1 | Timeout | all, Lite | hygiene | a VALID without READY, or an outstanding transaction without progress, for more than `timeout` cycles |
| SYS-2 | OutstandingAtEnd | all, Lite | hygiene | at `finish()`: transactions or data still outstanding |

## Checked rules: AXI4-Stream (`amba::stream::StreamRule`)

| ID | Name | Protocols | Source | Rule |
|----|------|-----------|--------|------|
| ST-1 | TvalidLowInReset | stream | S 2.8.2 | `TVALID` LOW during reset |
| ST-2 | TvalidAfterResetEdge | stream | S 2.8.2 Fig 2-4 | `TVALID` LOW at the first edge sampling `ARESETn` HIGH |
| ST-3 | TvalidDrop | stream | S 2.2 | `TVALID` HIGH stays HIGH until the handshake |
| ST-4 | StreamStable | stream | S 2.2.1 | data, TSTRB, TKEEP, TLAST, TID, TDEST, TUSER unchanged while `TVALID` HIGH and `TREADY` LOW |
| ST-5 | KeepStrbReserved | stream | S 2.5.3 Table 2-3 | TKEEP LOW with TSTRB HIGH never occurs |
| ST-6 | ContinuousInterleave | stream | S 3.3 | `Continuous_Packets`: `TID`/`TDEST` do not change while `TLAST` was LOW |
| ST-7 | ContinuousNull | stream | S 3.3 | `Continuous_Packets`: TKEEP all HIGH unless `TLAST`; with `TLAST`, TKEEP contiguous from byte 0 |
| ST-8 | XTvalid | stream | hygiene | `TVALID` not X/Z after reset |
| ST-9 | XTready | stream | hygiene | `TREADY` not X/Z while `TVALID` HIGH |
| ST-10 | XStreamPayload | stream | hygiene | control payload, and active data bytes, not X/Z while `TVALID` HIGH |
| ST-11 | WakeupDrop | stream | S 2.3 | AXI5-Stream: `TWAKEUP` stays HIGH until `TREADY` when it was HIGH with `TVALID` |

## Not passively checkable on one interface

Each is a normative statement of the specification that a single-interface passive checker cannot decide; the models obey them
by construction, which the model-to-model tests exercise.

| ID | Statement | Source | Why not checkable |
|----|-----------|--------|-------------------|
| NC-1 | no combinatorial path between inputs and outputs of an interface | H A3.1.1, A3.2.1 | a cycle-sampled checker sees no combinational structure; the models are registered by construction |
| NC-2 | `xVALID` must not depend on `xREADY` (source may not wait for READY) | H A3.2.1, A3.3.1 | same observable behaviour as a source that is merely idle; the deadlock case shows up as SYS-1 |
| NC-3 | Manager can supply all write data / accept all read data without dependency on other transactions | H A3.3 | liveness, observed only as SYS-1 |
| NC-4 | Subordinate keeps accepting interleaved write data (no stall to reorder) | E A5.3.3 | liveness |
| NC-5 | Device / Normal / Peripheral ordering, observation and completion guarantees, multi-copy atomicity, early write responses | H A6.2-A6.8; L A5.3 | system memory model, needs the whole interconnect |
| NC-6 | same-ID responses in request order | H A6.5.3, A6.6; L A5.5, A5.6 | by construction of the checker's per-ID matching (the oldest same-ID transaction is always the one a response matches); a mis-ordered response then fails B-1/R-1/R-2/AT-10 |
| NC-7 | interconnect ordering and ID extension requirements | H A5.2.3, A6.6.2 | interconnect internals |
| NC-8 | Non-modifiable transactions not split/merged, memory type behaviour, mismatched attributes | H A4.3, A4.4, A4.5 | requires both sides of an interconnect |
| NC-9 | exclusive monitor behaviour (EXOKAY only if no intervening write) | H A7.2.3 | needs the memory contents of other Managers |
| NC-10 | read data reordering depth and write interleaving depth being static | H A5.2.1; E A5.3.3 | implementation property |
| NC-11 | `AxREGION` meaning, QoS semantics, user-signal semantics | H A8 | implementation defined |
| NC-12 | WDATA/RDATA zero on inactive lanes, strobe LOW or held when VALID LOW | H A3.2.2, A3.4.4 | recommendations ("recommended"), not requirements |
| NC-13 | AXI4-Stream merging, packing, upsizing, downsizing, TUSER padding rules | S 2.4.3, 2.9.2 | rules for conversion components, not for one interface |
| NC-14 | AXI4-Stream packet and `TLAST` counts preserved from Transmitter to Receiver | S 2.6 | needs both ends; asserted by the stream scoreboard (`StreamScoreboard`) |
| NC-15 | `TWAKEUP` glitch-free | S 2.3 | cycle sampling cannot see glitches |
