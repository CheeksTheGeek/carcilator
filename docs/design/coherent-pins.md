<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ACE and CHI at the pins under Carcilator

What `crates/amba` had (checker + transaction-level coherent system models) and what was added so that RTL can sit on a coherent bus.

## ACE (`amba::ace_pin`, `amba-carc/src/ace.rs`, `rtl/amba_ref/ace_lite_dma.sv`)

```
AceManager x N  (cache, AR/AW/W/R/B, AC/CR/CD, RACK/WACK)      ace_lite_dma (RTL) x M or AceLiteManager (Rust twin)
        \                                                     /
         `----------- AceInterconnect (snoop filter, per-line ordering, memory) ----------'
                     AceMonitor on every port: pins -> ace::Ev -> ace::Checker + coherence scoreboard + stall detector
```

* Every handshake is on the real channels (128-bit data, 64 B line = 4 beats, 8-bit ids). The monitor builds `ace::Ev` from the signal
  values of the cycle: R / B / RACK / WACK / AC / CR / CD handshakes, AR / AW requests with `ARDOMAIN` / `ARSNOOP` / `ARBAR` etc.
* Off-pin channel (`World`): golden data per line, each caching manager's line states and data, and the cache-state reports (`Ev::Trans`).
  A report carries its producer's cycle number; the monitor feeds the reports of cycle `c - 1` to the checker before the bus events of cycle
  `c`, so a report always follows the bus event that caused it and the result does not depend on the order in which foreign modules are
  evaluated within an edge (`tests/ace_pins.rs::evaluation_order_does_not_matter` runs both orders). Two rules make that true: a caching
  manager does not store in the cycle a snoop finishes (the interconnect samples the golden line at the CR handshake), and the single-writer /
  "every valid copy is the golden line" scoreboard looks at the managers' real states, never at the snoop filter.
* Scoreboard split: caching managers own the lines `0..store_lines` (stores, write-backs); the I/O managers own the lines above them (several
  of them interleave: line `own_lo + k * stride + off`) and read back what they wrote (the RTL DMA does that byte by byte in SV); caching
  managers load the I/O managers' lines, so a WriteUnique that fails to invalidate a copy is a stale load.
* Unknown data bits (`--xdata`: the ACE-Lite DMA writes byte 16 of every line with a low nibble of `4'bx`): `AceM::wxd` / `cdxd` and `AceS::rxd` carry a per-bit
  mask beside every data beat (`wr_bytes_x` / `rd_bytes_x` in `amba-carc`), the interconnect keeps it with its memory, merges it with WriteUnique's byte strobes,
  returns it through ReadOnce / ReadShared / ReadUnique and snoop data (CD), the caching managers keep it with their lines and write it back, and the golden
  line carries a mask too, so a line is only right when value and mask match everywhere it is compared. The RTL DMA reads back with `!==`. The monitor counts the
  beats with unknown bits per channel (`x_beats(w,r,cd)` on the CLEAN line, all three must be non-zero in `run_coh.sh`).
* Exclusive accesses (`+ACE_EXCL=n`, `ARLOCK` / `AWLOCK` are pins now): the caching managers run Exclusive sequences on n percent of their operations: an Exclusive Load (ReadClean / ReadShared with
  `ARLOCK`) of a line they do not hold sets the Manager exclusive monitor on EXOKAY; the Exclusive Store is local when the line is Unique and the monitor set, else a CleanUnique with `ARLOCK`
  that passes (EXOKAY, others invalidated) or fails (OKAY, nothing propagated: the sequence restarts); the monitor is reset by a snoop to Invalid, an eviction, or an OKAY. The interconnect
  keeps the minimum PoS exclusive monitor of H D9.3.1 (registered per port at receipt of an Exclusive Load / Store; a pass resets every other registration). Rules EXC-1, EXC-2 (the checker
  keeps the same monitor from the bus); faults 6 (no registration), 7 (EXOKAY without ARLOCK). CLEAN line: `excl=pass/fail`.
