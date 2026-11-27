<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AHB rule catalogue

One row per rule the checker implements. `ID` is stable; `Name` is the variant of `amba::ahb::Rule`. A test
(`crates/amba/tests/ahb_rules.rs`, `catalogue_matches_checker`) parses this file and fails if a row has no `Rule`, a `Rule` has no row,
or a `Rule` has no negative scenario; it prints the match counts. Sources: [README.md](README.md) (`C` = IHI0033 Issue C, `A2` = IHI0011A).
Applicability: `all` = AHB-Lite and AHB5; `5` = needs an AHB5 property (named). Address-phase rules are evaluated when the address
phase is *accepted* (HREADY HIGH at the edge); wait-state rules compare consecutive cycles with HREADY LOW. "hygiene" rows are not in the
specification: they catch simulation-only defects. "derived" rows follow from the cited text without being a literal statement.

## Checked rules

| ID | Name | Applies | Source | Rule |
|----|------|---------|--------|------|
| RST-1 | TransNotIdleInReset | all | C 7.1.2 | HTRANS is IDLE while HRESETn is LOW |
| RST-2 | ReadyLowInReset | all | C 7.1.2 | HREADY(OUT) is HIGH while HRESETn is LOW |
| TT-1 | SeqOutsideBurst | all | C 3.2, 3.6 | SEQ only continues a burst in progress (not first, not after a completed fixed-length burst, not after SINGLE, not after IDLE or after an abandoned burst) |
| TT-2 | BusyOutsideBurst | all | C 3.2, 3.6.1 | BUSY only inside a burst: not first, not after SINGLE, not after the last beat of a fixed-length burst (fixed-length bursts end with SEQ) |
| TT-3 | FixedBurstEarlyEnd | all | C 3.6.1, 3.6.2 | a fixed-length burst (INCR4/8/16, WRAP4/8/16) is not abandoned by IDLE or NONSEQ before its last beat, except by IDLE during the two-cycle ERROR response |
| CT-1 | WriteChange | all | C 2.2, 3.2 | HWRITE is constant through a burst |
| CT-2 | SizeChange | all | C 3.4 | HSIZE is constant through a burst |
| CT-3 | BurstChange | all | C 3.2, 3.6 | HBURST is constant through a burst |
| CT-4 | ProtChange | all | C 3.8 | HPROT is constant through a burst |
| CT-5 | NonsecChange | 5 Secure_Transfers | C 3.10 | HNONSEC is constant through a burst |
| AD-1 | SeqAddress | all | C 3.2, 3.6 | a SEQ address is the previous beat's address plus the size (wrapping at `beats x size` for WRAP) |
| AD-2 | BusyAddress | all | C 3.2 | a BUSY transfer carries the address of the next beat of the burst |
| AD-3 | Unaligned | all | C 3.6 | NONSEQ and SEQ addresses are aligned to the transfer size |
| AD-4 | SizeExceedsBus | all | C 3.4, 6.3.3 | HSIZE does not exceed the data bus width |
| AD-5 | Cross1K | all | C 3.6, 4.2 | an incrementing burst does not cross a 1KB boundary (INCR4/8/16: checked at NONSEQ on the whole burst; INCR: on every beat) |
| AD-6 | HprotInvalid | all | C 3.9 Table 3-7, 2.2 | HPROT[6:2] is one of the permitted memory-type combinations (Extended_Memory_Types), or HPROT has no bits above 3 |
| WT-1 | WaitTransChange | all | C 3.7.1 | while HREADY is LOW HTRANS changes only IDLE to NONSEQ, BUSY to SEQ (fixed-length) or BUSY to anything (INCR), except after an ERROR started |
| WT-2 | WaitAddrChange | all | C 3.7.2 | while HREADY is LOW HADDR is not changed unless the previous cycle was IDLE, a BUSY of an INCR burst began a new burst, or an ERROR started |
| WT-3 | WaitCtlChange | all | C 3.7, 11.2 (derived for the control signals; HAUSER is literal, C 11.2) | while HREADY is LOW the control signals (HWRITE, HSIZE, HBURST, HPROT, HMASTLOCK, HNONSEC, HEXCL, HMASTER, HAUSER) follow the same freedom as HADDR |
| WT-4 | WdataUnstable | all | C 6.1.1, 3.5, 11.2 | HWDATA (active lanes), HWSTRB and HWUSER of a write in its data phase do not change while HREADY is LOW |
| RS-1 | ErrorSingleCycle | all | C 5.1.3 | HRESP ERROR with HREADY HIGH is only the second cycle of an ERROR response |
| RS-2 | ErrorIncomplete | all | C 5.1.3 | the cycle after ERROR with HREADY LOW is ERROR with HREADY HIGH |
| RS-3 | IdleBusyResponse | all | C 3.2 Table 3-1, 5.1.2 | when no NONSEQ / SEQ transfer is in its data phase (IDLE, BUSY, nothing) the response is a zero-wait OKAY |
| EX-1 | ExclBurstType | 5 Exclusive_Transfers | C 10.4 | an exclusive transfer is SINGLE or INCR |
| EX-2 | ExclMultiBeat | 5 Exclusive_Transfers | C 10.4 | an exclusive transfer is a single beat: no SEQ or BUSY follows it in its burst |
| EX-3 | ExclAlign | 5 Exclusive_Transfers | C 10.4 | an exclusive transfer is aligned to its size |
| EX-4 | ExclOutstanding | 5 Exclusive_Transfers | C 10.4 | the address phase of an exclusive transfer is not issued while the data phase of an earlier exclusive transfer with the same HMASTER is in progress |
| EX-5 | ExokayNotReady | 5 Exclusive_Transfers | C 10.3.1 | HEXOKAY is HIGH only in a cycle with HREADY HIGH |
| EX-6 | ExokayNonExcl | 5 Exclusive_Transfers | C 10.3.1 | HEXOKAY is HIGH only in response to an exclusive transfer |
| EX-7 | ExokayWithError | 5 Exclusive_Transfers | C 10.3.1 | HEXOKAY is LOW in a cycle with HRESP ERROR |
| EX-8 | ExokayNoReservation | 5 Exclusive_Transfers | C 10.1, 10.4 (derived) | an exclusive write is only successful (HEXOKAY HIGH) if an exclusive read with the same HADDR, HSIZE, HPROT, HBURST, HMASTER, HNONSEC succeeded before it |
| LK-1 | LockedRegion | all (needs configured regions) | C 3.3 | all transfers of a locked sequence are in the same Subordinate address region |
| LK-2 | LockedMasterChange | all (needs HMASTER) | C 3.3; A2 3.11.5 (derived) | no transfer of a different HMASTER is accepted inside a locked sequence |
| X-1 | XTrans | all | hygiene (C 8.2) | HTRANS is not X/Z after reset |
| X-2 | XAddr | all | hygiene (C 8.2) | HADDR is not X/Z after reset |
| X-3 | XReady | all | hygiene (C 8.2) | HREADY is not X/Z after reset |
| X-4 | XResp | all | hygiene (C 8.2) | HRESP is not X/Z after reset |
| X-5 | XCtl | all | hygiene (C 8.2) | HBURST, HSIZE, HWRITE, HPROT, HMASTLOCK are not X/Z when HTRANS is not IDLE |
| X-6 | XWdata | all | hygiene (C 8.2) | HWDATA of active lanes is not X/Z in the data phase of a write when it completes |
| X-7 | XRdata | all | hygiene (C 8.2) | HRDATA of active lanes is not X/Z in the data phase of a read that completes OKAY |
| CF-1 | CfgDataWidth | all | C 2.2, 6.3 | the data bus is 8, 16, 32, 64, 128, 256, 512 or 1024 bits (configuration check, reported at the first sample) |
| SYS-1 | Timeout | all | hygiene | HREADY LOW for more than `timeout` cycles |
| SYS-2 | OutstandingAtEnd | all | hygiene | at `finish()` a data phase or a fixed-length burst is unfinished |

