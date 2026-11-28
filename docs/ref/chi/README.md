<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AMBA CHI reference (extracted from the Arm specification)

The cited extraction the `amba::chi` checker and the CHI coherent-system models are written from. Text is paraphrased from the
specification (no copied passages or figures); every statement carries a source tag.

## Source (local copy in `/mnt/ssd/carc-models-specs/amba/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[E.b]` | AMBA 5 CHI Architecture Specification, ARM IHI 0050 **Issue E.b** (16 Aug 2021; the fifth public release). Section and table numbers are this issue's (`4.7`, `Table 4-41`, `13.10`). | `IHI0050Eb.pdf` (downloaded from documentation-service.arm.com) |

Issue E.b is **not** the newest issue: Arm lists Issue G (28 Oct 2024) on its AMBA page, but the Issue G PDF could not be fetched
(bounded attempt: the developer.arm.com page is script rendered, a web search found no direct PDF URL), so everything here is E.b. Rules
introduced by Issue E (and absent before) are marked `E+` in rules.md: the specification marks as new in Issue E ReadPreferUnique,
MakeReadUnique, StashOnceSep*, WriteEvictOrEvict, WriteNoSnpZero, WriteUniqueZero, Combined Write requests, DBIDRespOrd, TagMatch, StashDone,
CompStashDone, CompCMO, and the snoops SnpPreferUnique(Fwd), SnpQuery (notes under Tables 13-12, 13-14, 13-15). Rules for the Issue G
additions cannot be given. The models here use the pre-E subset of opcodes.

## 1. Nodes and topology (E.b 1.2-1.6, 3)

| Node | Role |
|------|------|
| RN-F | fully coherent Request Node: cache, receives snoops |
| RN-D | I/O coherent Request Node that also receives DVM snoops (no cache) |
| RN-I | I/O coherent Request Node: no cache, no snoops, no DVM snoops |
| HN-F | Home Node for Snoopable regions: point of coherence / serialisation, sends snoops, may hold SLC and a snoop filter or directory |
| HN-I | Home Node for Non-snoopable (I/O) regions |
| SN-F / SN-I | Subordinate Nodes: normal memory / peripherals |

Requests go RN -> HN (TgtID by the system address map), Home -> SN for memory; responses are routed by SrcID / ReturnNID / HomeNID /
FwdNID (Table 3-1). A snoop carries no target ID (IMPLEMENTATION DEFINED routing).

## 2. Channels and flit fields (E.b 2.1, 13.4, 13.8-13.10)

| Channel | Direction (RN view) | Content |
|---------|---------------------|---------|
| REQ | RN -> HN, HN -> SN | requests (Table 13-6): QoS, TgtID, SrcID, TxnID, ReturnNID, StashNID, ReturnTxnID, Opcode[6:0], Size, Addr, NS, LikelyShared, AllowRetry, Order, PCrdType, MemAttr, SnpAttr, DoDWT, LPID, PGroupID, Excl, ExpCompAck, TagOp, TraceTag |
| RSP | both | responses without data (Table 13-7): TgtID, SrcID, TxnID, Opcode[4:0], RespErr, Resp[2:0], FwdState, DataPull, DBID, PCrdType, ... |
| SNP | HN -> RN | snoops (Table 13-8): SrcID, TxnID, FwdNID, FwdTxnID, Opcode[4:0], Addr[.. :3], NS, DoNotGoToSD, RetToSrc, TraceTag |
| DAT | both | data (Table 13-9): TgtID, SrcID, TxnID, HomeNID, Opcode[3:0], RespErr, Resp[2:0], DataID, CCID, DBID, BE, Data, ... |

`Size` encodes 1 .. 64 bytes (`0b110` = 64). `Order[1:0]` (Table 13-23): `00` none, `01` request accepted (HN to SN only), `10` Request Order / Ordered Write Observation (RN to HN), `11` Endpoint Order.
`MemAttr[3:0]` = {Allocate, Cacheable, Device, EWA} per `ACDE` in the attribute tables; `SnpAttr` 1 = Snoopable.

### Opcodes (Tables 13-12 .. 13-16)

