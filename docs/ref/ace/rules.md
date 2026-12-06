<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ACE rule catalogue

One row per rule `amba::ace::Checker` implements. `ID` is stable; `Name` is the variant of `amba::ace::Rule`. A test
(`crates/amba/tests/ace_rules.rs`, `catalogue_matches_checker`) parses this file and fails if a row has no `Rule`, a `Rule` has no
row, or a `Rule` has no negative scenario; it prints the match counts. `Class`: `ACE` = full ACE interface, `Lite` = ACE-Lite,
`5L` = ACE5-Lite, `all`. `Needs`: `bus` = decidable from the handshakes alone (the possible-state set the checker maintains per
manager and line counts as bus evidence), `report` = needs the model's / monitor's state report (`Ev::Trans`). Sources: see
[README.md](README.md): `H` = IHI0022 Issue H.c (Part D = ACE, Part F = ACE5), `E` = Issue E (same tables, Part C), `L` = Issue L.
The tables were spot-compared between `H` and `E` (they agree; the chapter 3 numbers differ by one from Table C3-11 on, see README.md); both numbers are given where a table is cited. "hygiene" rows catch
simulation-only defects.

## Checked rules

| ID | Name | Class | Needs | Source | Rule |
|----|------|-------|-------|--------|------|
| REQ-1 | ReadCombReserved | all | bus | H D3.1.3 Table D3-7; E C3-7 | an `ARBAR[0]` / `ARDOMAIN` / `ARSNOOP` combination not listed in the read table is Reserved |
| REQ-2 | WriteCombReserved | all | bus | H D3.1.3 Table D3-8; E C3-8 | an `AWBAR[0]` / `AWDOMAIN` / `AWSNOOP` combination not listed in the write table is Reserved |
| REQ-3 | DomainVsMemType | all | bus | H D3.1.1 Tables D3-2, D3-3; E C3.1.1 | a Device access (`AxCACHE[1]=0`) uses System, a Cacheable access (`AxCACHE[3:2]!=0`) never uses System |
| REQ-4 | LineShape | ACE, 5L | bus | H D3.1.5, D3.1.6 Table D3-10; E C3-10, C3-11 | cache-line-size transactions have `LEN` in 1,2,4,8,16, `SIZE` = bus width, are not FIXED, INCR is line aligned, WRAP is size aligned |
| REQ-5 | LineAttrs | ACE, 5L | bus | H D3.1.6 Table D3-10; E C3-11 | cache-line-size transactions are Modifiable, normal (`AxBAR[0]=0`), use Inner or Outer (CleanShared, CleanInvalid, MakeInvalid, WriteEvict also Non-shareable) and `AxLOCK=0` except for ReadClean, ReadShared, CleanUnique |
| REQ-6 | OnceUniqueAttrs | all | bus | H D3.1.6 Table D3-11; E C3-12 | ReadOnce and WriteUnique are INCR or WRAP, Modifiable, normal access and use Inner or Outer |
| REQ-7 | WbWithinLine | ACE | bus | H D3.1.6 Table D3-12; E C3-13 | WriteBack and WriteClean are not FIXED, stay inside one cache line, use a legal WRAP, are Modifiable, normal, never System |
| REQ-8 | BarrierFields | all | bus | H D3.1.6 Table D3-13; E C3-14 | a barrier has address 0, INCR, `LEN` 0, `SIZE` = bus width, Normal Non-cacheable, `AxLOCK` normal, `AxSNOOP` 0 |
| REQ-9 | AwUniqueValue | ACE | bus | H D3.1.4 Table D3-9; E C3-9 | `AWUNIQUE` is asserted for WriteEvict and deasserted for WriteClean |
| LITE-1 | LiteTxnSubset | Lite, 5L | bus | H D11.2 Tables D11-1, D11-2; E C11-1, C11-2 | an ACE-Lite interface issues only ReadNoSnoop, ReadOnce, CleanShared, CleanInvalid, MakeInvalid, barriers (reads) and WriteNoSnoop, WriteUnique, WriteLineUnique, barriers (writes) |
| LITE-2 | LiteRespBits | Lite, 5L | bus | H D11.1; E C11.1 | `RRESP[3:2]` is zero on an ACE-Lite interface (no additional response bits) |
| RSP-1 | RespCombo | ACE | bus | H D3.2.1 Table D3-15, D6.4 Table D6-2; E C3-16, C6-2 | the (IsShared, PassDirty) pair of the read response is one of the permitted pairs of the request |
| RSP-2 | RespBurstConst | ACE | bus | H D3.2.1; E C3.2.1 | `RRESP[3:2]` is the same in every transfer of a burst |
| RSP-3 | NoDataSingleBeat | all | bus | H D3.2.1; E C3.2.1 | CleanUnique, MakeUnique, CleanShared, CleanInvalid, MakeInvalid, barrier and DVM complete in one R transfer with `RLAST` |
| RSP-4 | ExokayKind | all | bus | H D3.2.1, D3.4; E C3.2, C3.4 | `EXOKAY` is returned only for ReadNoSnoop, ReadClean, ReadShared, CleanUnique reads and WriteNoSnoop writes |
| EXC-1 | ExokayNeedsLock | ACE | bus | H A7.2.3, D9.2.1, D9.3; E C9.3 | an `EXOKAY` response (`RRESP[1:0]` / `BRESP`) is only given to a transaction with `ARLOCK` / `AWLOCK` asserted |
| EXC-2 | PosMonitor | ACE | bus | H D9.3.1, D9.3.4; E C9.3.1 | the Exclusive CleanUnique (`ARLOCK`) of a Manager passes (EXOKAY) iff its Exclusive sequence is registered at the minimum PoS exclusive monitor and no other Manager's Exclusive Store passed since; an Exclusive Load (ReadClean / ReadShared with `ARLOCK`) registers the Manager, a failed attempt registers it too, a pass resets every other registration |
| DVM-1 | DvmFields | ACE | bus | H D13.2.3 Table D13-2, D13.3.5 Table D13-10; E C12.2.3 | a DVM message / Complete on AR is one INCR beat of the bus width, Modifiable Non-cacheable (`ARCACHE` 0b0010), `ARLOCK` and `ARBAR[0]` zero, a DVM Complete (also on AC) has address 0, a message has a defined type in `ARADDR[14:12]` |
| DVM-2 | DvmTwoPart | ACE | bus | H D13.2.1, D13.2.4; E C12.2.1 | a first part (`ARADDR[0]` set) is followed on AR at once by a second DVM message part with the same ID, nothing in between |
| DVM-3 | DvmDistribution | ACE | bus | H D13.2.1 steps 2-3, D13.2.2 step 2; E C12.2.1 | a DVM message on AC belongs to a request of another Manager, carries its payload and is not sent back to its originator, once per recipient |
| DVM-4 | DvmCollect | ACE | bus | H D13.2.1 steps 4-5, D13.2.5; E C12.2.1 | the R response of a DVM message is given after every other ACE Manager saw it on AC and answered on CR |
| DVM-5 | DvmSyncComplete | ACE | bus | H D13.2.2 steps 5-7; E C12.2.2 | a recipient of a DVM Sync issues its DVM Complete after the Sync's AC handshake at it, and the interconnect sends the DVM Complete to the initiator only after the DVM Complete of every recipient, and to no Manager that has no Sync in progress (a DVM Complete names no Sync, E C12.2: a recipient only counts the Completes it owes, so the Completes of one Manager are matched to the Syncs in the order they reached that Manager on AC, whatever Syncs of other initiators overlap). A Sync with no participating component (no other ACE manager) is known from its request and owes its initiator a Complete at once (H D13.2.2 step 7: "from each participating component" holds for the empty set). *History: before the 2026-12 fix the Completes of a Manager were matched to the Syncs in the order the Syncs were first seen, which reported a legal Complete of a Manager with two Syncs in flight (and the interconnect completed a Sync before one of its recipients had, `PinFault::DvmSyncAttribution`); and a Sync was recorded only by an AC handshake at a recipient, so that Complete was reported as `DVM Complete on AC for no DVM Sync` (97 false violations at seed 0 with one manager)* |
| ACK-1 | RackTiming | ACE | bus | H D3.3 Table D3-16; E C3.3 | `RACK` is not asserted before the cycle after the handshake of the last read data transfer |
| ACK-2 | WackTiming | ACE | bus | H D3.5 Table D3-17; E C3.5 | `WACK` is not asserted before the cycle after the write response handshake |
| ACK-3 | AckUnexpected | ACE | bus | H D3.3, D3.5, D6.2.1; E C6.2.1 | `RACK` / `WACK` with no completed read / write awaiting acknowledge |
| ACK-4 | AckMissing | ACE | bus | H D6.2.1; E C6.2.1 | every read and write (all types, barriers included) is acknowledged: a response without `RACK` / `WACK` by `finish()` |
| SNP-1 | AcReserved | ACE | bus | H D3.6.2 Table D3-19; E C3-20 | `ACSNOOP` carries an encoding not in the snoop table (Reserved) |
| SNP-2 | SnoopBeforeAck | ACE | bus | H D6.2; E C6.2 | no snoop to a manager for a line between that manager's response to a Coherent / cache-maintenance transaction on the line and its `RACK` / `WACK` |
| SNP-3 | ResponseBeforeCr | ACE | bus | H D6.2; E C6.2 | no response to a Coherent / cache-maintenance transaction to a manager while a snoop to the same line awaits its `CRRESP` |
| SNP-4 | CrUnexpected | ACE | bus | H D3.7, D3.9; E C3.7, C3.9 | `CRRESP` with no outstanding snoop (each snoop gets exactly one response, in order; the response follows the AC handshake) |
| SNP-5 | CrCombo | ACE | bus | H D3.7 Table D3-22, D5.3; E C3-23 | the `CRRESP` bits are a permitted response for the snoop type: PassDirty needs DataTransfer, IsShared LOW for ReadUnique / CleanInvalid / MakeInvalid, the row of Table D3-22 is not `No` |
| SNP-6 | CdMismatch | ACE | bus | H D3.8, D5.2.1; E C3.8 | CD data is sent iff `CRRESP[0]` (DataTransfer) is set, and not before the AC handshake |
| SNP-7 | CdBeats | ACE | bus | H D3.8; E C3.8 | a snoop data burst has one beat per bus word of the line with `CDLAST` on the last beat only |
| SNP-8 | DirtyNoData | ACE | bus | H D5.2 Table D5-3; E C5-3 | a snoop other than MakeInvalid to a line that can only be Dirty returns data (DataTransfer set) |
| SNP-9 | WasUniqueBad | ACE | bus, report | H D3.7, D5.2.4; E C3.7, C5.2.4 | WasUnique is set only when the snooped line was Unique and no other manager holds a copy |
| ST-1 | WbFromClean | ACE | bus | H D4.3.3, Tables D4-24, D4-26; E C4.3.3 | WriteBack / WriteClean only from a line that can be Dirty |
| ST-2 | EvictStart | ACE | bus | H Tables D4-28, D4-29; E C4-28, C4-29 | WriteEvict only from a line that can be UniqueClean, Evict only from UC or SC |
| ST-3 | CmoStart | ACE | bus | H D4.3.4; E C4.3.4 | CleanShared is not issued from a line that is certainly Dirty; CleanInvalid and MakeInvalid are not issued from a line that is certainly valid |
| ST-4 | WriteUniqueStart | ACE | bus | H Tables D4-22, D4-23; E C4-22, C4-23 | WriteUnique / WriteLineUnique start only from I, UC or SC |
| ST-5 | RespVsState | ACE | bus | H D5.2, Table D5-5; E C5-5 | the snoop response bits fit some state the line may be in: PassDirty only from a line that can be Dirty, IsShared set only if a valid end state exists (no response that fits none of Table D5-5 for the possible states) |
| ST-6 | ReadEndState | ACE | report | H Tables D4-1 .. D4-19; E C4 | after a read-channel transaction the reported end state is a legal end state for (transaction, start state, IsShared / PassDirty, snoop filter configuration) |
| ST-7 | SnoopEndState | ACE | report | H Tables D5-4, D5-5, D5-7 .. D5-12; E C5 | the reported snoop transition is a permitted (initial, end) pair for the snoop type and the CRRESP IsShared / PassDirty are those of Table D5-5 |
| ST-8 | WriteEndState | ACE | report | H Tables D4-20 .. D4-29; E C4 | after a write-channel transaction the reported end state is a legal end state |
| ST-9 | ReportMismatch | ACE | bus, report | H D4.4; E C4.4 | the reported start state is one of the states the bus evidence allows |
| ST-10 | UniqueNotExclusive | ACE | report | H D1.2.3 cache state rules; E C1.2.3 | a line in a Unique state is in no other cache; a line in several caches is Shared in all |
| ST-11 | TwoDirtyOwners | ACE | report | H D1.2.3; E C1.2.3 | at most one cache holds a line in a Dirty state |
| ST-12 | LocalTransition | ACE | report | H D4.3, D5.2; E C4.3, C5.2 | a state change with no transaction behind it is one of: store UC -> UD, none otherwise (silent drop only if no snoop filter) |
| BAR-1 | PairOrder | ACE, Lite | bus | H D8.4.1; E C8.4.1 | read and write barriers are issued in the same sequence on AR and AW (pairs match one to one in order) |
| BAR-2 | PairFields | ACE, Lite | bus | H D8.4.1; E C8.4.1 | both transactions of a barrier pair have the same `AxID`, `AxBAR`, `AxDOMAIN`, `AxPROT` |
| BAR-3 | IdReuse | ACE, Lite | bus | H D8.4.1; E C8.4.1 | a barrier ID is not used by a non-barrier transaction that is still outstanding (and the reverse) |
| A5L-1 | InnerDeprecated | 5L | bus | H F5.1 Table F5-1 | an ACE5 / ACE5-Lite interface does not use `AxDOMAIN` Inner Shareable (`01`) |
| A5L-2 | BarrierNotSupported | 5L | bus | H F5.2; L Barrier_Transactions | an ACE5 / ACE5-Lite interface without `Barrier_Transactions` issues no barrier |
| A5L-3 | StashShape | 5L | bus | H E1.2.2 Table E1-4; L A7.2 | stash transactions use the permitted `AWSNOOP` / domain: WriteUnique*Stash 01 or 10, StashOnce* 00, 01, 10, `AWBAR[0]=0`, `AWCACHE[1]=1`, full / StashOnce are cache-line sized |
| X-1 | UnknownCtl | all | bus | PLAN.md D4 (defined here); H A3.2.1 | an X or Z on a `*VALID` / `*READY` / `RACK` / `WACK` signal, or on a control field of a channel whose valid is set (data fields are carried, not an error): the monitor reports it and treats the channel as idle for the cycle, never as 0 |
| SYS-1 | OutstandingAtEnd | all | bus | hygiene | at `finish()` a request, snoop, or barrier is still outstanding |

