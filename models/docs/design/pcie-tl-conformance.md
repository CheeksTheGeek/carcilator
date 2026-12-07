<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# PCIe transaction-layer conformance audit (PCI Express Base Specification)

Audit of the TLP-level rules of `crates/pcie4-axis` (CHK-TL, `check.rs`) and of `crates/ptile-axis` / `crates/rtile-axis`
(`PT-*` / `RT-*`) against the PCI Express Base Specification, which the rules were first written without (from the PG213 /
683059 / 683501 vendor guides and from memory). Primary text: Revision 6.0, Non-Flit Mode (section numbers below are 6.0's);
Revisions 1.0 to 5.0 were consulted for the generation in which a rule first appeared. The specification is licensed and is
not reproduced here: rules are cited by clause, with at most a few quoted words. Extracted text lives outside git.

Status words: **confirmed** (the rule is what the clause says), **corrected** (it differed; fixed, with a negative test),
**added** (the clause defines a rule the interface can observe and none existed), **vendor** (a rule of the PG213 / Intel
interface that the Base Specification neither states nor contradicts).

## CHK-TL (`pcie4-axis`): 65 rules before, 79 after

Rules of the AXI4-Stream protocol itself (handshake, X/Z, `tkeep`, `tlast`, `tuser` marker and parity fields, straddle `is_sop*` /
`is_eop*` pointers, `discontinue`, `pcie_cq_np_req` credits, `pcie_rq_tag*`, `seq_num`, `cfg_max_*` ports) belong to PG213, not to the
Base Specification: **vendor**. The rules below are the ones whose content is a Base Specification rule.

| rule | clause (6.0) | status |
|---|---|---|
| `BadDwordCount` (Dword Count 0 or above 1024 on memory/I-O/atomic) | 2.2.1.1 Length field (0 encodes 1024; PG213 widens it to 11 bits and has no zero-length encoding) | confirmed |
| `LengthMismatch` (payload DWs vs Dword Count) | 2.2.2 "the value in the Length field and the actual amount of data ... must match" | confirmed |
| `LastBeOnSingleDw` | 2.2.5.1 "If the Length field ... is 1 DW, [Last DW BE] must equal 0000b" | confirmed |
| `BeZeroOnMultiDw` | 2.2.5.1 both BEs must not be 0000b for a Length above 1 DW | confirmed |
| `BeNotContiguous` | 2.2.5.1 contiguous BEs for Length 3 DW or more **and for a 2-DW request that is not QW aligned** (introduced in Base 2.0) | **corrected** (was 3 DW or more only) |
| `AtomicMsgBeNotOnes` (CQ atomic / message with data) | 2.2.7.1: AtomicOp BE fields are Reserved, so the Base Specification allows any value | vendor (PG213 table 1.2) |
| `RqReadTooLarge` | 2.2.7.1 "Length must not exceed ... Max_Read_Request_Size"; 7.5.3.4 encoding | confirmed |
| `RqWriteTooLarge`, `CcTooLarge` | 2.2.2 (Tx_MPS_Limit), 2.3.1.1 completions "must not include more data than permitted" | confirmed |
| `Rq4kCrossing` | 2.2.7.1 "must not specify an Address/Length combination that causes a Memory Space access to cross a 4-KB boundary" | confirmed |
| `CfgEncoding` (`cfg_max_read_req` above 5) | 7.5.3.4 Max_Read_Request_Size 000b..101b (128 B..4096 B) | confirmed (the 2-bit `cfg_max_payload` range 0..3 is the integrated block's own limit: vendor) |
| `CplDwordCount` | 2.2.9.1 / 2.3.1.1 Byte Count, Lower Address and Length of a completion; Table 2-40 | confirmed |
| `SplitByteCount` | 2.3.1.1 "the Byte Count value for each successive Completion is the value indicated by the preceding Completion minus the number of bytes returned" | confirmed |
| `SplitLowerAddr` | 2.3.1.1: Lower Address of a subsequent completion is the address of its first byte (zero at an RCB boundary except the RCB 64 B Root Complex case, where bit 6 toggles) | confirmed |
| `RcRequestCompleted` | none (PG213 3.7) | vendor |
| `ClientTagReuse`, `CoreTagReuse`, `RqNpWhileTagAvZero` | 2.2.6.2 "Tag ... must be unique for all outstanding Requests that require a Completion for that Requester ID" is the underlying rule; the checker's trigger (`request_completed`, `pcie_rq_tag_vld`) is PG213's | vendor trigger, spec-consistent |
| `IoCfgLength` | 2.2.7.1 I/O and Configuration "Length[9:0] must be 00 0000 0001b" | **added** |
| `IoCfgTcAttr` | 2.2.7.1 "TC[2:0] must be 000b", "Attr[1:0] must be 00b" (IDO, Attr[2], is free) | **added** |
| `IoAddr32` | 2.2.4.1 / 2.2.7.1 I/O requests "use 32-bit Addressing" | **added** |
| `AtomicLength` | 2.2.7.1 Table 2-15: FetchAdd/Swap 1 or 2 DW, CAS 2, 4 or 8 DW | **added** |
| `AtomicAlign` | 2.2.7.1 "the Address must be naturally aligned with the operand size" (CAS operand = half the Length) | **added** |
| `MsgRule` (TC0, routing r[2:0], payload of INTx, PM, ERR, Unlock, Set_Slot_Power_Limit, LTR, OBFF) | 2.2.8.1 to 2.2.8.5, 2.2.8.8, 2.2.8.9; Tables 2-21, 2-23, 2-24, 2-26, 2-27, 2-33 | **added** |
| `CplStatusReserved` | 2.2.9.1 Table 2-37: only 000 SC, 001 UR, 010 RRS (named CRS before 6.0), 100 CA are defined | **added** |
| `CplNoDataFields` | 2.2.9.1 "For all other types of Completions, the Byte Count value must be 4"; Lower Address "set to all 0's" | **added** |
| `SplitRcb` | 2.3.1.1 RCB: a completion that does not satisfy the whole request ends on an integer multiple of RCB | **added** (RCB 64 B default, `Checker::set_rcb(128)`) |
| `CplFirstByteCount` | 2.3.1.1 + Table 2-40 (Memory Read), 2.2.9.1 (4 for I/O and Configuration, operand size for AtomicOps) | **added**: CQ request -> CC completion, and RQ request -> RC completion with client-managed tags |
| `CplFirstLowerAddr` | 2.3.1.1 Table 2-41: address[6:2] ++ lower bits from First DW BE; 0 otherwise | **added**, same pairing |
| `CplTcAttr` | 2.2.9.1 "Completion headers must supply the same values for the Requester ID, Tag, and Traffic Class", same Attribute | **added**, same pairing (Attr[1:0]; IDO may differ) |
| `CplKind` | 2.3.1, Table 2-45: write requests complete without data, reads and AtomicOps with data, I/O and Configuration reads with exactly 1 DW | **added**, same pairing |
| `RxTooLarge` (CQ write/message data, RC completion above `cfg_max_payload`) | 2.2.2 "must not exceed ... Rx_MPS_Limit" | **added** |
| `CplTimeout` (a Non-Posted RQ request still unanswered after the upper bound of the Completion Timeout range; opt-in: `Checker::set_cto` / `+PCIE4_CTO=`; the same rule on the pcieVhost requester: `pcievhost::cto`, `b2b --cto V`, fault run `usercodeCtoFault`, tools/pcie-rev/run_flit_rev.sh) | 2.8 "The Completion Timeout timer must expire if a Request is not completed in 50 ms" (Base 1.0); Device Control 2 Completion Timeout Value, ranges A to D (2.0 on) | **added** |

Not covered, and why:

* Transaction ordering (2.4, Table 2-42): the order of TLPs on one interface is the order the link partner sent them; checking the
  table needs the TC, Attr (RO/IDO) of every packet on every interface and a model of what may pass what. Not observable as a local rule
  of one AXIS stream; a gap.
* TLP digest / ECRC (2.2.3, 2.7): PG213 hides the digest (the core generates and checks it); the descriptor's `Force ECRC` bit is the only
  trace. Nothing to check.
* Prefixes (2.2.10): PG213 carries no prefixes on these interfaces.
* Core-managed tags: the tag of an RQ request is assigned by the core and reported on `pcie_rq_tag*` after the request; pairing a
  request with its tag would be a guess, so first-completion checks of RC completions need client-managed tags.
* Larger tags (2.2.6.2): the PG213 descriptors carry 8-bit tags; the 10-bit rules are in the Avalon checkers below.
* Flow-control credit rules (2.6.1): PG213 exposes no credit counters beyond `pcie_cq_np_req` (vendor); the credit arithmetic is
  audited on the Avalon side.

## P-tile / R-tile (`ptile-axis`, `rtile-axis`): Avalon-ST rules

The Intel guides specify the interface; the Base Specification rules reach the checkers through the new shared module
`pcie4_axis::tlprules` and the rules `PT-TL-01..08` / `RT-TL-01..08` (the same eight classes in both: byte enables, 4 KB boundary and
address format, I/O and Configuration, AtomicOp, messages, completion header fields, Split Completions, completion against request).
Requests are checked on both interfaces (TX from the application, RX from the link partner); completions the application receives are
matched to its requests by 10-bit tag, completions it sends to the requests it received by Requester ID and tag.

| rule | clause (6.0) | status |
|---|---|---|
| `PT-FR-07`, `RT-FR-06` (data DWs equal Length) | 2.2.2 | confirmed |
| `PT-FR-08`, `RT-FR-05` (prefix is Fmt 100) | 2.2.1.1 Table 2-3 (Fmt 100b = TLP Prefix) | confirmed |
| `PT-FR-10` (Fmt/Type names a TLP the IP sends) | 2.2.1.1 Table 2-3 Fmt/Type encodings | confirmed |
| `PT-RX-04`, `PT-ID-03`, `RT-ID-03` payload above MPS | 2.2.2 and 2.3.1.1: the limit applies to **every TLP with data, completions included** | **corrected**: completions were excluded (`ty != 0b01010`) |
| `PT-ID-03` read above MRRS | 2.2.7.1: Memory Read **and Locked Read** | **corrected**: Locked Read (Type 00001) was not checked |
| `RT-ID-03` read above MRRS | 2.2.7.1 | **corrected**: the document promised it, the checker never checked it |
| `PT-ID-02`, `RT-ID-02` tag unique among outstanding | 2.2.6.2 | confirmed |
| `PT-ID-06`, `RT-ID-04` T9/T8 only when 10-bit tag requester enabled | 2.2.6.2 "Requesters in Non-Flit Mode that do not support 10-Bit Tag Requester capability must set Tag[9:8] to 00b" | confirmed |
| `PT-ID-02` range 0..767 | the P-tile's own limit (683059 Tbl 58); the Base Specification allows 10-bit tags 0..1023 with Tag[9:8] != 00b for larger tags | vendor |
| `PT-ID-05`, `RT-ID-05` (T9/T8 in completions) | 2.2.9.1 "Tag[9:0] ... Transaction ID" | confirmed |
| `PT-IN-03`, `RT-IN-03` (MSI write is a 1-DW MWr, 3-DW header for a 32-bit address) | 2.2.4.1 "For Addresses below 4 GB, Requesters must use the 32-bit format"; 6.1.4 | confirmed |
| credit arithmetic (`credit::cost`, `class`): 1 header credit per TLP, data credits = Roundup(Length / 4 DW); Memory/I/O/Config reads NP header, writes P (memory) or NP with data (I/O, Config, AtomicOp), messages P, completions Cpl | 2.6.1 Tables 2-44, 2-45 | confirmed (no deviation: I/O and Config writes cost 1 NPD, I/O and Config read completions 1 CplD, AtomicOp completions 1 CplD) |
| `PT-CR-03` infinite completion credits advertised as 0xFFF / 0xFFFF | 2.6.1 Table 2-46 notes: infinite is HdrCredits 00h / DataCredits 000h **on the wire**; the Intel `tx_cdts_limit` convention is the interface's own | vendor |
| `PT-TL-01` ... `PT-TL-08`, `RT-TL-01` ... `RT-TL-08` | as the CHK-TL rows `BeNotContiguous`/`BeZeroOnMultiDw`/`LastBeOnSingleDw`, `Rq4kCrossing` + 2.2.4.1 address format, `IoCfg*`, `Atomic*`, `MsgRule`, `CplStatusReserved`/`CplNoDataFields`, `Split*`/`SplitRcb`, `CplFirst*`/`CplTcAttr`/`CplKind` | **added** (8 rules per tile) |

Not checked on the Avalon side: Extended Tag Field Enable (tags above 31 with the bit clear, 2.2.6.2), ordering (2.4), TD/ECRC (the
IP appends and strips the digest), reserved-bit and AT checks (the clauses say receivers must not check reserved bits).

## Resolved (corrections to rules written before the specification was available)

1. **`BeNotContiguous` (CHK-TL), `PT/RT-TL-01`:** a 2-DW request that is not QW aligned must have contiguous byte enables (2.2.5.1,
   introduced in Base 2.0); the checker accepted non-contiguous enables on every 1- and 2-DW request, and its own positive stream sent such
   a request at address 0x44. The positive stream now uses the QW-aligned 0x48; negative test `neg_be_not_contiguous_2dw_not_qw_aligned`.
2. **`PT-RX-04`, `PT-ID-03`, `RT-ID-03`:** Max Payload Size also bounds completions (2.2.2, 2.3.1.1); the three rules excluded
   completions. Tests `mps_bounds_completions_*`.
3. **`PT-ID-03`:** MRRS bounds Locked Reads as well as Reads (2.2.7.1). **`RT-ID-03`:** the MRRS half did not exist. Same tests.
4. **Test helpers (`ptile-axis`, `rtile-axis` `mwr` / `mrd`):** built multi-DW requests with Last DW BE 0000b, which 2.2.5.1 forbids; they now
   use 1111b.
5. Reading the specification found no deviation in `LastBeOnSingleDw`, `BeZeroOnMultiDw`, `Rq4kCrossing`, `RqReadTooLarge`,
   `RqWriteTooLarge`, `CplDwordCount`, `SplitByteCount`, `SplitLowerAddr`, and none in the P-tile / R-tile credit-unit arithmetic.

Generation notes: the QW-aligned 2-DW byte-enable exception is in Base 2.0 and later (absent from 1.0); 10-bit tags are Base 4.0 and later
(T9/T8 reserved before); the completion status 010b was named Configuration Request Retry Status (CRS) before Base 6.0 (RRS from 6.0).
Section numbers are 6.0's; earlier revisions use 2.2.x with different sub-numbering.

## Gates

`cargo test -p pcie4-axis -p ptile-axis -p rtile-axis` (the CHK-TL catalogue is the `Rule` enum and `tests/chk_tl.rs`; the Avalon catalogues
are the `RULES` / document / negatives gates of `rules_gate.rs`), `tools/{pcie4,xdma,qdma,ptile,rtile}/test.sh`, and the single-function
before/after diff `tools/pcie4/run_all.sh <dir> 64 512` (sorted `PCIE4:` / `CHK-TL:` lines identical to main).
