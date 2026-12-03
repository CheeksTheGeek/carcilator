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
| CXL-RT1 | RetryFraming | 1.0 | CXL 4.0 4.2.8.4 | a RETRY.Req sequence and a RETRY.Ack sequence are five RETRY.Frame flits immediately followed by the RETRY.Req / RETRY.Ack flit |
| CXL-RT2 | RetryReqAfterError | 2.0 | CXL 4.0 4.2.8.5.3 | a link layer that received a flit with a CRC error sends the RETRY.Req sequence with priority over all other flits except an all-data flit sequence |
| CXL-RT3 | RetryReqEseq | 1.0 | CXL 4.0 4.2.8.3 | RETRY.Req carries the receiver's ESeq: the number of error-free retryable flits received, modulo the peer's wrap value + 1 |
| CXL-RT4 | RetryNumRetry | 1.0 | CXL 4.0 4.2.8.5.1 | NUM_RETRY of successive RETRY.Req flits of one retry sequence increments by one and restarts at 0 after a successful retry |
| CXL-RT5 | RetryAckSent | 1.0 | CXL 4.0 4.2.8.5.3 | an error-free RETRY.Req sequence is answered with a RETRY.Ack sequence with priority, echoing NUM_RETRY and ESeq; a RETRY.Ack sequence is sent only after a RETRY.Req |
| CXL-RT6 | ReplayContent | 1.0 | CXL 4.0 4.2.8.1, 4.2.8.3 | after the RETRY.Ack sequence the flits from the requested ESeq on are retransmitted from the retry buffer in order, unchanged, before any new flit |
| CXL-RT7 | RetryTimeout | 1.0 | CXL 4.0 4.2.8.5.1, 4.2.8.5.2 | without a RETRY.Ack the RETRY.Req sequence is repeated once TIMEOUT transmitted flits have passed (TIMEOUT suggested >= 4096, defined here), not before |
| CXL-RT8 | RetryEscalation | 3.0 | CXL 4.0 4.2.8.5.1 | after MAX_NUM_RETRY unanswered RETRY.Req the link layer asks the physical layer to retrain (RETRY_PHY_REINIT); after MAX_NUM_PHY_REINIT of those it aborts (suggested >= Ah, defined here) |