## Not passively checkable (or not checked)

| ID | Statement | Source | Why not checked |
|----|-----------|--------|-----------------|
| NC-1 | interconnect must snoop all caches that can hold the line until a copy is obtained / WasUnique / all snooped | H D6.3 Table D6-1 | needs the sharer set (an interconnect-internal fact); the system model's single-writer / data scoreboard catches the missing snoop |
| NC-2 | a manager with a snoop in progress must not wait for its own WriteUnique / WriteLineUnique | H D5.2.5; E C5.2.5 | a liveness property of the manager; seen as a timeout, not as a pin rule |
| NC-3 | a store after CleanUnique completes atomically with the response | H D4.6.1 | internal action of the manager |
| NC-4 | DVM message field semantics (VA / VMID / ASID, ranges, DVMv7 / DVMv8 conversion), Hint messages, the CRRESP `0b00010` (unsupported) path and the matching `RRESP` `0b0010`, Coherency Connection opt-in, ACE5-LiteDVM | H D13.3 - D13.10 | the payload is carried and compared bit for bit between AR and AC (DVM-3) but not interpreted; every recipient answers `CRRESP` 0 |
| NC-5 | the Manager exclusive monitor, the address-comparing PoS monitors, a PoS monitor that delays registration until outstanding Exclusive Stores are acknowledged, exclusive WriteNoSnoop / ReadNoSnoop (the AXI exclusive checker) | H D9.2, D9.3.2 | EXC-2 encodes the minimum PoS monitor of D9.3.1 (registration at receipt): an interconnect that holds registrations back may fail a store the rule expects to pass; the Manager monitor lives in the Manager, its effect is visible as which stores are issued |
| NC-6 | external snoop filter allocation / eviction notification (Evict is mandatory for clean drops) | H D10 | the filter lives in the interconnect; with `snoop_filter` set, ST-6 / ST-8 enforce that clean lines are not dropped silently |
| NC-7 | after a barrier, later transactions are not issued before both barrier responses | H D8.4.1 | needs the manager's program order; BAR-1..3 check the pair mechanics |
| NC-8 | the snoop actually used is one of the permitted alternatives of the initiating transaction (Table D6-1) | H D6.3 | needs the initiator-snoop association inside the interconnect |
| NC-9 | speculative reads and the CleanUnique snoop-filter allocation awareness | H D4.6.1 | a manager policy; not visible as a violation |
| NC-10 | ACE5 cache stash targeting, `AWSTASHNID` consistency and Data Pull | H E1.2 | gap: stash signal groups are not modelled |