REQ `Opcode[6:0]` (bit 6 = 0 shown; E+ names with bit 6 = 1 omitted):
`0x00` ReqLCrdReturn, `0x01` ReadShared, `0x02` ReadClean, `0x03` ReadOnce, `0x04` ReadNoSnp, `0x05` PCrdReturn, `0x07` ReadUnique,
`0x08` CleanShared, `0x09` CleanInvalid, `0x0A` MakeInvalid, `0x0B` CleanUnique, `0x0C` MakeUnique, `0x0D` Evict, `0x11` ReadNoSnpSep,
`0x13` CleanSharedPersistSep, `0x14` DVMOp, `0x15` WriteEvictFull, `0x17` WriteCleanFull, `0x18` WriteUniquePtl, `0x19` WriteUniqueFull,
`0x1A` WriteBackPtl, `0x1B` WriteBackFull, `0x1C` WriteNoSnpPtl, `0x1D` WriteNoSnpFull, `0x20` WriteUniqueFullStash, `0x21` WriteUniquePtlStash,
`0x22` StashOnceShared, `0x23` StashOnceUnique, `0x24` ReadOnceCleanInvalid, `0x25` ReadOnceMakeInvalid, `0x26` ReadNotSharedDirty,
`0x27` CleanSharedPersist, `0x28-0x2F` AtomicStore, `0x30-0x37` AtomicLoad, `0x38` AtomicSwap, `0x39` AtomicCompare, `0x3A` PrefetchTgt;
E+ with bit 6: `0x41` MakeReadUnique, `0x42` WriteEvictOrEvict, `0x43` WriteUniqueZero, `0x44` WriteNoSnpZero, `0x4C` ReadPreferUnique.

RSP `Opcode[4:0]`: `0x0` RespLCrdReturn, `0x1` SnpResp, `0x2` CompAck, `0x3` RetryAck, `0x4` Comp, `0x5` CompDBIDResp, `0x6` DBIDResp,
`0x7` PCrdGrant, `0x8` ReadReceipt, `0x9` SnpRespFwded, `0xA` TagMatch (E+), `0xB` RespSepData, `0xC` Persist, `0xD` CompPersist, `0xE` DBIDRespOrd (E+),
`0x10` StashDone, `0x11` CompStashDone, `0x14` CompCMO.

SNP `Opcode[4:0]`: `0x0` SnpLCrdReturn, `0x1` SnpShared, `0x2` SnpClean, `0x3` SnpOnce, `0x4` SnpNotSharedDirty, `0x5` SnpUniqueStash, `0x6` SnpMakeInvalidStash,
`0x7` SnpUnique, `0x8` SnpCleanShared, `0x9` SnpCleanInvalid, `0xA` SnpMakeInvalid, `0xB` SnpStashUnique, `0xC` SnpStashShared, `0xD` SnpDVMOp,
`0x10` SnpQuery (E+), `0x11` SnpSharedFwd, `0x12` SnpCleanFwd, `0x13` SnpOnceFwd, `0x14` SnpNotSharedDirtyFwd, `0x15` SnpPreferUnique (E+), `0x16` SnpPreferUniqueFwd (E+), `0x17` SnpUniqueFwd.

DAT `Opcode[3:0]`: `0x0` DataLCrdReturn, `0x1` SnpRespData, `0x2` CopyBackWrData, `0x3` NonCopyBackWrData, `0x4` CompData, `0x5` SnpRespDataPtl,
`0x6` SnpRespDataFwded, `0x7` WriteDataCancel, `0xB` DataSepResp, `0xC` NCBWrDataCompAck.

An opcode of a channel not in these lists is Reserved. A flit whose opcode is `*LCrdReturn` (zero) is a Link flit: it carries no protocol
content and returns one L-credit (13.11).

## 3. Cache states (E.b 4.1)

I; UC (unique clean); UCE (unique clean empty: owned, no valid data); UD (unique dirty); UDP (unique dirty partial: owned, some bytes
valid, must be merged on eviction); SC (shared clean: not responsible for memory); SD (shared dirty). A cache may implement a subset.
Unique states: only this cache has the line, store without notification. UCE / UDP never return data to Home or forward it. UD and SD must
be returned to Home when a snoop requests data; SC returns data on a snoop only if `RetToSrc` is set.

## 4. Requests (E.b 4.2)

Initial states at the Requester (Tables 4-4, 4-10, 4-16; `Y` permitted):

