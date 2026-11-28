<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# CHI: Atomic transactions, DVM and ordering (extraction)

Source: `[E.b]` IHI0050 Issue E.b (see [README.md](README.md)). These areas are decoded by the checker (OPC-1) but their flows are not modelled or checked
(rules.md NC-1, NC-5, NC-11); the extraction is recorded for completeness.

## Atomic transactions (E.b 4.2.5, Tables 4-19 .. 4-23, 13-13; flows 5.4)

* Four types: **AtomicStore** (data in, no data back), **AtomicLoad** (data in, original value back in CompData), **AtomicSwap** (swap value in, original value back),
  **AtomicCompare** (compare and swap values in, original value back). Opcodes 0x28-0x2F AtomicStore, 0x30-0x37 AtomicLoad, 0x38 AtomicSwap, 0x39 AtomicCompare.
* Operations (Table 13-13, opcode bits [2:0]; Tables 4-19 / 4-20): ADD, CLR (`InitialData AND NOT TxnData`), EOR, SET, SMAX, SMIN, UMAX, UMIN, as STxxx for the store
  and LDxxx for the load; sizes 1, 2, 4, 8 bytes (Compare 2 x 1 .. 16 B). Byte enables outside the data window must be 0, inside it 1.
* Executed at the Home (or Subordinate) at the point of coherence; the Home snoops with SnpUnique (Table 4-24) so the line is invalid in every cache first.
  AtomicStore: DBIDResp (+ Comp or CompDBIDResp) then NonCopyBackWrData; AtomicLoad / Swap / Compare: DBIDResp, NonCopyBackWrData, then CompData with the original value
  (Return TxnID rules in 2.5.4: the Home TxnID for non-store atomics).

## DVM (E.b chapter 8)

* A DVMOp request (REQ opcode 0x14) goes from an RN-F / RN-D to the Miscellaneous Node (MN) with write semantics: DBIDResp, an 8-byte NonCopyBackWrData payload, Comp
  (8.1). The MN broadcasts **SnpDVMOp** (SNP opcode 0x0D) to every RN-F / RN-D as two snoop flits `_P1` / `_P2` with the same TxnID, each recipient answers with one
  `SnpResp_I`, then the MN sends Comp to the requester. DVMOp(Sync) may only be sent after every earlier DVMOp received its Comp (Figure 8-1, 8.1.2).
* Operation types (8.2): TLB Invalidate, Branch Predictor Invalidate, Physical / Virtual Instruction Cache Invalidate, Synchronization; payload fields VA / VMID / ASID Valid,
  Security, Exception Level, ... (Table 8-7) split over the address fields of the two snoop flits and the low 8 bytes of the write data.

## Ordering (E.b 2.8)

* Multi-copy atomicity (2.8.1): all write-type requests are multi-copy atomic: writes to one location are observed in one order by all Requesters and a read does not
  return a write's value until all Requesters observe it. Two addresses are the same for coherence, observability and hazarding when their cache line address and `NS`
  are equal.
* Completion and ordering (2.8.2, Table 2-7): a read of a Cacheable location is observable to later transactions from any agent at `CompData` / `DataSepResp`
  (`RespSepData`: no earlier transaction snoops the Requester, later ones snoop only after the Home has the `CompAck`); a Write / Atomic at `Comp` / `CompData`;
  a Dataless request at `Comp`; CleanSharedPersist at `Comp` (data persistent), CleanSharedPersistSep at `Persist`; combined writes at `CompCMO`.
* `Order[1:0]` (Table 13-23): `00` no ordering (all links); `01` request accepted (HN-F to SN-F and HN-I to SN-I only, Reserved RN to HN); `10` Request Order, or
  Ordered Write Observation when `ExpCompAck` = 1 (RN to HN; HN-I to SN-I Request Order; Reserved HN-F to SN-F); `11` Endpoint Order (RN to HN and HN-I to SN-I). The
  responses that carry the ordering guarantee are `ReadReceipt` and `DBIDResp` / `DBIDRespOrd` (E-only), E.b 2.8.4. A Requester must not send a CMO before earlier
  same-address transactions completed (4.2.2, CMO common rules).
* The models never use `Order` other than `00`, so ordering rules are not exercised (rules.md NC-1).
