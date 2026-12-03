<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# CXL rule catalogue

Generated from the `cxl::Rule` enum by `crates/cxl/tests/catalogue.rs` (`CXL_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is the clause of CXL 4.0 ("defined here" marks a number or choice the specification leaves open). The revision each rule first appeared in and its clause in every revision are in `history.md`.
Every row has a negative test (`crates/cxl/tests/negatives.rs`) that must report exactly that ID.

| ID | Name | Intro | Source | Rule |
|----|------|-------|--------|------|
| CXL-FB1 | TsFixedFields | 3.0 | CXL 4.0 6.4.1.1, Table 6-9 | a modified TS1/TS2 used for Flex Bus negotiation has Training Control bits [7:6] = 11b, symbols 8-9 Usage = 010b with Alternate Protocol ID 000b (Flex Bus) and symbols 10-11 = 1E98h |
| CXL-FB2 | TsIdentifier | 1.0 | CXL 4.0 6.4.1.1, Table 6-9 | symbols 6 and 7 of a modified TS1 are 4Ah (TS1 identifier, Phase 1) and of a modified TS2 are 45h (TS2 identifier, Phase 2), equal in both symbols |
| CXL-FB3 | UpRespondsAfterDp | 1.0 | CXL 4.0 6.4.1.1 | the Downstream Port initiates alternate protocol negotiation: the Upstream Port sends no modified TS1 / TS2 for Flex Bus before the Downstream Port has |
| CXL-FB4 | DpTs2Stable | 2.0 | CXL 4.0 6.4.1.1 | the Downstream Port sets the Flex Bus enable bits identically in the 16 consecutive modified TS2 Ordered Sets sent before it leaves Configuration.Complete |
| CXL-FB5 | UpTs2Echo | 2.0 | CXL 4.0 6.4.1.1 | negotiation completes only if the Flex Bus enable bits in the eight consecutive modified TS2 received by the Downstream Port match what it transmitted; otherwise it logs the error and the LTSSM returns to Detect |
| CXL-FB6 | IoWithVh | 3.0 | CXL 4.0 6.4.1.1, Table 6-11 | the CXL.io Capable/Enable bit is 1 whenever the CXL 68B Flit and VH Capable/Enable bit is 1 |
| CXL-FB7 | PcieCxlExclusive | 1.0 | CXL 4.0 6.4.1.1, Table 6-11 note 1 | in Phase 2 the PCIe mode enable and the CXL mode enables (CXL.io, CXL.mem, CXL.cache, 68B Flit and VH) are mutually exclusive |
| CXL-FB8 | No68WithFlit | 3.0 | CXL 4.0 6.4.1.1, Table 6-11 | the Downstream Port does not enable CXL 68B Flit and VH in Phase 2 when PCIe Flit mode is enabled |
| CXL-FB9 | PbrNeedsFlit | 3.0 | CXL 4.0 6.4.1.1, Table 6-11 | the Downstream Port does not enable PBR flits when PCIe Flit mode is not enabled |
| CXL-FB10 | LoptNeedsFlit | 3.0 | CXL 4.0 6.4.1.1, Table 6-11 | Latency-Optimized 256B Flit is enabled only when PCIe Flit mode is negotiated |
| CXL-FB11 | MldFromSwitchUp | 3.0 | CXL 4.0 6.4.1.1, Table 6-11 | an Upstream Switch Port always advertises 0 in the Multi-Logical Device Capable/Enable bit |
| CXL-FB12 | SyncHeaderBypassRules | 3.0 | CXL 4.0 6.4.1.1, 6.4.1.2.1, Table 6-11 | Sync Header Bypass is enabled only at 8, 16 or 32 GT/s, only if every Retimer present is CXL aware, and is never set by a Retimer |
| CXL-FB13 | CxlSpeedFloor | 1.0 | CXL 4.0 6.4.1 | CXL mode requires a link speed of at least 8 GT/s: a link that committed to CXL and cannot reach 8 GT/s returns to Detect |
| CXL-FB14 | EnableAfterL0 | 1.0 | CXL 4.0 6.4.1.1 | the physical layer enables the negotiated modes and features only after reaching L0 at 8 GT/s or higher |
| CXL-FB15 | VhRcdResolution | 3.0 | CXL 4.0 6.4.1.2, Table 6-12 | the link trains to the mode Table 6-12 gives for the upstream / downstream component pair (VH mode, RCD mode, or failed CXL alternate protocol negotiation) |
| CXL-FB16 | EsrchStatus | 3.0 | CXL 4.0 6.4.1.2 | an Upstream Switch Port whose host is not VH capable fails the negotiation in Phase 1 by returning 01b in the Alternate Protocol Negotiation Status field |
| CXL-FB17 | FlitModeResolution | 3.0 | CXL 4.0 6.4.1.4, Table 6-13 | the Phase 2 result is PBR Flit mode, Latency-Optimized 256B, Standard 256B or 68B Flit mode as Table 6-13 gives for the modes both sides advertised in Phase 1 |
| CXL-FB18 | StreamlinedResolution | 4.0 | CXL 4.0 6.4.1.7, Table 6-14 | a Streamlined Port is negotiated per Table 6-14: a Streamlined Upstream Port against a non-Streamlined Downstream Port, or without PCIe Flit mode, fails CXL alternate protocol negotiation |
| CXL-FB19 | RetimerPresenceConsistent | 3.0 | CXL 4.0 6.4.1.2.1 | Retimer Present / Two Retimers Present sampled in Configuration.Complete equal those sampled in Polling.Configuration; otherwise the Downstream Port logs, goes to Detect and retrains with Sync Header bypass disabled |
| CXL-FB20 | FraRetimers | 4.0 | CXL 4.0 6.4.1.2.1 | with three or four Four-Retimer-Aware Retimers present, Sync Header bypass is enabled only if Retimer3 (and Retimer4 for four) CXL Aware was received |
| CXL-FB21 | IoThrottle | 3.0 | CXL 4.0 6.4.1.3.2, Table 6-11 | when the Upstream Port advertised CXL.io Throttle Required, the Downstream Port sends no consecutive CXL.io flits at 64 GT/s and no more than one CXL.io flit in any four consecutive flits at 128 GT/s |
| CXL-FB22 | NopHintEncoding | 3.0 | CXL 4.0 6.4.1.3.3, Table 6-11 | CXL NOP Hint Info is 00b, 01b or 11b (10b is reserved); a NOP insertion hint is a NAK with sequence number 0, answered with one or two NOP flits as advertised |
| CXL-FB23 | DegradeKeepsMode | 1.0 | CXL 4.0 6.4.1.6 | after a speed or width degrade that is still compatible with CXL the link stays in Flex Bus.CXL mode without renegotiating; an incompatible one goes to Detect |
| CXL-FB24 | Phase1Capture | 2.0 | CXL 4.0 6.4.1.1 | the Downstream Port decides on the capabilities of the first two consecutively received modified TS1 whose Alternate Protocol Negotiation Status indicates support |
| CXL-FL1 | FlitCrc | 3.0 | CXL 4.0 4.2.8.7 | the 16 CRC bits of a CXL.cachemem flit (flit bits [527:512]) are the CRC-16 with polynomial 1F053h of flit bits [511:0] |
| CXL-FL2 | HdrReserved | 3.1 | CXL 4.0 4.2.3 | reserved header bits (RV, RSVD) are cleared to 0 by the sender |
| CXL-FL3 | SlotFormat | 1.0 | CXL 4.0 4.2.3, Table 4-6 | the Slot Format Type fields of a protocol flit use encodings defined for the link direction (111b is reserved; H6 only with IDE; G6 only upstream; G0 data only in slots 1 to 3) |
| CXL-FL4 | CtlStatic | 2.0 | CXL 4.0 4.2.3, 4.2.6 | a control flit has Type = 1, the LLCTRL and SubType encodings of Table 4-10, CTL_FMT 000b (001b for IDE) and its reserved and static bits cleared |
| CXL-FL5 | SzBe | 2.0 | CXL 4.0 4.2.3, Table 4-3 | Sz and BE of a flit that starts a data transfer follow Table 4-3: M2S data is always 64 B (Sz = 1), H2D and S2M data never carries Byte Enables (BE = 0) |
| CXL-FL6 | MaxMessages | 3.0 | CXL 4.0 4.2.5 | a flit carries at most the maximum number of messages per type (D2H Req 4, Rsp 2, DH 4; S2M NDR 2, DRS 3; H2D Req 2, Rsp 4, DH 4; M2S Req 2, RwD 1) |
| CXL-FL7 | TightPacking | 3.0 | CXL 4.0 4.2.5 | valid messages are tightly packed: within a slot and within a flit a message occupies the first available location of its type before a later one is used |
| CXL-FL8 | DataAfterHeader | 1.0 | CXL 4.0 4.2.5 | after a valid data header the next available slot for data (slot 1, 2, 3 or an all-data flit) carries its data, in cacheline chunk order |
| CXL-FL9 | Rollover | 4.0 | CXL 4.0 4.2.5 | rollover chunks go in slots 1 to 3 of the next flit (one, two, three chunks: slot 1; slots 1, 2; slots 1, 2, 3); more than three make the next flit an all-data flit |
| CXL-FL10 | MdhRules | 2.0 | CXL 4.0 4.2.5 | a multi-data-header slot is used only with more than one valid data header, BE = 0 and Sz = 1, only if both agents enabled MDH, and no other data header is in the flit; a non-MDH flit has at most one valid data header |
| CXL-FL11 | ControlInAllData | 2.0 | CXL 4.0 4.2.5 | a control flit is not sent between a protocol flit that expects an all-data flit and that all-data flit |
| CXL-FL12 | ProtocolId | 1.0 | CXL 4.0 6.2.2.1, Table 6-2 | the 16-bit Protocol ID of a 68B frame is one of the encodings of Table 6-2 with the same 8-bit encoding in both halves, and matches the content (CXL.cachemem flit, ALMP, NULL) |
| CXL-FL13 | NullFlit | 3.0 | CXL 4.0 6.2.2.1 | a NULL flit has an all 0s payload |
| CXL-FL14 | SlotReserved | 2.0 | CXL 4.0 4.2.3, 4.3.3 and the Reserved entry of the terms table | reserved bits of a slot (the RSVD bits of the slot figures 4-8 to 4-36 and 4-46 to 4-68 and every bit of the slot outside the messages of its format) are cleared to 0 by the sender |
| CXL-DL1 | DllFraming | 1.0 | CXL 4.0 4.1, 6.2.2.2; PCIe 6.0 4.2.2.3.1 | the CXL.io stream of the 68B flits is framed as PCIe non-Flit-Mode x16 128b/130b: every DW boundary starts an IDL, SDP, EDS / EDB or STP token, the STP Frame CRC and Frame Parity are those of the TLP Length (at least 2 DW) and the TLP Length matches the Length field of the TLP header |
| CXL-DL2 | DllLcrc | 3.0 | CXL 4.0 4.1; PCIe 6.0 3.6.2.1 | every TLP carries the 32-bit LCRC (polynomial 04C11DB7h, seed FFFFFFFFh, over the 12-bit sequence number with 4 reserved bits and the TLP, complemented) after its data |
| CXL-DL3 | DllSeqNew | 3.0 | CXL 4.0 4.1; PCIe 6.0 3.6.2.1 | new TLPs carry consecutive 12-bit sequence numbers starting at 000h (NEXT_TRANSMIT_SEQ); a retransmitted TLP carries its original number |
| CXL-DL4 | DllDllp | 3.0 | CXL 4.0 4.1; PCIe 6.0 3.5, 3.6.1 | a DLLP is an SDP token and six bytes: a defined type, reserved bits 0 and the 16-bit CRC (polynomial 100Bh, seed FFFFh) of its first four bytes |
| CXL-DL5 | DllAckRange | 3.0 | CXL 4.0 4.1; PCIe 6.0 3.6.3.1 | an Ack acknowledges TLPs up to the last TLP received without error (not earlier than the last Ack, not beyond the newest) and a Nak carries the sequence number of the last TLP received without error (NEXT_RCV_SEQ - 1) |
| CXL-DL6 | DllReplay | 3.0 | CXL 4.0 4.1; PCIe 6.0 3.6.2.1 | after a Nak (or REPLAY_TIMER expiry) the transmitter retransmits the unacknowledged TLPs, oldest first, in the original order and unchanged, and starts within a bounded time of a Nak (defined here) |
| CXL-DL7 | DllNak | 3.0 | CXL 4.0 4.1; PCIe 6.0 3.6.3.1 | a TLP received with a bad LCRC, a bad Frame CRC or out of sequence is discarded and answered with one Nak (NAK_SCHEDULED) within a bounded time (defined here) |
| CXL-DL8 | DllAck | 3.0 | CXL 4.0 4.1; PCIe 6.0 3.6.3.1 | TLPs received without error are acknowledged with an Ack within the AckNak latency (defined here) |
| CXL-DL9 | DllFlitEnd | 2.0 | CXL 4.0 4.1, 6.2.2.7 | if a transmitted TLP ends exactly at the flit boundary there is a subsequent transmitted CXL.io flit (within a bounded time, defined here) |
| CXL-DL10 | DllInit | 3.0 | CXL 4.0 4.1; PCIe 6.0 3.3, 3.4.1 | no TLP is transmitted before the flow control initialisation (InitFC1 / InitFC2 of VC0) of the sender completed, i.e. before an InitFC2 or TLP of the peer was received |
| CXL-LL1 | InitFirst | 2.0 | CXL 4.0 4.2.7 | Control-INIT.Param is the first non-RETRY flit a link layer transmits; before it only RETRY flits (Frame, Req, Ack, Idle) are sent |
| CXL-LL2 | InitAfterRx | 1.0 | CXL 4.0 4.2.7 | the transmitter sends INIT.Param only after its receiver has received at least one CRC-clean flit; RETRY.Idle flits are sent before it |
| CXL-LL3 | InitOnce | 2.0 | CXL 4.0 4.2.7 | only a single Control-INIT.Param flit is sent per initialisation |
| CXL-LL4 | InitQuiet | 2.0 | CXL 4.0 4.2.7 | from the INIT.Param flit until the peer's INIT.Param has been received only RETRY flits are sent |
| CXL-LL5 | InitParamFields | 1.0 | CXL 4.0 4.2.6, Table 4-10 | INIT.Param carries Interconnect Version 0001b or 0010b (0010b above CXL 1.1) and an LLR Wrap Value that gives a Retry Buffer of at least 22 entries (defined here: wrap value >= 21) |
| CXL-LL6 | CreditAccounting | 2.0 | CXL 4.0 4.2.3 | a message is transmitted only if the transmitter holds a credit of its class; a data transfer (header, chunks, Byte Enable slot) takes one credit |
| CXL-LL7 | CreditEncoding | 3.0 | CXL 4.0 4.2.3, Tables 4-4, 4-5 | credit return fields use bit 3 for the protocol and 3 bits for 0, 1, 2, 4, 8, 16, 32 or 64 credits; combinations for channels that do not exist in the direction (upstream M2S Req credit, downstream S2M NDR credit) are not used |
| CXL-LL8 | AckGranularity | 4.0 | CXL 4.0 4.2.8.1 | the Ak bit of a flit header acknowledges eight flits: it is set only while at least eight Acks are pending |
| CXL-LL9 | FullAck | 2.0 | CXL 4.0 4.2.6, 4.2.8.1 | the Full_Ack of an LLCRD flit does not exceed the number of Acks pending |
| CXL-LL10 | RetryBufferRoom | 2.0 | CXL 4.0 4.2.8.1 | no retryable flit is sent with NumFreeBuf <= 1; with NumFreeBuf = 2 only a flit that returns at least one Ack |
| CXL-LL11 | LlcrdForcing | 1.0 | CXL 4.0 4.2.8.2 | once ACK_TO_RETURN reaches the Ack Force Threshold the link layer forces an Ack-carrying flit (LLCRD) within a few flit times (defined here: 8) |
| CXL-AM1 | AlmpFormat | 3.0 | CXL 4.0 5.2, Table 5-5 | an ALMP is a one-DWORD packet: byte 0 reserved (0), byte 1 = 08h (vLSM) or 01h (L0p, 256B only), the reserved bits cleared; in 68B Flit mode the DWORD is replicated four times in the lower 16 bytes of the flit, the rest zero |
| CXL-AM2 | AlmpEncoding | 1.0 | CXL 4.0 5.2, Table 5-6 | vLSM ALMP state encodings are those of Table 5-6: Request ALMPs use Active, DAPM, IDLE_L1.0, L2; Status ALMPs use Reset, Active, Active.PMNAK (256B only), IDLE_L1.0, L2, Retrain; the instance is 0001b (CXL.io) or 0010b (CXL.cache and CXL.mem) |
| CXL-AM3 | ActiveHandshake | 1.1 | CXL 4.0 5.1.2.2 | entry to Active is a Request / Status exchange in each direction: a Status ALMP{Active} answers a Request ALMP{Active}; a vLSM is Active once it has sent and received an Active Status |
| CXL-AM4 | FirstAlmpFromDp | 2.0 | CXL 4.0 5.1.2.2 | during initial link training the Upstream Port waits for a flit that the physical layer of the Downstream Port did not generate before it sends an ALMP: the first ALMP is from the Downstream Port |
| CXL-AM5 | FlitsOnlyActive | 3.0 | CXL 4.0 5.1.2.2 | a link layer transmits flits only while its vLSM is Active (after the Active exchange and Status synchronisation) |
| CXL-AM6 | PmFromUpstream | 2.0 | CXL 4.0 5.1.2.4 | a request to enter a power-management state (L1, L2) is sent only by the ARB/MUX of the Upstream Port |
| CXL-AM7 | PmNoStatus68 | 1.0 | CXL 4.0 5.1.2.6.1 | in 68B Flit mode no State Status ALMP is sent if the PM state is not accepted |
| CXL-AM8 | PmNak256 | 3.0 | CXL 4.0 5.1.2.4.2.2 | in 256B Flit mode the Downstream Port answers a PM Request ALMP with a PM Status ALMP or an Active.PMNAK Status ALMP |
| CXL-AM9 | PmNakWait | 3.1 | CXL 4.0 5.1.2.4.2.2 | the Downstream Port ARB/MUX waits at least 1 us after receiving the PM Request ALMP before it schedules an Active.PMNAK |
| CXL-AM10 | PmResponseTime | 3.1 | CXL 4.0 5.1.2.4.2.2 | the Downstream Port sends its PM response ALMP within 10 us of receiving the request (strongly recommended; counted in L0, without retry buffer time) |
| CXL-AM11 | PmRetry68 | 3.0 | CXL 4.0 5.1.2.4.2.1 | in 68B Flit mode the Upstream Port repeats a PM State Request only after a 1 ms timeout (recovery time not counted) |
| CXL-AM12 | PmAbort | 3.0 | CXL 4.0 5.1.2.4.2.1 | an Active State Request ALMP aborts PM entry before the commit point: the Downstream Port aborts and answers with an Active State Status ALMP |
| CXL-AM13 | UnexpectedAlmp | 2.0 | CXL 4.0 5.1.2.7 | in 68B Flit mode a State Status ALMP that no State Request prompted (outside Status Synchronisation), or any ALMP other than Status during synchronisation, triggers link Recovery in the receiver |
| CXL-AM14 | StatusSync | 2.0 | CXL 4.0 5.1.2.3 | in 68B Flit mode, on exit from Recovery each vLSM sends a State Status ALMP first, before any other communication of its link layer |
| CXL-AM15 | SyncResolution | 2.0 | CXL 4.0 5.1.2.3, Table 5-4 | after the Status exchange the vLSM state is the one Table 5-4 gives for the sent and received Status ALMPs |
| CXL-AM16 | MultiVlsm | 3.0 | CXL 4.0 5.1, Table 5-2 | the ARB/MUX resolves the states of the vLSMs to a single request to the physical layer as Table 5-2 gives |
| CXL-AM17 | IoRequired | 3.0 | CXL 4.0 5.1.2.1 | the link cannot operate for any other protocol while CXL.io is down: no CXL.cachemem flit is sent while the CXL.io vLSM is not Active |
| CXL-AM18 | NoAlmpInPcie | 2.0 | CXL 4.0 5.2.1 | the ARB/MUX generates no ALMPs when the link operates in PCIe mode |
| CXL-AM19 | L0pOutstanding | 3.0 | CXL 4.0 5.1.2.5 | at most one L0p request ALMP is outstanding to the link partner at a time |
| CXL-AM20 | L0pResponseTime | 3.0 | CXL 4.0 5.1.2.5 | an L0p request ALMP is answered with an L0p ACK or NAK within 1 us (counted in L0, without retry buffer time) |
| CXL-AM21 | L0pWidth | 3.0 | CXL 4.0 5.2, Table 5-7 | an L0p ACK carries the requested width; an ACK whose width differs is a NAK |
| CXL-AM22 | L0pReach | 3.1 | CXL 4.0 5.1.2.5 | if the link has not reached the negotiated L0p width 24 ms after the L0p ACK, the ARB/MUX takes the LTSSM to Recovery |
| CXL-AM23 | FlitBoundary | 1.0 | CXL 4.0 5.3 | traffic of different CXL protocols is interleaved only at flit boundaries: a 528-bit (68B) or 256-byte flit is not interrupted |
| CXL-AM24 | VlsmArcs | 1.0 | CXL 4.0 5.1, Table 5-3 | vLSM transitions follow Table 5-3: L1 only exits through Retrain, L2 and the link-down states only through Reset, Reset only to Active |
| CXL-XF1 | FlitType256 | 3.0 | CXL 4.0 6.2.3.1.1, Table 6-5 | the Flit Type of a 256B flit is 10b for a CXL.cachemem payload or Empty flit, 01b for CXL.io, 11b for an ALMP and 00b for NOP / IDLE |
| CXL-XF2 | PriorFlitType | 3.1 | CXL 4.0 6.2.3.1.1, Table 6-5 | the Prior Flit Type bit is 0 if the previous flit was a NOP or IDLE flit and 1 if it was a payload or Empty flit |
| CXL-XF3 | CrdEncoding | 3.0 | CXL 4.0 4.3.5, Table 4-19 | the CRD field uses the encodings of Table 4-19: 00h no credit, 01h Empty (CRD[4:0] only), 04h to 08h, 09h to 0Dh, 14h to 18h, 19h to 1Dh; the others are reserved; CRD[15] is reserved |
| CXL-XF4 | EmptyFlit | 3.0 | CXL 4.0 4.3.8.1 | a CXL.cachemem flit with no valid message, no data slot, no control message and no credit return is marked Empty (CRD[4:0] = 01h); an Empty flit carries none of these |
| CXL-XF5 | SlotFormat256 | 3.0 | CXL 4.0 4.3.2, Tables 4-14 to 4-16 | slot formats are those of Tables 4-14 to 4-16 for the direction: formats 8 to 11 of a G-slot and 9 to 11 of an H-slot are reserved, H8 (LLCTRL) only in the H-slot, HS formats only in slot 8 of a Latency-Optimized flit |
| CXL-XF6 | DhInHSlot | 3.1 | CXL 4.0 4.3.4 | a data header is not injected in an H-slot or HS-slot unless the remaining data slots to send are at most 16 |
| CXL-XF7 | MaxMessages128 | 3.1 | CXL 4.0 4.3.4, Table 4-18 | the messages of a kind in any rolling 128B group of slots (AB, BC, CD, DA; Slot 7 in groups B and C of a Latency-Optimized flit) do not exceed the maximum of Table 4-18 |
| CXL-XF8 | TightPacking256 | 3.0 | CXL 4.0 4.3.4 | valid messages are tightly packed within groups of up to four slots (0 to 3, 4 to 7, 8 to 11, 12 to 14): a message does not use a later location of its type while an earlier one in the group is free |
| CXL-XF9 | DhFirstValid | 3.0 | CXL 4.0 4.3.4 | in a Data Header slot format (G / H / HS 12 to 15) the first message has its valid bit set |
| CXL-XF10 | AlmpPlacement256 | 3.0 | CXL 4.0 5.2 | in a 256B flit the four ALMP bytes are flit bytes 2 to 5 (Flit Type 11b) and the rest of the flit data is zero |
| CXL-XF11 | LoptConsume | 3.0 | CXL 4.0 6.2.3.1.2, Table 6-7 | a Latency-Optimized flit half is consumed only if its CRC passed, at most once (a half consumed from the original flit is dropped from the retransmitted flit), and the odd half only after the even half |
| CXL-XF12 | CreditAccounting256 | 1.0 | CXL 4.0 4.3.5 | a 256B message is sent only if the transmitter holds a credit of its channel; credits are returned in the CRD field in the encodings of Table 4-19 |
| CXL-XF13 | FlitCrc256 | 3.0 | CXL 4.0 6.2.3.1, 6.2.3.1.2.1, 6.2.3.2 | the CRC of a 256B flit (8 bytes over bytes 0 to 241; two 6-byte CRCs, one per 128-byte half, in a Latency-Optimized flit) matches the flit as sent, unless the transmitter inverted every bit of the CRC field for containment |
| CXL-XF14 | FlitFec256 | 4.0 | CXL 4.0 6.2.3.1, PCIe 6.0 4.2.3.4.4 | the six FEC bytes of a 256B flit are the 3-way interleaved ECC of the other 250 bytes of the flit as sent (generated after the CRC, over the corrupted CRC when the CRC was inverted) |
| CXL-XF15 | FlitSeq | 4.0 | CXL 4.0 6.2.3.1, Table 6-5; PCIe 6.0 4.2.3.4.2.1 | a payload flit with Replay Command 00b carries an explicit Flit Sequence Number: consecutive numbers 1 to 1023 (rolling over from 1023 to 1) for new flits, the original number for a retransmitted flit |
| CXL-XF16 | AckNakFlit | 3.0 | CXL 4.0 6.2.3.1, Table 6-5; PCIe 6.0 4.2.3.4.2.1 | an Ack flit (Replay Command 01b) or Standard Nak flit (10b) carries the Flit Sequence Number of the last valid flit received: a Nak exactly that number, an Ack that number or at most 3 flits earlier (the Ack is composed before later flits arrive, defined here), never a later one |
| CXL-XF17 | NakOwed | 3.1 | CXL 4.0 6.2.3.2; PCIe 6.0 4.2.3.4.2.1 | a flit received invalid (CRC bad after the FEC) or out of sequence is discarded and answered with one Nak flit within a bounded time (defined here), which requests the replay |
| CXL-XF18 | ReplayFlits | 1.0 | CXL 4.0 6.2.3.1; PCIe 6.0 4.2.3.4.2.1 | after a Nak (or REPLAY_TIMER expiry) the transmitter retransmits the unacknowledged flits, oldest first, in order, with their original sequence numbers and unchanged content (the Prior Flit Type bit describes the flit before it on the wire), and starts within a bounded time (defined here) |
| CXL-XF19 | AckOwed | 3.0 | CXL 4.0 6.2.3.1; PCIe 6.0 4.2.3.4.2.1 | valid flits are acknowledged with an Ack flit within a bounded time (defined here) |
| CXL-ID1 | IdeMac | 2.0 | CXL 4.0 11.3.1, 11.3.4 | the 96-bit MAC of a MAC epoch is the AES-GCM tag (A = the flit headers, P = the plaintext of the epoch's flits, the default IV construction with the invocation counter starting at 1 for each key) of the epoch |
| CXL-ID2 | IdeEpoch | 3.0 | CXL 4.0 11.3.5.3, 11.3.6 | every MAC epoch carries the Aggregation Flit Count of protocol flits (5 in Containment mode, 128 in Skid mode) except an epoch that ended early with an IDE.TMAC flit, which is sent only when fewer than the Aggregation Flit Count of flits are in the epoch |
| CXL-ID3 | IdeMacWindow | 1.0 | CXL 4.0 11.3.5.3 | the MAC header of an epoch arrives within six protocol flits after the end of the epoch (at most five flits of the next epoch precede it) |
| CXL-ID4 | IdeKeyRefresh | 3.0 | CXL 4.0 11.3.7 | IDE.Start is sent only between MAC epochs and at least the Tx Key Refresh Time of IDE.Idle flits follow it before the first protocol flit protected by the new key |
| CXL-VR1 | ViralCrcError | 1.0 | CXL 4.0 4.2.9 | when an agent detects viral locally, its CXL.cachemem link layer forces a CRC error on the next outgoing flit (an LLCRD flit with a CRC error when there is no traffic to send); defined here: within 3 transmitted flits of the viral event |
| CXL-VR2 | ViralInRetryAck | 2.0 | CXL 4.0 4.2.9, Table 4-10 | the RETRY.Ack an agent in the viral state generates as part of the CRC error recovery carries the viral status |
| CXL-SW1 | SwForwardRoute | 2.0 | CXL 4.0 8.2.4.20.8, 9.13.1 | a switch forwards an M2S request on the Downstream Port whose Port Number the Upstream Port's HDM decoder Target List gives for the interleave way of the address, and that port is bound to a vPPB |
| CXL-SW2 | SwResponseTag | 1.0 | CXL 4.0 3.3.9, 3.3.10 | an S2M NDR / DRS the switch sends on the Upstream Port carries the Tag of the M2S request it answers and comes from the Downstream Port the request went to (or from the switch itself for a request it did not forward) |
| CXL-SW3 | SwNoForwardMiss | 2.0 | CXL 4.0 8.2.4.20.13 | an M2S request that no committed HDM decoder of the Upstream Port decodes is not forwarded to any Downstream Port: writes are dropped, reads return all 1s (Poison On Decode Error Enable = 0) |
| CXL-SW4 | SwCfgRoute | 2.0 | CXL 4.0 8.1.5.3; PCIe 6.0 7.3.2 | a configuration request is routed by bus number: a Type 1 request whose bus number lies in a Downstream Switch Port's Secondary Bus Number to Subordinate Bus Number range is forwarded on that port (as Type 0 when it equals the Secondary Bus Number), a Type 1 request to the Upstream Port's Secondary Bus Number addresses the Downstream Port with that Device Number, and a request outside every range is not forwarded |
| CXL-GP1 | GpfFormat | 2.0 | CXL 4.0 9.8, 3.1.2, Table 3-1 | a GPF message is a CXL PM VDM with PM Logical Opcode 06h: Parameter bit 0 is REQUEST (set) or RESPONSE_N (clear) and no other Parameter bit is set; the GPFType bits are set only in a Phase 1 request and the reserved payload bits are clear |
| CXL-GP2 | GpfBarrier | 2.0 | CXL 4.0 9.8.1 | the host sends the Phase 2 request only after the Phase 1 response (or the GPF timeout): a barrier separates the two phases, and a request goes only to a device after the first phase was sent |
| CXL-GP3 | GpfResponds | 3.0 | CXL 4.0 9.8.2 | a device responds to every GPF request message, within the timeout configured by software (defined here: 20 us in the runs) |
| CXL-GP4 | GpfQuiesce | 2.0 | CXL 4.0 9.8.2 | after a GPF Phase 1 request the device injects no new CXL.cache transaction except cache write backs |
| CXL-GP5 | GpfNoCredit | 3.0 | CXL 4.0 9.8.1 | GPF messages use no credit: a CREDIT_RTN message is not sent in response to a GPF request |
| CXL-IO1 | DevDvsecHeader | 3.1 | CXL 4.0 8.1.3, Table 8-4 | the PCIe DVSEC for CXL Devices has DVSEC Vendor ID 1E98h, DVSEC ID 0000h, DVSEC Length 03Ch and, for a device that is not an RCD, DVSEC Revision 1h or higher |
| CXL-IO2 | IoCapable | 3.0 | CXL 4.0 8.1.3.1, Table 8-5 | DVSEC CXL Capability.IO_Capable is 1 |
| CXL-IO3 | HdmCount | 3.0 | CXL 4.0 8.1.3.1, Table 8-5 | DVSEC CXL Capability.HDM_Count is 00b if Mem_Capable = 0, and 01b or 10b (not 00b, not 11b) if Mem_Capable = 1 |
| CXL-IO4 | ViralCapable | 3.0 | CXL 4.0 8.1.3.1, Table 8-5 | DVSEC CXL Capability.Viral_Capable is 1 for all devices |
| CXL-IO5 | CacheWbInvCapable | 3.0 | CXL 4.0 8.1.3.1, Table 8-5 | a device that is not an RCD and is CXL.cache capable sets Cache Writeback and Invalidate Capable |
| CXL-IO6 | IoEnableReadsOne | 2.0 | CXL 4.0 8.1.3.2, Table 8-6 | DVSEC CXL Control.IO_Enable always reads 1 and a write cannot clear it |
| CXL-IO7 | ConfigLock | 3.0 | CXL 4.0 8.1.3.2, 8.1.3.6 | while CONFIG_LOCK is set the RWL fields of the DVSEC CXL Control register read back unchanged by writes |
| CXL-IO8 | LockReset | 2.0 | CXL 4.0 8.1.3.6, Table 8-10 | CONFIG_LOCK is cleared by a Conventional Reset and is unaffected by CXL Reset |
| CXL-IO9 | Control2Strobes | 2.0 | CXL 4.0 8.1.3.4, Table 8-8 | Initiate Cache Write Back and Invalidation and Initiate CXL Reset of DVSEC CXL Control2 always read 0 |
| CXL-IO10 | CacheInvalidRead | 2.0 | CXL 4.0 8.1.3.5, Table 8-9 | DVSEC CXL Status2.Cache Invalid reads 0 while Disable Caching = 0 |
| CXL-IO11 | ResetStatusClear | 3.0 | CXL 4.0 8.1.3.5, Table 8-9 | the device clears CXL Reset Complete and CXL Reset Error when Initiate CXL Reset goes from 0 to 1, before the reset flow |
| CXL-IO12 | InfoValid1s | 3.0 | CXL 4.0 8.1.3.8.2, Table 8-13 | Memory_Info_Valid of a CXL.mem device is set within 1 second of reset deassertion |
| CXL-IO13 | PmInit100ms | 2.0 | CXL 4.0 8.1.3.5, Table 8-9 | Power Management Initialization Complete is set within 100 ms of link-up (software may conclude failure after that) |
| CXL-IO14 | FlexDvsecHeader | 4.0 | CXL 4.0 8.2.1.3, Table 8-65 | the DVSEC for Flex Bus Port has Vendor ID 1E98h, ID 0007h, Length 020h and, outside an RCD / RCH, DVSEC Revision 1h or higher |
| CXL-IO15 | FlexControlSampled | 2.0 | CXL 4.0 8.2.1.3.2 | the Flex Bus physical layer advertises the DVSEC Flex Bus Port Control value sampled at the exit from Detect; later changes are ignored until the next Detect exit |
| CXL-IO16 | FlexStatusMatches | 2.0 | CXL 4.0 8.2.1.3.3, Table 8-68 | the DVSEC Flex Bus Port Status enabled bits (Cache, IO, Mem, 68B Flit and VH) equal the outcome of the alternate protocol negotiation |
| CXL-IO17 | LocatorHeader | 3.0 | CXL 4.0 8.1.9, Table 8-49 | the Register Locator DVSEC has Vendor ID 1E98h, DVSEC ID 0008h and DVSEC Revision 0h |
| CXL-IO18 | LocatorBlockOnce | 2.0 | CXL 4.0 8.1.9 | each register block identifier occurs once in the Register Locator DVSEC (except Designated Vendor Specific and CPMU) |
| CXL-IO19 | LocatorFields | 3.0 | CXL 4.0 8.1.9.1, Table 8-50 | a Register Locator Offset Low entry has its reserved bits [7:3] cleared, a defined BIR (000b to 101b) and a 64-KB aligned block offset |
| CXL-IO20 | LocatorEmpty | 4.0 | CXL 4.0 8.1.9.2, Table 8-52 | the Register Offset High of an empty entry (identifier 00h) is cleared |
| CXL-IO21 | BlockInBar | 3.0 | CXL 4.0 8.1.9 | each register block is contained within the address range covered by its BAR |
| CXL-IO22 | Func0Dvsecs | 4.0 | CXL 4.0 8.1.3, 8.1.9 | Function 0 of a CXL device carries the DVSEC for CXL Devices, the DVSEC for Flex Bus Port and the Register Locator DVSEC |
| CXL-IO23 | ClassHwInit | 2.0 | CXL 4.0 8.1.3.1, Table 8-5 | a function with the CXL memory device class code sets Mem_HwInit_Mode |
| CXL-IO24 | NoIntx | 3.0 | CXL 4.0 3.1.1 | a Function that participates in CXL.cache or CXL.mem does not generate INTx messages |
| CXL-IO25 | PmVdmFormat | 1.0 | CXL 4.0 3.1.2 | a CXL power management message is a Vendor Defined Type 0 message with data, Vendor ID 1E98h, VDM Code 68h in byte 15 and a 4-DWORD payload |
| CXL-CA1 | D2hReqOpcode | 3.0 | CXL 4.0 3.2.4.2, Table 3-22 | a D2H request uses an opcode of Table 3-22 (RdCurr 00001b .. WrInv 01110b, CacheFlushed 10000b); the other encodings are reserved |
| CXL-CA2 | D2hRspOpcode | 1.0 | CXL 4.0 3.2.4.3, Table 3-25 | a D2H response uses an opcode of Table 3-25 (RspIHitI, RspVHitV, RspIHitSE, RspSHitSE, RspSFwdM, RspIFwdM, RspVFwdV) |
| CXL-CA3 | H2dReqOpcode | 1.0 | CXL 4.0 3.2.3.3, Table 3-17 | an H2D request (snoop) is SnpData (001b), SnpInv (010b) or SnpCur (011b) |
| CXL-CA4 | H2dRspOpcode | 1.0 | CXL 4.0 3.2.4.5, Table 3-27 | an H2D response uses an opcode of Table 3-27 (WritePull 0001b, GO 0100b, GO_WritePull 0101b, ExtCmp 0110b, GO_WritePull_Drop 1000b, Fast_GO_WritePull 1101b, GO_ERR_WritePull 1111b); a GO carries a cache state of Table 3-20 |
| CXL-CA5 | CqidUnique | 1.0 | CXL 4.0 3.2.3, Table 3-13 | the CQID of a D2H request is not reused while that request is outstanding (until its final H2D response has been received) |
| CXL-CA6 | BuriedState | 3.0 | CXL 4.0 3.2.5.15, Table 3-28 | a D2H request opcode is issued only for a buried cache state Table 3-28 allows (no Read in M/E/S, DirtyEvict only in M, CleanEvict in E or S, CleanEvictNoData in E or S, RdOwnNoData in S or I, CacheFlushed only with all lines I) |
| CXL-CA7 | ReqRspMapping | 1.0 | CXL 4.0 3.2.4.2, Table 3-23 | the H2D response to a D2H request is one Table 3-23 lists for that request (e.g. RdShared: GO-Err, GO-I, GO-S; ItoMWr: GO_WritePull, GO_ERR_WritePull; WrInv: WritePull, GO-Err, GO-I) |
| CXL-CA8 | SnoopRspMapping | 3.0 | CXL 4.0 3.2.4.4, Table 3-26 | the D2H response to an H2D snoop is one Table 3-26 lists for that snoop (SnpData: RspIHitI, RspSHitSE, RspSFwdM, RspIFwdM; SnpInv: RspIHitI, RspIHitSE, RspIFwdM; SnpCur: all but RspIHitSE) |
| CXL-CA9 | SingleDataResponse | 2.0 | CXL 4.0 3.2.5.14 item 7 | the Host does not send two cacheline data responses to the same device request |
| CXL-CA10 | SnoopSerialize | 1.0 | CXL 4.0 3.2.5.14 item 11 | the Host does not send a second snoop to an address until all responses (and data) of the prior snoop are collected |
| CXL-CA11 | SnoopBeforeGo | 4.0 | CXL 4.0 3.2.5.14 item 5 | the Host does not send a snoop for an address for which it has sent read data but not yet the GO |
| CXL-CA12 | BogusWrite | 1.0 | CXL 4.0 3.2.5.14 item 6 | the data of a WritePull answering a write request other than an Evict (WrInv, WOWrInv*, ItoMWr, WrCur) is never marked Bogus |
| CXL-CA13 | CacheFlushedState | 2.0 | CXL 4.0 3.2.5.15 | the device does not issue CacheFlushed while any cacheline is buried in Modified, Exclusive or Shared state |
| CXL-CA14 | WritePullData | 1.0 | CXL 4.0 3.2.4.5 | data is always sent for a WritePull (GO_WritePull, WritePull, Fast_GO_WritePull): a D2H data header with the pull's UQID follows |
| CXL-CM1 | M2sReqOpcode | 1.0 | CXL 4.0 3.3.5, Table 3-35 | an M2S Req uses a MemOpcode of Table 3-35 (MemInv 0000b, MemRd 0001b, MemRdData 0010b, MemRdFwd 0011b, MemWrFwd 0100b, MemSpecRd 1000b, MemInvNT 1001b, MemClnEvct 1010b); the TEE variants (0101b-0111b, 1011b-1111b) only with the TEE Security Protocol enabled |
| CXL-CM2 | M2sRwdOpcode | 1.0 | CXL 4.0 3.3.6, Table 3-41 | an M2S RwD uses a MemOpcode of Table 3-41 (MemWr 0001b, MemWrPtl 0010b, BIConflict 0100b, MemRdFill 0101b); the TEE variants and reserved encodings only with the TEE Security Protocol enabled / never |
| CXL-CM3 | MetaEncoding | 3.1 | CXL 4.0 3.3.5, Tables 3-36, 3-37 | MetaField is 00b (Meta0-State), 01b (EMS) or 11b (No-Op), never 10b; MetaValue of Meta0-State is I 00b, E-No-Op 01b, A 10b or S 11b |
| CXL-CM4 | SnpTypeEncoding | 1.0 | CXL 4.0 3.3.5, Table 3-38 | SnpType is No-Op 000b, SnpData 001b, SnpCur 010b or SnpInv 011b |
| CXL-CM5 | ReqUsage | 1.0 | CXL 4.0 3.3.5, Table 3-39 | an M2S Req uses the MetaField / MetaValue / SnpType combination Table 3-39 gives for its MemOpcode, and is answered with the NDR (Cmp, Cmp-S, Cmp-E) and DRS (MemData) that row gives |
| CXL-CM6 | RwdUsage | 1.0 | CXL 4.0 3.3.6, Table 3-42 | an M2S RwD MemWr / MemWrPtl uses the MetaValue / SnpType combination Table 3-42 gives and is answered with a Cmp |
| CXL-CM7 | NdrOpcode | 1.0 | CXL 4.0 3.3.9, Table 3-50 | an S2M NDR uses an opcode of Table 3-50 (Cmp 000b, Cmp-S 001b, Cmp-E 010b, Cmp-M 011b, BI-ConflictAck 100b); the TEE variants (101b-111b) only with the TEE Security Protocol enabled |
| CXL-CM8 | DrsOpcode | 1.0 | CXL 4.0 3.3.10, Table 3-53 | an S2M DRS uses an opcode of Table 3-53 (MemData 000b, MemData-NXM 001b; MemDataTEE 010b only with the TEE Security Protocol enabled; 011b-111b are reserved) |
| CXL-CM9 | TagMatch | 1.0 | CXL 4.0 3.3.9, 3.3.10 | every S2M NDR and DRS carries the Tag of an outstanding M2S request (Tags need not be unique), and each request is answered once per response class (one NDR; one DRS for a read) |
| CXL-CM10 | LdIdSld | 2.0 | CXL 4.0 3.3.5, Table 3-34 | a single logical device (SLD) carries LD-ID 0 in every M2S and S2M message (the field is for Multiple-Logical Devices) |
| CXL-CM11 | NxmResponse | 3.2 | CXL 4.0 3.3.11, Table 3-55 | a read to non-existent memory is answered with MemData-NXM and a write, MemInv, MemInvNT or MemClnEvct with Cmp |
| CXL-CM12 | BiOpcodes | 3.0 | CXL 4.0 3.3.8, 3.3.7, Tables 3-45, 3-47 | an S2M BISnp uses BISnpCur 0000b, BISnpData 0001b, BISnpInv 0010b or their Blk (01xxb) / TEE variants; an M2S BIRsp uses BIRspI 0000b, BIRspS 0001b, BIRspE 0010b or the Blk variants |
| CXL-CM13 | BiTagMatch | 3.0 | CXL 4.0 3.3.7, 3.3.8 | a BIRsp carries the BITag (and BI-ID) of an outstanding BISnp, each BISnp is answered once, and BITags of outstanding BISnp are unique |
| CXL-CM14 | BiBlkAddress | 3.0 | CXL 4.0 3.3.8, Table 3-48 | the Blk variants of BISnp carry Address[7:6] 01b, 10b or 11b (00b is reserved); the non-Blk variants carry Address[7:6] = 00b |
| CXL-CM15 | BiConflict | 3.1 | CXL 4.0 3.3.6, 3.5.1 | a BIConflict (M2S RwD) is answered with a BI-ConflictAck (S2M NDR) carrying its Tag |
| CXL-CM16 | BiOnly256 | 3.0 | CXL 4.0 3.3.3, 4.3 | BISnp and BIRsp messages exist only in 256B Flit mode (the 68B slot formats have no BI channel) |
| CXL-DV1 | DecoderCountLimit | 3.0 | CXL 4.0 8.2.4.20.1, Table 8-116 | a CXL device advertises 1, 2, 4, 6, 8 or 10 HDM decoders (Decoder Count 0h to 5h), never more than 10; the other encodings are reserved for devices |
| CXL-DV2 | Type3HasHdm | 3.0 | CXL 4.0 8.2.4.20 | a Type 3 device that is not an eRCD carries one CXL HDM Decoder Capability structure (Capability ID 5) in its component registers |
| CXL-DV3 | CommitChecks | 2.0 | CXL 4.0 8.2.4.20.12 | committing a decoder with Lock On Commit = 1 first checks: base >= limit of the previous decoder, no wraparound, a size that is a multiple of 3 for IW >= 8, the previous decoder committed; a failing decoder sets Error Not Committed and not Committed |
| CXL-DV4 | CommitTime | 2.0 | CXL 4.0 8.2.4.20.12 | the decoder logic sets Committed or Error Not Committed within 10 ms of a write to the Commit bit |
| CXL-DV5 | LockOnCommit | 2.0 | CXL 4.0 8.2.4.20.13 | with Lock On Commit = 1 and Committed = 1 the RWL fields of the decoder (Base, Size, Control, Target List) are read only |
| CXL-DV6 | CommitOrder | 2.0 | CXL 4.0 8.2.4.20.12 | decoder m+1 is not committed (with Lock On Commit) before decoder m |
| CXL-DV7 | ZeroSizeDecoder | 2.0 | CXL 4.0 8.2.4.20.12 | a committed decoder of size 0 does not participate in HDM decode |
| CXL-DV8 | HpaToDpa | 2.0 | CXL 4.0 9.13.1, 8.2.4.20 | a device decoder converts an HPA to a DPA by removing the interleave bits from every HPA a committed decoder decodes (Base <= HPA < Base + Size): DPA = ((HPA - base) / (ways * 2^(8+IG))) * 2^(8+IG) + (HPA - base) mod 2^(8+IG) (+ the decoder DPA base; the way is not checked by a device) |
| CXL-DV9 | LegalInterleave | 3.0 | CXL 4.0 9.13.1, 8.2.4.20.7 | Interleave Ways are 1, 2, 3, 4, 6, 8, 12 or 16 (IW 0h-4h, 8h-Ah) and Interleave Granularity 256 B to 16 KB (IG 0h-6h); a decoder with another encoding does not commit |
| CXL-DV10 | HdmRsvdBits | 4.0 | CXL 4.0 8.2.4.20.3 - 8.2.4.20.6 | bits [27:0] of the Memory Base Low and Size Low registers are reserved: they read 0 and ignore writes (base and size are multiples of 256 MB) |
| CXL-DV11 | DecodeErrorRead | 2.0 | CXL 4.0 8.2.4.20.2, Table 8-117 | a read to an address no decoder positively decodes returns all 1s data (Poison On Decode Error Enable = 0) or a poisoned data response (= 1) |
| CXL-DV12 | DecodeErrorWrite | 2.0 | CXL 4.0 8.2.4.20.2, Table 8-118 | a write to an address no decoder positively decodes is dropped and answered with a No Data Response (Cmp) whatever Poison On Decode Error Enable says |
| CXL-DV13 | HdmEnableSelects | 2.0 | CXL 4.0 8.2.4.20.2, Table 8-118 | with HDM Decoder Enable = 1 a device decodes CXL.mem with the HDM decoders and not with the DVSEC range registers (with 0 it uses the DVSEC range registers) |
| CXL-DV14 | NxmCapable | 3.0 | CXL 4.0 8.2.4.20.1, Table 8-116 | a 256B Flit mode capable component sets MemData-NXM Capable in the HDM Decoder Capability register |
| CXL-DV15 | CapArrayHeader | 3.0 | CXL 4.0 8.2.4, Table 8-74 | the CXL.cachemem capability array starts with a header (Capability ID 0001h, version >= 1, Array_Size = number of entries) followed by capability headers; a NULL capability (ID 0) is skipped |
| CXL-DV16 | MailboxType | 3.2 | CXL 4.0 8.2.9.4.3, Table 8-205 | the Mailbox Capabilities Type of a memory device is 001b (memory device commands) and a command with the CXL vendor ID or 0000h is a CXL-defined command |
| CXL-DV17 | TargetRangeType | 3.1 | CXL 4.0 8.2.4.20.1, Table 8-116 | for a device whose Supported Coherency Models is Device Coherent the Target Range Type of a committed decoder is 0, for Host-only Coherent it is 1 |
| CXL-DV18 | DevTypeProtocols | 2.0 | CXL 4.0 2.1, 3.1 | a Type 1 device (CXL.io + CXL.cache) carries no CXL.mem messages, a Type 3 device (CXL.io + CXL.mem) carries no CXL.cache messages; a Type 2 device carries all three |
| CXL-DV19 | DevTypeHdm | 2.0 | CXL 4.0 8.2.4, Table 8-74 | a Type 1 device has no HDM Decoder Capability structure, a Type 2 or Type 3 device does |
| CXL-RT1 | RetryFraming | 1.0 | CXL 4.0 4.2.8.4 | a RETRY.Req sequence and a RETRY.Ack sequence are five RETRY.Frame flits immediately followed by the RETRY.Req / RETRY.Ack flit |
| CXL-RT2 | RetryReqAfterError | 2.0 | CXL 4.0 4.2.8.5.3 | a link layer that received a flit with a CRC error sends the RETRY.Req sequence with priority over all other flits except an all-data flit sequence |
| CXL-RT3 | RetryReqEseq | 1.0 | CXL 4.0 4.2.8.3 | RETRY.Req carries the receiver's ESeq: the number of error-free retryable flits received, modulo the peer's wrap value + 1 |
| CXL-RT4 | RetryNumRetry | 1.0 | CXL 4.0 4.2.8.5.1 | NUM_RETRY of successive RETRY.Req flits of one retry sequence increments by one and restarts at 0 after a successful retry |
| CXL-RT5 | RetryAckSent | 1.0 | CXL 4.0 4.2.8.5.3 | an error-free RETRY.Req sequence is answered with a RETRY.Ack sequence with priority, echoing NUM_RETRY and ESeq; a RETRY.Ack sequence is sent only after a RETRY.Req |
| CXL-RT6 | ReplayContent | 1.0 | CXL 4.0 4.2.8.1, 4.2.8.3 | after the RETRY.Ack sequence the flits from the requested ESeq on are retransmitted from the retry buffer in order, unchanged, before any new flit |
| CXL-RT7 | RetryTimeout | 1.0 | CXL 4.0 4.2.8.5.1, 4.2.8.5.2 | without a RETRY.Ack the RETRY.Req sequence is repeated once TIMEOUT transmitted flits have passed (TIMEOUT suggested >= 4096, defined here), not before |
| CXL-RT8 | RetryEscalation | 3.0 | CXL 4.0 4.2.8.5.1 | after MAX_NUM_RETRY unanswered RETRY.Req the link layer asks the physical layer to retrain (RETRY_PHY_REINIT); after MAX_NUM_PHY_REINIT of those it aborts (suggested >= Ah, defined here) |