| Request | UD | UC | SD | SC | I | UDP | UCE |
|---------|----|----|----|----|---|-----|-----|
| ReadNoSnp | | | | | Y | | |
| ReadOnce, ReadOnceCleanInvalid, ReadOnceMakeInvalid | | | | | Y | | Y |
| ReadClean, ReadUnique | Y | Y | Y | Y | Y | Y | Y |
| ReadNotSharedDirty, ReadShared | | | | | Y | | Y |
| ReadPreferUnique (E+) | | | Y | Y | Y | | Y |
| MakeReadUnique (E+) | | | Y | Y | | | |
| CleanUnique | Y | Y | Y | Y | Y | | Y |
| MakeUnique | | Y | Y | Y | Y | | Y |
| Evict, StashOnce* | | | | | Y | | |
| CleanShared*, CleanSharedPersist* | | Y | | Y | Y | | |
| CleanInvalid, MakeInvalid | | | | | Y | | |
| WriteNoSnp*, WriteUnique* (incl. Stash) | | | | | Y | | |
| WriteBackFull, WriteCleanFull | Y | | Y | | | | |
| WriteBackPtl | | | | | | Y | |
| WriteEvictFull | | Y | | | | | |
| WriteEvictOrEvict (E+) | | Y | | Y | | | |

Permitted final Requester states (Tables 4-5, 4-11, 4-26 text): ReadNoSnp, ReadOnce* -> I; ReadClean -> UC, SC; ReadNotSharedDirty -> UD, UC,
SC; ReadShared -> UD, UC, SD, SC; ReadUnique -> UD, UC; MakeReadUnique -> UD, UC (non-exclusive); CleanUnique -> UD, UC, UCE; MakeUnique
-> UD; Evict, StashOnce* -> I; CleanShared* -> UC, SC, I (unchanged state); CleanInvalid, MakeInvalid -> I; every Write -> I except
WriteCleanFull -> UC or SC (I when a snoop took the line first and the data is sent as `CopyBackWrData_I`, E.b 2.11 / 4.5.2). Evict is sent only from I: the
Requester drops the line first (Table 4-10). Peer states at completion (Tables 4-6, 4-12): ReadClean / NotSharedDirty / Shared / PreferUnique leave peers in SD, SC or I;
ReadUnique, MakeReadUnique, CleanUnique, MakeUnique, CleanInvalid, MakeInvalid, WriteUnique* leave peers I; CleanShared* leave peers UC, SC or I;
ReadOnce* any; ReadNoSnp / WriteNoSnp / CopyBack not applicable.

Attribute rules used by the checker (Tables 4-1, 4-7, 4-13, 13.10): `Size` is 64 B for every Read except ReadNoSnp and ReadNoSnpSep
(<= 64), every Dataless request, WriteUniqueFull / WriteNoSnpFull / WriteBack / WriteClean / WriteEvict; `<= 64` for the Ptl forms.
`SnpAttr` = 1 for Snoopable requests (ReadOnce*, ReadClean, NotSharedDirty, Shared, Unique, PreferUnique, MakeReadUnique, CleanUnique,
MakeUnique, Evict, WriteUnique*, CopyBack, Stash*; CMOs either); 0 for ReadNoSnp and WriteNoSnp. A Snoopable RN -> HN request has
`MemAttr` `0101` or `1101` (Cacheable). `ExpCompAck` = 1 for ReadClean, ReadNotSharedDirty, ReadShared, ReadUnique, CleanUnique, MakeUnique;
0 for Evict, CleanShared, CleanInvalid, MakeInvalid, every CopyBack; free (0 or 1) for ReadNoSnp, ReadOnce*, WriteNoSnp*, WriteUnique*.
`Order` is `00` for coherent reads other than ReadOnce* (`00`, `10`), for dataless and CopyBack requests.

## 5. Snoops (E.b 4.3, 4.4)