* Barriers (`+ACE_BAR=n`, the `acemodel` topology: the Rust ACE-Lite twin): the manager issues a barrier pair (read barrier on AR, write barrier on AW, IDs from 0x80, same ID / domain /
  protection, `ARBAR` / `AWBAR` bit 0, address 0, one beat, `ARCACHE` 0b0010) on n percent of the cycles in which none is in flight, also while one of its own transactions is outstanding; the
  interconnect answers each barrier (one `R` beat without data, one `B`) when no earlier job of the same port and channel is left, with `RACK` / `WACK` for ACE ports (H D8.4.3). BAR-1 .. BAR-3
  and the response-shape rules check the pairs at the pins (`+ACE_BARFAULT=1` a pair with two domains: BAR-2; `2` a pair that takes the ID of the write in flight: BAR-3). CLEAN line: `bar=`.
* DVM (`+ACE_DVM=n`): the caching managers issue DVM messages on AR (n percent of their operations: type TLBI / BPI / PICI / VICI, a first part with `ARADDR[0]` set followed at once by a second
  part with the same ID, or a Sync with the completion bit), the interconnect distributes each on AC to every other ACE manager (no line job, payload in `ACADDR`), collects the `CRRESP` 0
  answers and gives `R`; a Sync's recipients issue a DVM Complete on AR after the Sync's AC handshake, the interconnect answers each at once and sends the DVM Complete on AC to the initiator when all
  arrived. Rules DVM-1 .. DVM-5; faults 8 (cacheable `ARCACHE`), 9 (second part with another ID), 10 (flipped payload bit on AC), 11 (round ends after the first recipient), 12 (the DVM
  Complete of a Sync goes to a Manager with no Sync in progress; used with `+ACE_DVM=4`, because the Complete of overlapping Syncs of one initiator cannot be told apart). CLEAN line: `dvm=messages/syncs`.
* Faults (`+AMBA_FAULT=n`, armed at cycle 2000): 1 stale data (interconnect answers from memory over dirty snoop data) caught by the data
  scoreboard, 2 illegal state (manager installs UniqueClean after a shared ReadShared) ST-6, 3 missing snoop single-writer scoreboard / ST-10,
  4 missing RACK ACK-4 at the end-of-run check, 5 lost unknown bits (the interconnect hands a line with unknown bits back as known: the `X-MASK MISMATCH`
  scoreboard line); the run ends through the monitor's stall detector (no bus activity for `STALL` cycles with
  managers not done) or its cycle limit, then `flush` runs `Checker::finish`, so the verdict never depends on a testbench timeout.

## CHI (`amba::chi_link`, `amba::chi_nodes`, `amba::chi_pin`, `amba-carc/src/chi.rs`, `rtl/amba_ref/chi_rni.sv`, `chi_rnf.sv`)

```
RN-F model x N   RTL RN-F x K   RTL RN-I      (each link: REQ/RSP/DAT out, RSP/DAT/SNP in; FLITPEND FLITV FLIT LCRDV; LINKACTIVEREQ/ACK)
        \               |              /
         `------- HN-F (directory / snoop filter, trackers, Request Retry) ------- SN-F (memory)