## Not passively checkable (or not checked)

| ID | Statement | Source | Why not checked |
|----|-----------|--------|-----------------|
| NC-1 | HSELx asserted in the same cycle as the address and control for non-IDLE transfers; HSELx may be asserted or deasserted for IDLE | C 2.4 | HSELx is a decoder output; the Manager-side checker does not see it (the models and the interconnect obey it by construction) |
| NC-2 | Subordinates sample HSELx / address / control only when HREADY is HIGH | C 4.2 | Subordinate internals |
| NC-3 | a Manager that cancels the rest of a burst after ERROR changes HTRANS to IDLE during the two-cycle response | C 3.6.2, 5.1.3 | a choice, not an obligation ("not a strict requirement"); its effect is covered by TT-3 |
| NC-4 | after a locked sequence an IDLE is recommended; locked IDLEs at start / end are permitted but not recommended | C 3.3 | recommendations |
| NC-5 | the address of IDLE transfers is recommended aligned | C 3.6 | recommendation (a rule in Issues A, B) |
| NC-6 | HRDATA recommended 0 on ERROR; invalid byte lanes recommended 0; HWSTRB recommended LOW on reads | C 5.1.3, 8.1, 3.5.2 | recommendations |
| NC-7 | a Subordinate must take a burst that is not completed (multi-layer termination) | C 3.6.2 | Subordinate behaviour, exercised by the interconnect tests |
| NC-8 | mapping of strobes to lanes independent of endianness; BE8 vs BE32 lane tables | C 3.5.2, 6.2 | pure functions, verified by known-answer tests in `ahb::addr` |
| NC-9 | memory-type behaviour of intermediate components (Device: no split / merge / speculation; Normal; write-through / write-back; Shareable response timing) | C 3.9.4-3.9.6 | system memory model, needs the whole interconnect |
| NC-10 | single-copy atomicity size; multi-copy atomicity | C chapter 9 | system properties, no per-interface observable |
| NC-11 | the exclusive monitor tracks at least one location per Manager; the HPROT of an exclusive transfer makes it visible to the monitor | C 10.2, 10.4 | needs the system topology |
| NC-12 | an update of the location by the same Manager after an Exclusive Read may make the write succeed or fail | C 10.1 | IMPLEMENTATION DEFINED |
| NC-13 | Write_Strobes compatibility between connected interfaces; HPROT width compatibility | C 3.5.3 | needs both ends of a connection |
| NC-14 | `Stable_Between_Clock`: signals required stable do not glitch between edges | C 7.1.1 | cycle sampling cannot see glitches |
| NC-15 | user-signal semantics and interconnect conversion rules | C 11.2 | implementation defined |
| NC-16 | parity protection (`Check_Type`, check signals) | C chapter 12 | gap: not modelled |
| NC-17 | HBUSREQ / HGRANT / HLOCK arbitration signals, SPLIT / RETRY, early burst termination by the arbiter | A2 3.11, 3.12 | AHB2 only: not signals of AHB-Lite / AHB5; the arbiter model implements the effect, see arbitration.md |