Expected snoop per request (Table 4-24): ReadOnce -> SnpOnce(Fwd); ReadClean -> SnpClean(Fwd); ReadNotSharedDirty -> SnpNotSharedDirty(Fwd);
ReadShared -> SnpShared(Fwd); ReadUnique -> SnpUnique(Fwd); CleanUnique -> SnpCleanInvalid; MakeUnique -> SnpMakeInvalid;
CleanShared* -> SnpCleanShared; CleanInvalid -> SnpCleanInvalid; MakeInvalid -> SnpMakeInvalid; WriteUniqueFull -> SnpMakeInvalid;
WriteUniquePtl -> SnpCleanInvalid or SnpUnique; atomics -> SnpUnique; Evict, WriteNoSnp, CopyBack -> none. Any invalidating snoop may be
replaced by SnpUnique / SnpCleanInvalid, a Forwarding snoop by its non-forwarding form. The Home must snoop every cached copy for an
invalidating request and must be able to obtain a Dirty copy for a non-invalidating one. A snoop filter or directory may filter snoops.
Snoopee behaviour (Tables 4-41 .. 4-44, E.b 4.8; `RetToSrc` and `DoNotGoToSD` modify some rows): the snoopee returns a response whose Resp is the **final**
cache state (+ PassDirty); data (SnpRespData*) is returned for dirty lines, is optional for clean ones where noted.

| Snoop | Initial | Permitted final (Resp) |
|-------|---------|------------------------|
| SnpOnce | I | I (SnpResp_I) |
| | UC | UC (SnpResp_UC / SnpRespData_UC), SC, I |
| | UCE | UCE (SnpResp_UC), I |
| | UD | UD (SnpRespData_UD), SD (_SD), SC (_SC_PD), I (_I_PD) |
| | UDP | UDP (SnpRespDataPtl_UD), I (SnpRespDataPtl_I_PD) |
| | SC | SC, I (data only if RetToSrc) |
| | SD | SD (_SD), SC (_SC_PD), I (_I_PD) |
| SnpClean, SnpShared, SnpNotSharedDirty (and SnpPreferUnique in an exclusive sequence) | I | I |
| | UC | SC, I |
| | UCE | I |
| | UD | SD (not if DoNotGoToSD), SC (_SC_PD), I (_I_PD) |
| | UDP | I (SnpRespDataPtl_I_PD) |
| | SC | SC, I |
| | SD | SD (not if DoNotGoToSD), SC (_SC_PD), I (_I_PD) |
| SnpUnique, SnpPreferUnique | any | I (dirty: SnpRespData_I_PD, UDP: SnpRespDataPtl_I_PD; UC / SC: data only if requested) |
| SnpCleanShared | I | I |
| | UC | UC (SnpResp_UC), SC, I |
| | UD | UC (_UC_PD), SC (_SC_PD), I (_I_PD) |
| | SC | SC, I |
| | SD | SC (_SC_PD), I (_I_PD) |
| | UCE, UDP | I |
| SnpCleanInvalid | any | I (dirty: data with PassDirty) |
| SnpMakeInvalid | any | I, no data (Dirty data discarded) |
| SnpQuery (E+), stash snoops | any | state unchanged; no data |

Response forms (4.5.3, Tables 4-28 .. 4-31): `SnpResp` on RSP (no data); `SnpRespData` / `SnpRespDataPtl` on DAT (data to Home); `*Fwded` for
forwarding snoops (DCT, not modelled here). `Resp[2:0]` = {PassDirty, state bits}: `000` I, `001` SC, `010` UC (also UD in a no-data response),
`011` SD, `110` UD_PD, `111` SD_PD. PassDirty is only valid in a response with data.

## 6. Responses to requests (E.b 4.5)

| Request class | Completion | Notes |
|---------------|------------|-------|
| Read | `CompData` on DAT, or `RespSepData` (RSP) + `DataSepResp` (DAT); optional `ReadReceipt` (RSP) when Order requests it | `Resp`: `000` I, `001` SC, `010` UC, `110` UD_PD, `111` SD_PD (Table 4-25); the Requester then sends `CompAck` (RSP) when `ExpCompAck` was set |
| Dataless (CleanUnique, MakeUnique, Evict, CMO, MakeReadUnique) | `Comp` (RSP) | `Resp` is the permitted final state (CMOs: ignored); CompAck when `ExpCompAck` |
| Write, Non-CopyBack (WriteNoSnp*, WriteUnique*) | `CompDBIDResp`, or `DBIDResp` / `DBIDRespOrd` + `Comp` (same DBID in both), then `NonCopyBackWrData` (`NCBWrDataCompAck` combines the CompAck) or `WriteDataCancel` | data TxnID = the DBID; `Comp` Resp = 0 |
| Write, CopyBack (WriteBack*, WriteClean*, WriteEvict*) | `CompDBIDResp` only (all CopyBack must use the combined form), then `CopyBackWrData` | the data flit's Resp carries the line state when sent (Table 4-27): `000` I (data invalid), `010` UC, `001` SC, `110` UD_PD, `111` SD_PD; WriteBack / WriteClean are sent from UD, SD; if a snoop intervened the state when the data is sent is `_SC`, `_UC` or `_I` (E.b 4.5.2), WriteEvictFull from UC |
| any request | `RetryAck` (+ later `PCrdGrant`) instead of the completion when AllowRetry was 1 | 2.11 |

