<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# CHI rule catalogue

One row per rule `amba::chi::Checker` implements. `ID` is stable; `Name` is the variant of `amba::chi::Rule`. A test
(`crates/amba/tests/chi_rules.rs`, `catalogue_matches_checker`) parses this file and fails if a row has no `Rule`, a `Rule` has no
row, or a `Rule` has no negative scenario; it prints the match counts. `Issue`: the CHI issue the rule is taken from: `pre-E` = present
before Issue E and unchanged in E.b, `E` = introduced or changed by Issue E (E.b). Everything is cited to
IHI0050 **Issue E.b** (`[E.b]`, see [README.md](README.md)); Issue G could not be obtained, so no row is from it. `Needs`: `flit` = decidable
from the flits, credits and link signals alone, `report` = needs a cache-state report (`Ev::State`). "hygiene" rows catch simulation-only defects.
The flow rules apply to the transaction subset listed in README.md section 10 (E-only requests are decoded and checked for opcodes only).

## Checked rules

| ID | Name | Issue | Needs | Source | Rule |
|----|------|-------|-------|--------|------|
| LNK-1 | NoCredit | pre-E | flit | E.b 14.2.1 | a flit is transferred on a channel with no L-credit available |
| LNK-2 | CreditOverflow | pre-E | flit | E.b 14.2.1 | a Receiver has issued more than 15 outstanding L-credits on a channel |
| LNK-3 | CreditSameCycle | pre-E | flit | E.b 14.2.1 note | an L-credit is used in the cycle in which it is received |
| LNK-4 | FlitInactive | pre-E | flit | E.b 14.5.1 Table 14-2 | a flit is transferred while the link direction is not in RUN |
| LNK-5 | CreditInactive | pre-E | flit | E.b 14.5.1 Table 14-2 | an L-credit is sent while the link direction is in STOP or ACTIVATE |
| LNK-6 | CreditLeak | pre-E | flit | E.b 14.5.1 Table 14-2, 14.2 | when a direction reaches STOP (and at `finish()` of a stopped link) the Receiver holds all its credits: every credit it issued came back by use or by a link flit |
| LNK-7 | LinkStateSeq | pre-E | flit | E.b 14.5.1 Fig 14-3, 14.1.3 | `LINKACTIVEREQ` / `LINKACTIVEACK` follow STOP -> ACTIVATE -> RUN -> DEACTIVATE -> STOP, `ACK` never leads `REQ` in activation, both low during reset |
| LNK-8 | FlitPend | E | flit | E.b 14.4 | a flit is sent in a cycle whose previous cycle did not have the channel's `FLITPEND` asserted ("asserted exactly one cycle before a flit is sent"); checked once a trace reports `FLITPEND` (`Ev::Pend`) |
| X-1 | UnknownCtl | defined here | flit | PLAN.md D4 (defined here); E.b 14.2, 14.5 | an X or Z on a link control signal (`FLITV`, `FLITPEND`, `LCRDV`, `LINKACTIVEREQ` / `ACK`) or on a field of a flit whose `FLITV` is set; the monitor reports it (`Ev::Unknown`), treats the channel as idle for the cycle and never reads the X as 0. Unknown data bits of a valid flit are carried, not an error |
| OPC-1 | ReservedOpcode | pre-E | flit | E.b Tables 13-12 .. 13-16 | a flit carries a Reserved opcode of its channel |
| REQ-1 | ReqSize | pre-E | flit | E.b Tables 4-1, 4-7, 4-13 | `Size` is 64 B for line-sized requests and at most 64 B for the partial forms |
| REQ-2 | ReqAttrs | pre-E | flit | E.b Tables 4-1, 4-7, 4-13 | `SnpAttr`, Cacheable `MemAttr`, `Order`, `ExpCompAck`, `Excl` are in the permitted set for the request opcode |
| REQ-3 | AllowRetryFirst | pre-E | flit | E.b 2.11 | the first attempt of a request has `AllowRetry` = 1 and `PCrdType` = 0 |
| REQ-4 | ResendBeforeCredit | pre-E | flit | E.b 2.11.3 | a retried request is sent before both its `RetryAck` and a `PCrdGrant` of that type were received |
| REQ-5 | ResendFields | pre-E | flit | E.b 2.11, 2.11.2 | a retried request has `AllowRetry` = 0, `PCrdType` = the RetryAck's and otherwise the fields of the original (except QoS, TgtID, TxnID) |
| REQ-6 | TxnIdBusy | pre-E | flit | E.b 2.5.2 | a request reuses a `TxnID` (per SrcID) that is still outstanding (reuse is legal after all responses or right after `RetryAck`) |
| REQ-7 | MaxOutstanding | pre-E | flit | E.b 2.11 | more than 1024 transactions outstanding for one Requester |
| REQ-8 | PCrdReturnNoCredit | pre-E | flit | E.b 2.11.1 | `PCrdReturn` of a credit type for which the Requester holds no `PCrdGrant` |
| REQ-9 | StartState | pre-E | report | E.b Tables 4-4, 4-10, 4-16; 2.11 | the requester cache state at the time a first attempt is sent is a permitted initial state of the request (a resend of a copy-back request after RetryAck is exempt: a snoop may have taken the line meanwhile, E.b 2.11) |
| RSP-1 | UnexpectedResp | pre-E | flit | E.b 2.5, 4.5 | a response or data flit whose (SrcID/TgtID, TxnID) matches no outstanding transaction |
| RSP-2 | RespNotForReq | pre-E | flit | E.b 4.5.1, 4.5.2 | the response or data opcode is not a valid message of the transaction class (read, dataless, non-copyback write, copyback write) |
| RSP-3 | DuplicateResp | pre-E | flit | E.b 4.5.1 | a second completion, a second `DBIDResp`, or a second `CompAck` for one transaction |
| RSP-4 | ReadRespState | pre-E | flit | E.b 4.5.1 Tables 4-5, 4-25 | the `Resp` of CompData / RespSepData / DataSepResp is a permitted state for the read opcode, PassDirty only where allowed, and IsShared / Unique not used for ReadNoSnp / ReadOnce* |
| RSP-5 | DatalessRespState | pre-E | flit | E.b 4.5.1 Tables 4-11, 4-26; 4.5.1 | the `Resp` of Comp is a permitted final state for CleanUnique, MakeUnique, Evict; zero for write completions |
| RSP-6 | CompAckMissing | pre-E | flit | E.b 5.1, 4.2 | a transaction with `ExpCompAck` = 1 never receives its `CompAck` (checked at `finish()`; the transaction stays outstanding) |
| RSP-7 | CompAckUnexpected | pre-E | flit | E.b 5.1 | a `CompAck` (or `NCBWrDataCompAck`) for a transaction with `ExpCompAck` = 0 |
| RSP-8 | CopyBackCombined | pre-E | flit | E.b 4.5.1 | a CopyBack request is answered with `DBIDResp` / `Comp` instead of `CompDBIDResp` |
| RSP-9 | WriteDataId | pre-E | flit | E.b 2.5.9, 4.5.2 | write data is sent before the `DBIDResp` / `CompDBIDResp`, or its `TxnID` differs from the DBID, or it is sent twice |
| RSP-10 | DbidUnique | pre-E | flit | E.b 2.5.9 | a Completer hands the same DBID to one Requester for two live write transactions |
| RSP-11 | CompDbidSame | pre-E | flit | E.b 2.5.9 | a `Comp` sent separately from `DBIDResp` for a write carries a different DBID |
| RSP-12 | WriteDataState | pre-E | flit | E.b 4.5.2 Table 4-27, Table 4-16 | the `Resp` of the write data is a row of Table 4-27 permitted for the request: WriteBackFull / WriteCleanFull `_I`, `_SC`, `_UC`, `_UD_PD`, `_SD_PD`; WriteEvictFull `_I`, `_SC`, `_UC`; non-copy-back `0b000` |
| RSP-13 | ByteEnables | pre-E | flit | E.b 4.2.3, 4.5.2 | `*Full` writes assert all byte enables (except `CopyBackWrData_I`) and `WriteDataCancel` none; no byte enable outside the data window of `Addr` and `Size` is set (E.b 2.10.3); the window is placed by the packet's `DataID` (the packet holds bytes `16 * DataID ..`, `data_bytes` wide) on every channel width. *History: before the 2026-12 fix the position of a packet was computed for a 256-bit channel* |
| RSP-14 | DataBeats | pre-E | flit | E.b 2.10.4 Table 2-15 | the data beats of a transfer have distinct, complete `DataID`s that follow the configured channel width (128 bit: `DataID` 0..=3, four packets per line; 256 bit: 0 and 2; 512 bit: 0; the other values are Reserved; a packet's `DataID` is `Addr[5:4]` of its lowest byte and lies in the Size-aligned container of `Addr`) and one `Resp`, `TxnID`, `DBID`. *History: before the 2026-12 fix the multi-packet check assumed a 256-bit channel (`DataID` even, below `2 * packets`); a 128-bit line transfer with `DataID` 1 or 3 was rejected* |
| SNP-1 | SnpRespUnexpected | pre-E | flit | E.b 4.5.3 | a `SnpResp*` (RSP or DAT) with no outstanding snoop of that `TxnID` |
| SNP-2 | SnpRespKind | pre-E | flit | E.b 4.3, 4.5.3 Tables 4-28 .. 4-31, 4.8 Tables 4-41 .. 4-45 | the snoop response form and `Resp` fit the snoop: PassDirty only with data, no data for SnpMakeInvalid / stash / SnpQuery, final state is I for the invalidating snoops, never Unique for SnpClean / SnpShared / SnpNotSharedDirty, never Dirty for SnpCleanShared |
| SNP-3 | SnpTransition | pre-E | report | E.b 4.8 Tables 4-41 .. 4-44 | the snoopee's (initial state, snoop, final state, response opcode) is a row of the table, with data for every Dirty line (except SnpMakeInvalid) |
| SNP-4 | SnpTxnIdBusy | pre-E | flit | E.b 2.5.2, 4.5.3 | a second snoop with the `TxnID` of an unanswered snoop to the same Request Node |
| ST-1 | UniqueNotExclusive | pre-E | report | E.b 4.1 | a line in a Unique state is in no other cache; a line in several caches is Shared in all |
| ST-2 | TwoDirtyOwners | pre-E | report | E.b 4.1 | at most one cache holds a line in a Dirty state (SD or UD, UDP) |
| ST-3 | ReqEndState | pre-E | report | E.b 4.2 Tables 4-5, 4-11 | at completion of a transaction the requester's reported state is a permitted final state of the request, given the response |
| DMT-1 | RetFields | pre-E | flit | E.b 2.5.3, 2.5.4 | `ReturnNID` / `ReturnTxnID` are zero in every request except `ReadNoSnp`, a `WriteNoSnp*` with `DoDWT` and the atomics from Home to Subordinate; there they name the Home (the request's own SrcID / TxnID) or an original Requester whose request is outstanding at another link, and a non-store atomic names the Home |
| DMT-2 | DirectIds | pre-E | flit | E.b 2.6.1 Figure 2-23, Table 3-1, 4.7.1 (Table 4-33 note) | a response the Subordinate sends to the `ReturnNID` of a request (Direct Memory Transfer): SrcID is the Subordinate the request went to, `HomeNID` is the request's SrcID, `DBID` is the request's TxnID, and `CompData` carries `Resp` UC |
| DMT-3 | CompAckTarget | pre-E | flit | E.b 2.6.1, Table 3-1 | the `CompAck` of a read is sent to the `HomeNID` of the data it acknowledges (also when the data came directly from the Subordinate) |
| DCT-1 | FwdSnoopFields | pre-E | flit | E.b 2.6.1 Figure 2-25, 4.3, 4.8.3 (SnpUniqueFwd), Table 4-24 | a Forwarding snoop names, by `FwdNID` / `FwdTxnID`, an outstanding read of another Request Node (not exclusive) and is the only Forwarding snoop of that read; a non-forwarding snoop has both fields zero; `SnpUniqueFwd` has `RetToSrc` 0 |
| DCT-2 | FwdDataIds | pre-E | flit | E.b 2.6.1 Figure 2-25, Table 3-1 | the `CompData` a snooped RN-F sends the Requester has `TgtID` / `TxnID` = the snoop's `FwdNID` / `FwdTxnID`, `HomeNID` = the snoop's `SrcID`, `DBID` = the snoop's `TxnID` (the snoop names it), two beats with one `Resp` |
| DCT-3 | FwdRespRow | pre-E | flit | E.b 4.5.3 Tables 4-29, 4-31, 4.8.3 Tables 4-53, 4-54, 13.10.45 | a `SnpResp*Fwded` / `SnpRespData*Fwded` answers a Forwarding snoop only, its (`Resp`, `FwdState`) is a row of the tables for that snoop, and its `FwdState` equals the `Resp` (state and PassDirty) of the `CompData` the snoopee forwarded |
| DWT-1 | DwtResponses | pre-E | flit | E.b 2.3.2 (Immediate Write, DWT), 13.10.24 Table 13-21, Table 3-1 | a write with `DoDWT` = 1 (the `SnpAttr` bit of a Home to Subordinate `WriteNoSnp*`) names the Home or the original Requester in `ReturnNID` / `ReturnTxnID` and is answered with a `DBIDResp` to them and a separate `Comp` to the Home, never with a `CompDBIDResp` |
| DWT-2 | WriteDataTarget | pre-E | flit | E.b Table 3-1 (WriteData), 2.6.2 | write data is sent to the node that sent the `DBIDResp` / `CompDBIDResp` (its `SrcID`): the Subordinate in a Direct Write-data Transfer, the Home otherwise |
| EXC-1 | ExclOkay | pre-E | flit | E.b 6.3.1, 13.10.47 | `RespErr` Exclusive Okay is only given in a response to a request with `Excl` set |
| EXC-2 | ExclDirect | pre-E | flit | E.b 6.3.1 | the data of an Exclusive read that does not fail is not sent directly: no DMT (the Subordinate answering the Requester) and no DCT (a Forwarding snoop) |
| ATM-1 | AtomicReq | pre-E | flit | E.b 2.10.5 Table 2-16, 4.2.5 | an atomic request has `Size` 1, 2, 4 or 8 bytes (AtomicCompare: 2 .. 32), an address aligned to the data size (AtomicCompare: to half of `Size`, the compare value) and `ExpCompAck` 0 |
| ATM-2 | AtomicResp | pre-E | flit | E.b 2.3.3, 4.2.5, 4.7.4 Table 4-40 | AtomicStore completes with `Comp` / `CompDBIDResp`, AtomicLoad / Swap / Compare with a single `CompData_I` carrying the original value (AtomicCompare: half of `Size`), `DataID` and byte enables of exactly that value at its address (the packet of the configured channel width that holds the value's bytes) |
| ATM-3 | AtomicData | pre-E | flit | E.b 2.10.5, 4.2.5 | the `NonCopyBackWrData` of an atomic has byte enables on exactly its outbound window (`Size` bytes aligned to `Size`) in the packet (`DataID`) of the configured channel width the address selects |
| DVM-1 | DvmReq | pre-E | flit | E.b 8.1, Tables 8-1, 8-2, 8.2.2 Table 8-8 | a DVMOp request is 8 bytes with `Addr[3]` = 0, a defined type in `Addr[13:11]` (0 .. 4), `ExpCompAck` / `Excl` / `MemAttr` zero; its write data is one packet, `DataID` 0, only `BE[7:0]` |
| DVM-2 | DvmSnoop | pre-E | flit | E.b 8.1.1, 8.1.3, Table 8-3, 8.2.2 Table 8-8 | a SnpDVMOp is two parts with the same `TxnID` (`Addr[0]` = flit address bit 3 tells them apart, neither twice), `RetToSrc` / `DoNotGoToSD` zero, each part exactly what E.b Table 8-8 makes of the request address and write data (`Snp.Addr[x]` per row, Range in `FwdNID[0]` of part 1, Num[4:0] in `FwdNID` of part 2 (Table 8-9), VMID[15:8] in `VMIDExt` = `FwdTxnID[7:0]` of part 1, all unused bits zero), sent for a DVMOp whose data the Miscellaneous Node holds. *History: before the 2026-12 fix the model packed the request address and data its own way (part flag in `Snp.Addr[0]` was right, the rest was not Table 8-8)* |
| DVM-3 | DvmSnoopResp | pre-E | flit | E.b 8.1.1, 8.1.3, Table 8-5 | the recipient of a SnpDVMOp answers once with `SnpResp` (RSP) `Resp` I, after both parts arrived |
| DVM-4 | DvmSyncOrder | pre-E | flit | E.b 8.1.2 | a DVMOp(Sync) is sent only after every earlier DVMOp of the Requester got its `Comp` |
| DVM-5 | DvmCompOrder | pre-E | flit | E.b 8.1.1, 8.1.2 | the `Comp` of a DVMOp(Sync) is sent after every recipient of its SnpDVMOp answered, and (when the Request Nodes that receive DVM snoops are configured) after all of them were snooped |
| SYS-1 | OutstandingAtEnd | pre-E | flit | hygiene | at `finish()` a request, snoop, write-data or credit-return is still outstanding |

## Not passively checkable (or not checked)

| ID | Statement | Source | Why not checked |
|----|-----------|--------|-----------------|
| NC-1 | transaction ordering between requests of one Requester (Order, ReadReceipt, request order endpoint order), `DBIDRespOrd` | E.b 2.8 | gap: needs per-address completion order semantics; the models do not reorder requests with Order set |
| NC-2 | hazard handling at the Requester (snoop between request and completion, 4.11, 5.6) | E.b 4.11 | behavioural; the cache-state reports (REQ-9, SNP-3, ST-3) catch the resulting illegal states |
| NC-3 | exclusive access monitors and the pairing of an Exclusive Load with its Exclusive Store, the LP exclusive monitor, `ReadNoSnp` / `WriteNoSnp` / `MakeReadUnique` / `ReadPreferUnique` exclusives | E.b 6 | the pass / fail of an Exclusive CleanUnique depends on the Home's monitor state: it is checked by the exclusive scoreboard in the monitor (reservations rebuilt from the first response of every request at the pins, `exclusive monitor:` lines), not by a checker rule; the non-snoopable and E-only exclusives are not modelled |
| NC-4 | cache stashing, DataPull, StashOnce, Write*Stash | E.b 5.5, 7 | gap: not modelled |
| NC-5 | DVM payload field semantics (TLBI VA / ASID / VMID, range, level hints, DVM domain in `SnpAttr`, `SnpDVMOp` Range / Num in `FwdNID`), the DVMv7 / DVMv8 conversions, early `Comp` for non-Sync DVMOps and its ordering against a later Sync, the resource accounting of the recipients (E.b 8.1.3) | E.b 8 | the payload is carried and compared bit for bit between request, data and snoops (DVM-2) but not interpreted; the Home waits for every SnpResp before it sends any Comp |
| NC-6 | Combined Writes with `DoDWT`, `DoDWT` with `TagOp`, DWT of partial writes (the Home merges them itself); forwarding snoops other than `SnpSharedFwd` / `SnpUniqueFwd` (`SnpCleanFwd`, `SnpNotSharedDirtyFwd`, `SnpOnceFwd` are accepted and their responses only partly checked) | E.b 2.5.3, 2.5.4, 4.8.3, 5 | gap: DMT is checked by DMT-1 .. DMT-3, DCT by DCT-1 .. DCT-3, full-line DWT by DWT-1, DWT-2 |
| NC-7 | errors, poison, data check, parity (`RespErr`, `Poison`, `DataCheck`) | E.b 9 | gap: not modelled |
| NC-8 | QoS value use, MPAM, trace tag, CBusy, SLC replacement hint | E.b 10, 11 | implementation defined or performance only |
| NC-9 | memory tagging (`TagOp`, `TagMatch`, TagGroupID) | E.b 12 | gap: E-only feature, not modelled |
| NC-10 | Combined Write requests with CMO, persistent CMO flows, WriteEvictOrEvict, ReadPreferUnique, MakeReadUnique, WriteUnique/NoSnp Zero | E.b 4.2.4, 4.2.1 | gap: E-only requests are not modelled; their opcodes are decoded by OPC-1 only |
| NC-11 | atomic operator semantics (ADD, CLR, EOR, SET, SMAX, SMIN, UMAX, UMIN, swap, compare), big-endian atomics, tags | E.b 4.2.5, 5.4 | the value an atomic returns and the line it leaves are computed from the golden line by the exclusive / atomic scoreboard (`atomic returned value:` lines, `ChiMon`); the checker does not evaluate operators; Endian = 0 only |
| NC-12 | the snoop type chosen for a request is one of the permitted alternatives (Table 4-24) | E.b 4.4.2 | needs the request-snoop association inside the Home; the system scoreboard catches a missing snoop |
| NC-13 | `LinkActive` interaction between the Tx and Rx handshake pairs, low power and clock gating, System Coherency Interface | E.b 14.3 - 14.7, 15 | gap: only the single-direction handshake and credit rules of section 8 are checked |