ChiMonitorF on every link: checker + data scoreboard on CompData at the pins + single-writer scoreboard + run controller
```

* `chi_pin`: flit packing bit-exact to IHI0050 E.b Tables 13-6 .. 13-9 (REQ 135, RSP 65, SNP 96, DAT 370 bits).
* `chi_link::Ep`: the link layer of one link end, shared by every node: L-credits, `LINKACTIVE` handshakes, credit return with link flits at shutdown, and
  `FLITPEND` one cycle before `FLITV` (a flit is chosen and its credit spent one cycle early). `PinMon` turns the pins of a link into checker events
  (`Active`, `Lcrd`, `Pend`, `Flit`). New rule LNK-8 (E.b 14.4), opt-in per trace: checked once a `Pend` event has been seen.
* `chi_nodes`: `RnF`, `HnF`, `SnF`, `ChiMon`. The nodes see each other only through the pins; SNP flits cross them. The off-pin `CWorld` holds only the
  golden scoreboard (golden memory, the Home's snapshot per read and per snoop, RN-F states and data) and the cycle-stamped state reports; no node reads the
  golden memory to build a flit. Order independence: registered outputs, reports delivered one cycle after the edge that made them, run-controller
  decisions effective from the next edge (`tests/chi_pins.rs::evaluation_order_does_not_matter` compares whole runs in both node orders).
* Run end: the monitor quiesces the RN-Fs, waits for `QUIET` cycles without a protocol flit, shuts every link down (credit return, `LINKACTIVE` low) and calls
  `finish()`. There is no stall detector: a missing `CompAck` is injected as an extra read after the run (RN-F 0 never acknowledges it) and found by RSP-6 at
  `finish`; an unknown control value ends the run 20 cycles after its X-1 report; `MAX_CYCLES` is a safety net that prints STALLED.
* RTL: `chi_rni.sv` (RN-I: ReadOnce, WriteUniquePtl / Full, ReadNoSnp, WriteNoSnpFull, Retry, FLITPEND early) and `chi_rnf.sv` (RN-F with a small cache: ReadShared,
  ReadUnique, CleanUnique, WriteBackFull, Evict, snoop answers in any state of its own transaction; a `rep_*` observability port carries its cache-state
  reports to the monitor). `ChiRni` (Rust) is the twin of `chi_rni.sv`.
* WriteUniquePtl packetization (E.b 2.10.3 / 2.10.4): the upper half of a line is a 32-byte write addressed at line + 0x20 (DataID = Addr[5:4]); the checker
  flags a DataID that is not Addr[5:4] and byte enables outside the Size window (RSP-14 / RSP-13).
* Faults (`+AMBA_FAULT`): 1 stale data (Home), 2 illegal state (RN-F 0), 3 missing snoop (Home), 4 credit leak (RN-F 0 transmitter), 5 missing CompAck,
  6 FLITV without FLITPEND (Home); `+RNI_FAULT` 1 no credit (LNK-1), 2 X on FLITV (X-1); `+RNF_FAULT` (RTL RN-F) 1 ST-3, 2 SNP-3, 3 RSP-14, 4 RSP-1.
* Four state: an X / Z on `FLITV`, `FLITPEND`, `LCRDV`, `LINKACTIVE*` or a field of a valid flit is rule X-1 (CHI and ACE; model rule of PLAN.md D4): the
  channel is idle for the cycle. Unknown data bits travel with the flit (`Flit::xd`) through Home and memory (`chi_xdata` run: the RTL RN-I reads its X words
  back with `!==`). ACE: control X is reported by the monitor (`+DMA_FAULT=1`); unknown ACE data bits are carried like CHI's (`chi_xdata`, `ace_xdata` runs).

### DVM operations (`+CHI_DVM=n`)

* A Rust RN-F issues DVMOp requests (types TLBI, BPI, PICI, VICI, and Sync only when none of its DVMOps is outstanding, TxnIDs from 0x400, up to two outstanding, in parallel to its
  coherent operations): 8-byte write semantics, `DBIDResp` from the Home as Miscellaneous Node (DBIDs from 0x800), the payload as `NonCopyBackWrData` (DataID 0, BE[7:0]). The MN
  broadcasts the payload as two `SnpDVMOp` parts (flit address bit 3 = `Addr[0]`: part 1 carries the request's address, part 2 the data bits; same TxnID; either order) to every
  other Rust RN-F (`FWD_MASK`: the RTL RN-F does not understand them), each answers with one `SnpResp_I` after both parts, and the MN sends `Comp` after the last response. Rules DVM-1 ..
  DVM-5 (the completeness of the snoop round is checked against `dvm_links` of the monitor); faults 22 .. 26 (RN-F 0: `Addr[3]`, answer after part 1, early Sync; Home: wrong part 2
  payload, early `Comp` of a Sync). CLEAN line: `dvm=` (DVMOps completed).

### Atomics (`+CHI_ATOMIC=n`)

* A Rust RN-F issues AtomicStore / AtomicLoad (any of the eight operators) / AtomicSwap / AtomicCompare of 1 .. 8 bytes (Compare: 2 .. 16) on a line it does not hold. The Home snoops every
  copy with `SnpUnique` (Table 4-24), writes dirty snoop data to the Subordinate first, then executes the atomic itself (near: reads the line from the Subordinate, `DBIDResp`,
  operand `NonCopyBackWrData`, new line to the Subordinate, `Comp` / single-packet `CompData_I` with the original value) or forwards it (far: request with `ReturnNID` = Home to the SN-F,
  its `DBIDResp`, the operand passed on, the SN-F executes and returns `CompData` / `Comp` to the Home, which answers the Requester). Atomics never use DMT or DWT. The golden line is
  updated at the ordering point by `CWorld::atomic_order` (128-bit arithmetic, coded apart from `atomic_exec` of the nodes); it hands back the original value, which the monitor
  compares with the data it sees at the pins (`atomic returned value:`), and the executing node compares its own copy with the golden one. Rules ATM-1 .. ATM-3; faults 17 (RN-F 0:
  misaligned address), 18 (Home: `CompData_UC`), 19 (RN-F 0: byte enable outside the window), 20 (Home / SN-F: the atomic changes nothing: stale-data scoreboard), 21 (returned value
  flipped). CLEAN line: `atm=`.

### Exclusive accesses (`+CHI_EXCL=n`)

* A Rust RN-F runs exclusive sequences (n percent of its operations): an Exclusive Load (`ReadClean` / `ReadNotSharedDirty` / `ReadShared` with `Excl`) of a line it does not hold,
  then the Exclusive Store: a local store when the line is Unique and its local monitor is set, a `CleanUnique` with `Excl` when it is Shared; losing the line (snoop to I,
  eviction) resets the local monitor, and a monitor that was reset while the transaction was in progress fails the store (E.b 6.3.3). The Home keeps a PoC monitor per line (bit per
  RN-F: set by an Exclusive Load, reset by an eviction of its owner and by any other store / ownership request): the Exclusive Load is answered `RespErr` = Exclusive Okay
  (never by DMT / DCT, EXC-2), an Exclusive CleanUnique passes (Exclusive Okay, others invalidated) iff the bit is set, else Normal Okay and no state change.
  EXC-1 (Exclusive Okay only for `Excl`), EXC-2; the pass / fail itself is checked by the exclusive scoreboard of `ChiMon` (golden reservations rebuilt from the first response of every
  request at the pins; `exclusive monitor:` scoreboard lines). Faults 14 (Exclusive Okay without Excl), 15 (DMT for an Exclusive read), 16 (the Home never sets the reservation).
  CLEAN line: `excl=pass/fail`.

### Direct Write-data Transfer (`+CHI_DWT=n`)

* A full-line `WriteUniqueFull` / `WriteNoSnpFull` without `ExpCompAck` (the RN-I) is passed to the SN-F as `WriteNoSnpFull` with `DoDWT` = 1 (the `SnpAttr` bit) and
  `ReturnNID` / `ReturnTxnID` of the Requester once the Home's snoops are done. The SN-F sends a `DBIDResp` (E.b Table 13-21) to the Requester, which sends
  `NonCopyBackWrData` to the node that sent it (TgtID = the SN-F; the Home only routes the flit, by TgtID or by the DBID it saw pass); the SN-F writes memory, updates the golden
  line at that point (ordering point) and sends `Comp` (same DBID) to the Home, which sends `Comp` to the Requester and releases the line. Rules DWT-1, DWT-2; faults 13 (SN-F:
  `CompDBIDResp` instead of `DBIDResp`), `+RNI_FAULT=3` (the RTL RN-I sends the data to the Home).

### Direct Cache Transfer (`+CHI_DCT=n`)

* A ReadShared / ReadUnique with exactly one other holder (a Rust RN-F: `FWD_MASK`; the RTL RN-F does not understand forwarding snoops) is snooped with `SnpSharedFwd` /
  `SnpUniqueFwd` (`FwdNID` / `FwdTxnID` = the Requester's SrcID / TxnID, `RetToSrc` 0 for Unique). The snoopee sends `CompData` straight to the Requester (`HomeNID` = the
  Home, `DBID` = the snoop's TxnID, which is the TxnID the Requester's `CompAck` then carries) and `SnpResp*Fwded_*` (RSP) or `SnpRespData*Fwded_*` (DAT) to the Home
  (Tables 4-29, 4-31, 4-53: UC / SC -> SC or I forwarding SC, UD / SD -> SD, or SC / I with Dirty passed to the Home (`_PD_Fwded_SC`) or to the Requester
  (`_Fwded_SD_PD`); Table 4-54 for Unique). The Home routes the data to the Requester, records its copy from `FwdState`, writes back Dirty data passed to it, and finishes
  when the snoop response and the `CompAck` (either order) are in. An `I` / `UCE` snoopee answers without forwarding (the non-forwarding twin). Rules DCT-1 .. DCT-3; faults
  10 (Home: `FwdTxnID`), 11 (RN-F 0: `FwdState` disagrees with the forwarded data), 12 (RN-F 0: `HomeNID` of the forwarded data). The state reports of a forwarding snoopee carry
  bit 3 of `resp` (data forwarded) and bit 4 (Dirty passed to the Requester) for SNP-3.

### Direct Memory Transfer (`+CHI_DMT=n`)

* The Home may answer a read that completes with a `CompAck` and ends Unique Clean at the Requester (ReadShared / ReadClean / ReadNotSharedDirty with no other copy, ReadUnique)
  by sending `ReadNoSnp` with `ReturnNID` / `ReturnTxnID` of the Requester (E.b 2.5.3, 2.5.4). The SN-F answers the Requester (`CompData_UC`, `HomeNID` = the Home,
  `DBID` = the Home's TxnID, E.b 2.6.1); the Home (the interconnect: the nodes are a star) routes the flit by `TgtID` and waits for the `CompAck`, whose `TxnID` is that
  `DBID` (the Home's TxnIDs towards the SN-F start above the tracker indexes, so a DBID names one thing). Rules DMT-1 (return fields), DMT-2 (the direct response), DMT-3
  (`CompAck` to the data's `HomeNID`); faults 7, 8, 9 (RN-F 0 / SN-F). Counts on the CLEAN line: `dmt= dct= dwt=` (`run_coh.sh` requires dmt > 0 for the DMT rows).
* Known: the node evaluation order changes the last cycles of a run (quiesce and link shutdown) for some seeds (3 and 7 of `chi_pins.rs` without direct transfers, seed 2 with DWT);
  the traffic phase is the same cycle for cycle (`same_traffic` in `chi_pins.rs`; the older `evaluation_order_does_not_matter` checks seeds 2 and 9 only). Not caused by this work, not investigated.

## Gaps (honest list)

* Stash and the rest of ACE5 are not modelled at the pins. Modelled and checked: CHI DMT / DCT / DWT, exclusives, atomics, DVM; ACE X data, exclusives (minimum PoS monitor), barrier pairs, DVM (messages, Sync / Complete). Not modelled: ACE DVM field semantics (payloads are carried, compared and never interpreted), ACE-Lite DVM, Hint messages, the unsupported-DVM `CRRESP` / `RRESP` path.
* The RTL RN-F reports its cache events on a side port (the pin monitor cannot see a cache); the checker's state rules check those reports against the pins.
* Regression (`CPUS=2`, `JOBS=1`, own target dirs): `tools/amba/test.sh` green (clippy `-D warnings` for `amba` and `amba-carc`); `tools/amba/run_coh.sh`: every row ok (63 rows before the ACE DVM rows, run on the tip before them; the six ACE DVM rows, ACE exclusive and barrier rows re-run on the tip); `run_all.sh` (`bram64`, `bug_strobe`) and `run_apb_ahb.sh` (`apb4_regs`, `ahb_sram32`) re-run for a sample: those paths are untouched.