`DBID` must be unique per Requester among live DBIDResp / CompDBIDResp (2.5.9). Byte enables are all ones for `*Full` writes (except a
`CopyBackWrData_I`), zero in `WriteDataCancel`. A 64 B line moves as `DATA_WIDTH`-sized beats identified by `DataID` (256-bit: `00`, `10`);
all must arrive (2.10).

## 7. Request retry and protocol credits (E.b 2.11)

The first attempt of every request (except PrefetchTgt and PCrdReturn) has `AllowRetry` = 1 and `PCrdType` = 0. A Completer without
resources replies `RetryAck` (PCrdType n) and later sends `PCrdGrant` (PCrdType n); a `PCrdGrant` may overtake the `RetryAck`. The Requester
resends only after both (matching PCrdType), with `AllowRetry` = 0, `PCrdType` = n and all other fields identical except QoS, TgtID, TxnID,
ReturnTxnID, SLCRepHint, TraceTag, RSVDC. The retried attempt is guaranteed accepted. An unneeded credit is returned with `PCrdReturn` of the
same type (target = the PCrdGrant's SrcID). At most 1024 transactions outstanding per Requester. `TxnID` (12 bit) is unique per Requester among
outstanding transactions; reusable after all responses or right after a `RetryAck` (2.5.2).

## 8. Link layer: L-credits and the activation handshake (E.b 13.4, 14.2, 14.5)

Each channel direction transfers a flit only against an L-credit. The Receiver sends a credit by asserting `LCRDV` for one cycle; each flit
(`FLITV`) consumes one; a credit cannot be used in the cycle it is received. The Receiver provides 1 to 15 credits and must be able to accept
every flit it has credited. Credits are returned to the Receiver with `LCRDReturn` link flits before the link stops.
`LINKACTIVEREQ` / `LINKACTIVEACK` per direction: STOP `00`, ACTIVATE `10` (req only), RUN `11`, DEACTIVATE `01`. In STOP and ACTIVATE no flit
may be sent and no credit sent; credits flow only in RUN (the Receiver asserts ACK before sending credits); in DEACTIVATE the Transmitter returns
credits by link flits, the Receiver stops sending credits and must have all credits back before it leaves DEACTIVATE (Table 14-2). During
reset all `TX*FLITV`, `TX*LCRDV` and `TXLINKACTIVEREQ`, `RXLINKACTIVEACK` are low.

## 9. Ordering and hazards, DVM, exclusives, stash, memory tagging, errors

Extracted in [atomic-dvm-ordering.md](atomic-dvm-ordering.md) (atomics, DVM, ordering) but out of scope for the checker (listed as `NC-` rows in rules.md): transaction ordering classes (2.8, `Order` semantics), hazard handling
(4.11), exclusive monitors (6), stashing (7), DVM (8), error / poison / data check (9), QoS (10), MPAM / trace (11), memory tagging (12),
DCT / DMT / DWT forwarding, atomics beyond the flow shape, and the System Coherency Interface (15).

## 10. Modelling conventions of this repository

* The checker is **flit based** (`amba::chi::Ev`): one event per flit per channel per link with its direction, one for each `LCRDV` pulse and one
  per `LINKACTIVE` signal change, plus an optional cache-state report per (node, line). The models move real flits under L-credits.
* Models use the pre-E opcode subset (`ReadShared` ... `WriteBackFull`, `WriteUniqueFull/Ptl`, `WriteNoSnpFull/Ptl`, atomics excluded), 64 B
  lines, a 256-bit data channel (two beats), no DCT / DMT / DWT: Home always gathers data, merges, and returns `CompData` itself.
