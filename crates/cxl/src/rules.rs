// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL rule catalogue. Every rule names the clause of the current text (CXL 4.0 unless stated), a one-sentence statement and an ANCHOR: a short phrase that
//! occurs verbatim (whitespace normalised) in the specification text the rule is taken from. `tools/cxl/hist.py` searches the seven revision texts for the anchor and
//! writes `src/hist_data.rs` / `docs/ref/cxl/history.md`: the revision a rule first appeared in and its clause in every revision that has it. The anchor is NOT
//! the rule's text; it is the evidence for the revision history. "defined here" in a citation marks a number or choice the specification leaves open.
//!
//! Families: `FB` Flex Bus link training (6.4), `F6` 68B flit and CRC (4.2, 6.2.2), `LL` CXL.cachemem link layer: credits, init, packing (4.2), `RT` link layer retry (4.2.8),
//! `AM` ARB/MUX and ALMPs (5), `F2` 256B flits (4.3, 6.2.3), `IO` CXL.io on PCIe Flit Mode (3.1, 8.1), `CA` CXL.cache (3.2), `CM` CXL.mem (3.3), `DV` device types, HDM
//! decoders and component registers (2, 8.2, 9.13).

/// Define the rule enum with stable IDs, citations, statements and revision-history anchors.
#[macro_export]
macro_rules! cxl_rules {
    ($(#[$m:meta])* $vis:vis enum $En:ident { $($v:ident => ($id:literal, $cite:literal, $txt:literal, $anchor:literal)),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis enum $En { $($v),* }
        impl $En {
            pub const ALL: &'static [$En] = &[$($En::$v),*];
            /// Stable catalogue ID, e.g. `CXL-FB4`.
            pub fn id(self) -> &'static str { match self { $($En::$v => $id),* } }
            /// Clause of the current text, or `defined here`.
            pub fn cite(self) -> &'static str { match self { $($En::$v => $cite),* } }
            /// The rule as a sentence.
            pub fn text(self) -> &'static str { match self { $($En::$v => $txt),* } }
            /// Phrase searched in the revision texts for the history (empty for rules defined here).
            pub fn anchor(self) -> &'static str { match self { $($En::$v => $anchor),* } }
            /// Rule from its catalogue ID.
            pub fn from_id(s: &str) -> Option<$En> { match s { $($id => Some($En::$v),)* _ => None } }
        }
        impl periph::rules::HasId for $En {
            fn rid(self) -> &'static str { self.id() }
        }
    };
}

cxl_rules! {
    /// A CXL protocol rule.
    pub enum Rule {
        // ---- FB: Flex Bus link training (6.4) -------------------------------------------------------------------------------
        TsFixedFields => ("CXL-FB1", "CXL 4.0 6.4.1.1, Table 6-9", "a modified TS1/TS2 used for Flex Bus negotiation has Training Control bits [7:6] = 11b, symbols 8-9 Usage = 010b with Alternate Protocol ID 000b (Flex Bus) and symbols 10-11 = 1E98h", "Value is 11b"),
        TsIdentifier => ("CXL-FB2", "CXL 4.0 6.4.1.1, Table 6-9", "symbols 6 and 7 of a modified TS1 are 4Ah (TS1 identifier, Phase 1) and of a modified TS2 are 45h (TS2 identifier, Phase 2), equal in both symbols", "TS1 Identifier during Phase 1 of Flex Bus mode"),
        UpRespondsAfterDp => ("CXL-FB3", "CXL 4.0 6.4.1.1", "the Downstream Port initiates alternate protocol negotiation: the Upstream Port sends no modified TS1 / TS2 for Flex Bus before the Downstream Port has", "initiates the negotiation process by sending TS1 Ordered Sets"),
        DpTs2Stable => ("CXL-FB4", "CXL 4.0 6.4.1.1", "the Downstream Port sets the Flex Bus enable bits identically in the 16 consecutive modified TS2 Ordered Sets sent before it leaves Configuration.Complete", "must set the Flex Bus enable bits identically in the 16"),
        UpTs2Echo => ("CXL-FB5", "CXL 4.0 6.4.1.1", "negotiation completes only if the Flex Bus enable bits in the eight consecutive modified TS2 received by the Downstream Port match what it transmitted; otherwise it logs the error and the LTSSM returns to Detect", "match what it transmitted"),
        IoWithVh => ("CXL-FB6", "CXL 4.0 6.4.1.1, Table 6-11", "the CXL.io Capable/Enable bit is 1 whenever the CXL 68B Flit and VH Capable/Enable bit is 1", "This bit must be set to 1 if the CXL 68B Flit and VH"),
        PcieCxlExclusive => ("CXL-FB7", "CXL 4.0 6.4.1.1, Table 6-11 note 1", "in Phase 2 the PCIe mode enable and the CXL mode enables (CXL.io, CXL.mem, CXL.cache, 68B Flit and VH) are mutually exclusive", "PCIe mode and CXL mode are mutually exclusive"),
        No68WithFlit => ("CXL-FB8", "CXL 4.0 6.4.1.1, Table 6-11", "the Downstream Port does not enable CXL 68B Flit and VH in Phase 2 when PCIe Flit mode is enabled", "must not enable this if PCIe Flit mode is enabled"),
        PbrNeedsFlit => ("CXL-FB9", "CXL 4.0 6.4.1.1, Table 6-11", "the Downstream Port does not enable PBR flits when PCIe Flit mode is not enabled", "must not enable PBR flits if PCIe Flit mode is not"),
        LoptNeedsFlit => ("CXL-FB10", "CXL 4.0 6.4.1.1, Table 6-11", "Latency-Optimized 256B Flit is enabled only when PCIe Flit mode is negotiated", "applicable only when PCIe Flit mode is negotiated"),
        MldFromSwitchUp => ("CXL-FB11", "CXL 4.0 6.4.1.1, Table 6-11", "an Upstream Switch Port always advertises 0 in the Multi-Logical Device Capable/Enable bit", "must always advertise 0 in this bit"),
        SyncHeaderBypassRules => ("CXL-FB12", "CXL 4.0 6.4.1.1, 6.4.1.2.1, Table 6-11", "Sync Header Bypass is enabled only at 8, 16 or 32 GT/s, only if every Retimer present is CXL aware, and is never set by a Retimer", "must never set this bit"),
        CxlSpeedFloor => ("CXL-FB13", "CXL 4.0 6.4.1", "CXL mode requires a link speed of at least 8 GT/s: a link that committed to CXL and cannot reach 8 GT/s returns to Detect", "To operate in CXL mode, the link speed must be at least 8 GT/s"),
        EnableAfterL0 => ("CXL-FB14", "CXL 4.0 6.4.1.1", "the physical layer enables the negotiated modes and features only after reaching L0 at 8 GT/s or higher", "enables all the negotiated modes and features only after reaching L0 at 8"),
        VhRcdResolution => ("CXL-FB15", "CXL 4.0 6.4.1.2, Table 6-12", "the link trains to the mode Table 6-12 gives for the upstream / downstream component pair (VH mode, RCD mode, or failed CXL alternate protocol negotiation)", "VH vs. RCD Link Training Resolution"),
        EsrchStatus => ("CXL-FB16", "CXL 4.0 6.4.1.2", "an Upstream Switch Port whose host is not VH capable fails the negotiation in Phase 1 by returning 01b in the Alternate Protocol Negotiation Status field", "responsible for ensuring that CXL alternate protocol negotiation fails"),
        FlitModeResolution => ("CXL-FB17", "CXL 4.0 6.4.1.4, Table 6-13", "the Phase 2 result is PBR Flit mode, Latency-Optimized 256B, Standard 256B or 68B Flit mode as Table 6-13 gives for the modes both sides advertised in Phase 1", "Flit Mode and VH Negotiation"),
        StreamlinedResolution => ("CXL-FB18", "CXL 4.0 6.4.1.7, Table 6-14", "a Streamlined Port is negotiated per Table 6-14: a Streamlined Upstream Port against a non-Streamlined Downstream Port, or without PCIe Flit mode, fails CXL alternate protocol negotiation", "Streamlined Port Negotiation"),
        RetimerPresenceConsistent => ("CXL-FB19", "CXL 4.0 6.4.1.2.1", "Retimer Present / Two Retimers Present sampled in Configuration.Complete equal those sampled in Polling.Configuration; otherwise the Downstream Port logs, goes to Detect and retrains with Sync Header bypass disabled", "inconsistent with the values sampled"),
        FraRetimers => ("CXL-FB20", "CXL 4.0 6.4.1.2.1", "with three or four Four-Retimer-Aware Retimers present, Sync Header bypass is enabled only if Retimer3 (and Retimer4 for four) CXL Aware was received", "Retimer3 CXL Aware bit was not set"),
        IoThrottle => ("CXL-FB21", "CXL 4.0 6.4.1.3.2, Table 6-11", "when the Upstream Port advertised CXL.io Throttle Required, the Downstream Port sends no consecutive CXL.io flits at 64 GT/s and no more than one CXL.io flit in any four consecutive flits at 128 GT/s", "does not support receiving consecutive CXL.io flits"),
        NopHintEncoding => ("CXL-FB22", "CXL 4.0 6.4.1.3.3, Table 6-11", "CXL NOP Hint Info is 00b, 01b or 11b (10b is reserved); a NOP insertion hint is a NAK with sequence number 0, answered with one or two NOP flits as advertised", "NOP Insertion Hint is defined as a NAK with a sequence number of 0"),
        DegradeKeepsMode => ("CXL-FB23", "CXL 4.0 6.4.1.6", "after a speed or width degrade that is still compatible with CXL the link stays in Flex Bus.CXL mode without renegotiating; an incompatible one goes to Detect", "should remain in Flex Bus.CXL mode after exiting recovery"),
        Phase1Capture => ("CXL-FB24", "CXL 4.0 6.4.1.1", "the Downstream Port decides on the capabilities of the first two consecutively received modified TS1 whose Alternate Protocol Negotiation Status indicates support", "first two consecutively received modified TS1"),
        // ---- FL: 68B flit (4.2.2 - 4.2.5, 6.2.2) -----------------------------------------------------------------------------
        FlitCrc => ("CXL-FL1", "CXL 4.0 4.2.8.7", "the 16 CRC bits of a CXL.cachemem flit (flit bits [527:512]) are the CRC-16 with polynomial 1F053h of flit bits [511:0]", "The CRC polynomial to be used is 1F053h"),
        HdrReserved => ("CXL-FL2", "CXL 4.0 4.2.3", "reserved header bits (RV, RSVD) are cleared to 0 by the sender", "should be cleared to 0 by the sender of the packet"),
        SlotFormat => ("CXL-FL3", "CXL 4.0 4.2.3, Table 4-6", "the Slot Format Type fields of a protocol flit use encodings defined for the link direction (111b is reserved; H6 only with IDE; G6 only upstream; G0 data only in slots 1 to 3)", "Slot Format Field Encoding"),
        CtlStatic => ("CXL-FL4", "CXL 4.0 4.2.3, 4.2.6", "a control flit has Type = 1, the LLCTRL and SubType encodings of Table 4-10, CTL_FMT 000b (001b for IDE) and its reserved and static bits cleared", "Control flits have several static bits defined"),
        SzBe => ("CXL-FL5", "CXL 4.0 4.2.3, Table 4-3", "Sz and BE of a flit that starts a data transfer follow Table 4-3: M2S data is always 64 B (Sz = 1), H2D and S2M data never carries Byte Enables (BE = 0)", "Legal Values of Sz and BE Fields"),
        MaxMessages => ("CXL-FL6", "CXL 4.0 4.2.5", "a flit carries at most the maximum number of messages per type (D2H Req 4, Rsp 2, DH 4; S2M NDR 2, DRS 3; H2D Req 2, Rsp 4, DH 4; M2S Req 2, RwD 1)", "The maximum number of messages per type within a flit"),
        TightPacking => ("CXL-FL7", "CXL 4.0 4.2.5", "valid messages are tightly packed: within a slot and within a flit a message occupies the first available location of its type before a later one is used", "Valid messages within a given slot must be tightly packed"),
        DataAfterHeader => ("CXL-FL8", "CXL 4.0 4.2.5", "after a valid data header the next available slot for data (slot 1, 2, 3 or an all-data flit) carries its data, in cacheline chunk order", "will be guaranteed to have data"),
        Rollover => ("CXL-FL9", "CXL 4.0 4.2.5", "rollover chunks go in slots 1 to 3 of the next flit (one, two, three chunks: slot 1; slots 1, 2; slots 1, 2, 3); more than three make the next flit an all-data flit", "If there’s a rollover of more than three 16B data chunks"),
        MdhRules => ("CXL-FL10", "CXL 4.0 4.2.5", "a multi-data-header slot is used only with more than one valid data header, BE = 0 and Sz = 1, only if both agents enabled MDH, and no other data header is in the flit; a non-MDH flit has at most one valid data header", "MDH slots can only be sent for full cacheline transfers"),
        ControlInAllData => ("CXL-FL11", "CXL 4.0 4.2.5", "a control flit is not sent between a protocol flit that expects an all-data flit and that all-data flit", "Control flits cannot be interleaved with all-data flits"),
        ProtocolId => ("CXL-FL12", "CXL 4.0 6.2.2.1, Table 6-2", "the 16-bit Protocol ID of a 68B frame is one of the encodings of Table 6-2 with the same 8-bit encoding in both halves, and matches the content (CXL.cachemem flit, ALMP, NULL)", "An 8-bit encoding with a hamming distance of four is replicated"),
        NullFlit => ("CXL-FL13", "CXL 4.0 6.2.2.1", "a NULL flit has an all 0s payload", "A NULL flit is composed of an all 0s payload"),
        // ---- LL: CXL.cachemem link layer (4.2.6 - 4.2.8.2) ------------------------------------------------------------------
        InitFirst => ("CXL-LL1", "CXL 4.0 4.2.7", "Control-INIT.Param is the first non-RETRY flit a link layer transmits; before it only RETRY flits (Frame, Req, Ack, Idle) are sent", "must be the first non-Control-RETRY flit"),
        InitAfterRx => ("CXL-LL2", "CXL 4.0 4.2.7", "the transmitter sends INIT.Param only after its receiver has received at least one CRC-clean flit; RETRY.Idle flits are sent before it", "wait until the Rx portion of the Link Layer has"),
        InitOnce => ("CXL-LL3", "CXL 4.0 4.2.7", "only a single Control-INIT.Param flit is sent per initialisation", "Only a single Control-INIT.Param flit is sent"),
        InitQuiet => ("CXL-LL4", "CXL 4.0 4.2.7", "from the INIT.Param flit until the peer's INIT.Param has been received only RETRY flits are sent", "can only send Control-RETRY flits"),
        InitParamFields => ("CXL-LL5", "CXL 4.0 4.2.6, Table 4-10", "INIT.Param carries Interconnect Version 0001b or 0010b (0010b above CXL 1.1) and an LLR Wrap Value that gives a Retry Buffer of at least 22 entries (defined here: wrap value >= 21)", "Value after which LLR"),
        CreditAccounting => ("CXL-LL6", "CXL 4.0 4.2.3", "a message is transmitted only if the transmitter holds a credit of its class; a data transfer (header, chunks, Byte Enable slot) takes one credit", "Messages sent on Data channels require a single data credit"),
        CreditEncoding => ("CXL-LL7", "CXL 4.0 4.2.3, Tables 4-4, 4-5", "credit return fields use bit 3 for the protocol and 3 bits for 0, 1, 2, 4, 8, 16, 32 or 64 credits; combinations for channels that do not exist in the direction (upstream M2S Req credit, downstream S2M NDR credit) are not used", "Credits returned for channels not supported by the device or the host should be silently discarded"),
        AckGranularity => ("CXL-LL8", "CXL 4.0 4.2.8.1", "the Ak bit of a flit header acknowledges eight flits: it is set only while at least eight Acks are pending", "a single ACK bit represents eight acknowledgments"),
        FullAck => ("CXL-LL9", "CXL 4.0 4.2.6, 4.2.8.1", "the Full_Ack of an LLCRD flit does not exceed the number of Acks pending", "Full_Ack = {Acknowledge[7:4],Ak,Acknowledge[2:0]}"),
        RetryBufferRoom => ("CXL-LL10", "CXL 4.0 4.2.8.1", "no retryable flit is sent with NumFreeBuf <= 1; with NumFreeBuf = 2 only a flit that returns at least one Ack", "the sender cannot send a Retryable flit"),
        LlcrdForcing => ("CXL-LL11", "CXL 4.0 4.2.8.2", "once ACK_TO_RETURN reaches the Ack Force Threshold the link layer forces an Ack-carrying flit (LLCRD) within a few flit times (defined here: 8)", "Ack Force Threshold"),
        // ---- AM: ARB/MUX (5) -----------------------------------------------------------------------------------------------------
        AlmpFormat => ("CXL-AM1", "CXL 4.0 5.2, Table 5-5", "an ALMP is a one-DWORD packet: byte 0 reserved (0), byte 1 = 08h (vLSM) or 01h (L0p, 256B only), the reserved bits cleared; in 68B Flit mode the DWORD is replicated four times in the lower 16 bytes of the flit, the rest zero", "An ALMP is a 1-DWORD packet"),
        AlmpEncoding => ("CXL-AM2", "CXL 4.0 5.2, Table 5-6", "vLSM ALMP state encodings are those of Table 5-6: Request ALMPs use Active, DAPM, IDLE_L1.0, L2; Status ALMPs use Reset, Active, Active.PMNAK (256B only), IDLE_L1.0, L2, Retrain; the instance is 0001b (CXL.io) or 0010b (CXL.cache and CXL.mem)", "Virtual LSM Instance Number"),
        ActiveHandshake => ("CXL-AM3", "CXL 4.0 5.1.2.2", "entry to Active is a Request / Status exchange in each direction: a Status ALMP{Active} answers a Request ALMP{Active}; a vLSM is Active once it has sent and received an Active Status", "The only valid response to an Active State Request is an Active"),
        FirstAlmpFromDp => ("CXL-AM4", "CXL 4.0 5.1.2.2", "during initial link training the Upstream Port waits for a flit that the physical layer of the Downstream Port did not generate before it sends an ALMP: the first ALMP is from the Downstream Port", "must wait for a non-"),
        FlitsOnlyActive => ("CXL-AM5", "CXL 4.0 5.1.2.2", "a link layer transmits flits only while its vLSM is Active (after the Active exchange and Status synchronisation)", "Once an Active State Status ALMP has been sent and received by a vLSM"),
        PmFromUpstream => ("CXL-AM6", "CXL 4.0 5.1.2.4", "a request to enter a power-management state (L1, L2) is sent only by the ARB/MUX of the Upstream Port", "the request can only be initiated by the ARB/MUX on the Upstream Port"),
        PmNoStatus68 => ("CXL-AM7", "CXL 4.0 5.1.2.6.1", "in 68B Flit mode no State Status ALMP is sent if the PM state is not accepted", "no State Status ALMP is sent if the PM state is not accepted"),
        PmNak256 => ("CXL-AM8", "CXL 4.0 5.1.2.4.2.2", "in 256B Flit mode the Downstream Port answers a PM Request ALMP with a PM Status ALMP or an Active.PMNAK Status ALMP", "must respond to it with either a PM Status ALMP or an Active.PMNAK"),
        PmNakWait => ("CXL-AM9", "CXL 4.0 5.1.2.4.2.2", "the Downstream Port ARB/MUX waits at least 1 us after receiving the PM Request ALMP before it schedules an Active.PMNAK", "must wait for at least 1 us after receiving the PM"),
        PmResponseTime => ("CXL-AM10", "CXL 4.0 5.1.2.4.2.2", "the Downstream Port sends its PM response ALMP within 10 us of receiving the request (strongly recommended; counted in L0, without retry buffer time)", "within 10 us of receiving the request ALMP"),
        PmRetry68 => ("CXL-AM11", "CXL 4.0 5.1.2.4.2.1", "in 68B Flit mode the Upstream Port repeats a PM State Request only after a 1 ms timeout (recovery time not counted)", "after a 1-ms (not including time spent in recovery states) timeout"),
        PmAbort => ("CXL-AM12", "CXL 4.0 5.1.2.4.2.1", "an Active State Request ALMP aborts PM entry before the commit point: the Downstream Port aborts and answers with an Active State Status ALMP", "must abort PM entry and respond with Active State Status ALMP"),
        UnexpectedAlmp => ("CXL-AM13", "CXL 4.0 5.1.2.7", "in 68B Flit mode a State Status ALMP that no State Request prompted (outside Status Synchronisation), or any ALMP other than Status during synchronisation, triggers link Recovery in the receiver", "The vLSM will trigger link Recovery if a State Status ALMP is received"),
        StatusSync => ("CXL-AM14", "CXL 4.0 5.1.2.3", "in 68B Flit mode, on exit from Recovery each vLSM sends a State Status ALMP first, before any other communication of its link layer", "must be performed after Recovery exit"),
        SyncResolution => ("CXL-AM15", "CXL 4.0 5.1.2.3, Table 5-4", "after the Status exchange the vLSM state is the one Table 5-4 gives for the sent and received Status ALMPs", "vLSM State Resolution after Status Exchange"),
        MultiVlsm => ("CXL-AM16", "CXL 4.0 5.1, Table 5-2", "the ARB/MUX resolves the states of the vLSMs to a single request to the physical layer as Table 5-2 gives", "ARB/MUX Multiple vLSM Resolution Table"),
        IoRequired => ("CXL-AM17", "CXL 4.0 5.1.2.1", "the link cannot operate for any other protocol while CXL.io is down: no CXL.cachemem flit is sent while the CXL.io vLSM is not Active", "The link cannot operate for any other protocols if the CXL.io protocol is down"),
        NoAlmpInPcie => ("CXL-AM18", "CXL 4.0 5.2.1", "the ARB/MUX generates no ALMPs when the link operates in PCIe mode", "must disable generation of ALMPs when the Flex Bus link is operating in PCIe mode"),
        L0pOutstanding => ("CXL-AM19", "CXL 4.0 5.1.2.5", "at most one L0p request ALMP is outstanding to the link partner at a time", "must ensure that there is only one outstanding L0p request"),
        L0pResponseTime => ("CXL-AM20", "CXL 4.0 5.1.2.5", "an L0p request ALMP is answered with an L0p ACK or NAK within 1 us (counted in L0, without retry buffer time)", "must respond with an L0p ACK or an L0p NAK to any outstanding L0p"),
        L0pWidth => ("CXL-AM21", "CXL 4.0 5.2, Table 5-7", "an L0p ACK carries the requested width; an ACK whose width differs is a NAK", "If the width encoding in an ACK does not match the requested L0p width"),
        L0pReach => ("CXL-AM22", "CXL 4.0 5.1.2.5", "if the link has not reached the negotiated L0p width 24 ms after the L0p ACK, the ARB/MUX takes the LTSSM to Recovery", "24 ms after the L0p ACK was sent"),
        FlitBoundary => ("CXL-AM23", "CXL 4.0 5.3", "traffic of different CXL protocols is interleaved only at flit boundaries: a 528-bit (68B) or 256-byte flit is not interrupted", "Interleaving of traffic between different CXL protocols is done at the 528-bit flit boundary"),
        VlsmArcs => ("CXL-AM24", "CXL 4.0 5.1, Table 5-3", "vLSM transitions follow Table 5-3: L1 only exits through Retrain, L2 and the link-down states only through Reset, Reset only to Active", "ARB/MUX State Transition Table"),
        // ---- XF: 256B flit (4.3, 6.2.3) ---------------------------------------------------------------------------------------
        FlitType256 => ("CXL-XF1", "CXL 4.0 6.2.3.1.1, Table 6-5", "the Flit Type of a 256B flit is 10b for a CXL.cachemem payload or Empty flit, 01b for CXL.io, 11b for an ALMP and 00b for NOP / IDLE", "indicates whether the flit carries CXL.io traffic"),
        PriorFlitType => ("CXL-XF2", "CXL 4.0 6.2.3.1.1, Table 6-5", "the Prior Flit Type bit is 0 if the previous flit was a NOP or IDLE flit and 1 if it was a payload or Empty flit", "Prior flit was a NOP or IDLE flit"),
        CrdEncoding => ("CXL-XF3", "CXL 4.0 4.3.5, Table 4-19", "the CRD field uses the encodings of Table 4-19: 00h no credit, 01h Empty (CRD[4:0] only), 04h to 08h, 09h to 0Dh, 14h to 18h, 19h to 1Dh; the others are reserved; CRD[15] is reserved", "Credit Returned Encoding"),
        EmptyFlit => ("CXL-XF4", "CXL 4.0 4.3.8.1", "a CXL.cachemem flit with no valid message, no data slot, no control message and no credit return is marked Empty (CRD[4:0] = 01h); an Empty flit carries none of these", "entire flit can be dropped without side effects"),
        SlotFormat256 => ("CXL-XF5", "CXL 4.0 4.3.2, Tables 4-14 to 4-16", "slot formats are those of Tables 4-14 to 4-16 for the direction: formats 8 to 11 of a G-slot and 9 to 11 of an H-slot are reserved, H8 (LLCTRL) only in the H-slot, HS formats only in slot 8 of a Latency-Optimized flit", "Slot formats are defined by a 4-bit field"),
        DhInHSlot => ("CXL-XF6", "CXL 4.0 4.3.4", "a data header is not injected in an H-slot or HS-slot unless the remaining data slots to send are at most 16", "must not inject data headers in H-slots/HS-slots unless"),
        MaxMessages128 => ("CXL-XF7", "CXL 4.0 4.3.4, Table 4-18", "the messages of a kind in any rolling 128B group of slots (AB, BC, CD, DA; Slot 7 in groups B and C of a Latency-Optimized flit) do not exceed the maximum of Table 4-18", "The maximum message rate per 128B group is defined in Table 4-18"),
        TightPacking256 => ("CXL-XF8", "CXL 4.0 4.3.4", "valid messages are tightly packed within groups of up to four slots (0 to 3, 4 to 7, 8 to 11, 12 to 14): a message does not use a later location of its type while an earlier one in the group is free", "The tightly packed rules apply within groups of up to 4"),
        DhFirstValid => ("CXL-XF9", "CXL 4.0 4.3.4", "in a Data Header slot format (G / H / HS 12 to 15) the first message has its valid bit set", "the first message must have the valid bit set"),
        AlmpPlacement256 => ("CXL-XF10", "CXL 4.0 5.2", "in a 256B flit the four ALMP bytes are flit bytes 2 to 5 (Flit Type 11b) and the rest of the flit data is zero", "Bytes 0, 1, 2, and 3 of the ALMP are placed on Bytes 2, 3, 4, and 5"),
        LoptConsume => ("CXL-XF11", "CXL 4.0 6.2.3.1.2, Table 6-7", "a Latency-Optimized flit half is consumed only if its CRC passed, at most once (a half consumed from the original flit is dropped from the retransmitted flit), and the odd half only after the even half", "must not re-consume the even flit half"),
        CreditAccounting256 => ("CXL-XF12", "CXL 4.0 4.3.5", "a 256B message is sent only if the transmitter holds a credit of its channel; credits are returned in the CRD field in the encodings of Table 4-19", "Credit Return"),
        // ---- IO: CXL.io on PCIe Flit Mode (3.1, 8.1) ----------------------------------------------------------------------------
        DevDvsecHeader => ("CXL-IO1", "CXL 4.0 8.1.3, Table 8-4", "the PCIe DVSEC for CXL Devices has DVSEC Vendor ID 1E98h, DVSEC ID 0000h, DVSEC Length 03Ch and, for a device that is not an RCD, DVSEC Revision 1h or higher", "Devices that are not RCDs must implement a DVSEC Revision of 1h or higher"),
        IoCapable => ("CXL-IO2", "CXL 4.0 8.1.3.1, Table 8-5", "DVSEC CXL Capability.IO_Capable is 1", "IO_Capable: If set, indicates that the CXL.io protocol is supported"),
        HdmCount => ("CXL-IO3", "CXL 4.0 8.1.3.1, Table 8-5", "DVSEC CXL Capability.HDM_Count is 00b if Mem_Capable = 0, and 01b or 10b (not 00b, not 11b) if Mem_Capable = 1", "This field must return 00b if Mem_Capable=0"),
        ViralCapable => ("CXL-IO4", "CXL 4.0 8.1.3.1, Table 8-5", "DVSEC CXL Capability.Viral_Capable is 1 for all devices", "indicates that the CXL device supports Viral handling"),
        CacheWbInvCapable => ("CXL-IO5", "CXL 4.0 8.1.3.1, Table 8-5", "a device that is not an RCD and is CXL.cache capable sets Cache Writeback and Invalidate Capable", "All devices that are not RCDs shall set this capability bit when Cache_Capable=1"),
        IoEnableReadsOne => ("CXL-IO6", "CXL 4.0 8.1.3.2, Table 8-6", "DVSEC CXL Control.IO_Enable always reads 1 and a write cannot clear it", "This bit always returns 1"),
        ConfigLock => ("CXL-IO7", "CXL 4.0 8.1.3.2, 8.1.3.6", "while CONFIG_LOCK is set the RWL fields of the DVSEC CXL Control register read back unchanged by writes", "with the RWL attribute become read only"),
        LockReset => ("CXL-IO8", "CXL 4.0 8.1.3.6, Table 8-10", "CONFIG_LOCK is cleared by a Conventional Reset and is unaffected by CXL Reset", "This bit is cleared upon device Conventional Reset"),
        Control2Strobes => ("CXL-IO9", "CXL 4.0 8.1.3.4, Table 8-8", "Initiate Cache Write Back and Invalidation and Initiate CXL Reset of DVSEC CXL Control2 always read 0", "This bit always returns the value of 0 when read by the software"),
        CacheInvalidRead => ("CXL-IO10", "CXL 4.0 8.1.3.5, Table 8-9", "DVSEC CXL Status2.Cache Invalid reads 0 while Disable Caching = 0", "This bit shall read as 0 when Disable Caching=0"),
        ResetStatusClear => ("CXL-IO11", "CXL 4.0 8.1.3.5, Table 8-9", "the device clears CXL Reset Complete and CXL Reset Error when Initiate CXL Reset goes from 0 to 1, before the reset flow", "Device shall clear this bit upon transition of the Initiate CXL Reset bit"),
        InfoValid1s => ("CXL-IO12", "CXL 4.0 8.1.3.8.2, Table 8-13", "Memory_Info_Valid of a CXL.mem device is set within 1 second of reset deassertion", "Must be set within 1 second of reset deassertion"),
        PmInit100ms => ("CXL-IO13", "CXL 4.0 8.1.3.5, Table 8-9", "Power Management Initialization Complete is set within 100 ms of link-up (software may conclude failure after that)", "If this bit is not set within 100 ms of link-up"),
        FlexDvsecHeader => ("CXL-IO14", "CXL 4.0 8.2.1.3, Table 8-65", "the DVSEC for Flex Bus Port has Vendor ID 1E98h, ID 0007h, Length 020h and, outside an RCD / RCH, DVSEC Revision 1h or higher", "shall report a DVSEC Revision that is greater than or equal to 1"),
        FlexControlSampled => ("CXL-IO15", "CXL 4.0 8.2.1.3.2", "the Flex Bus physical layer advertises the DVSEC Flex Bus Port Control value sampled at the exit from Detect; later changes are ignored until the next Detect exit", "shall sample the values in this register only during exit from the Detect LTSSM state"),
        FlexStatusMatches => ("CXL-IO16", "CXL 4.0 8.2.1.3.3, Table 8-68", "the DVSEC Flex Bus Port Status enabled bits (Cache, IO, Mem, 68B Flit and VH) equal the outcome of the alternate protocol negotiation", "reports the results of alternate protocol negotiation in this register"),
        LocatorHeader => ("CXL-IO17", "CXL 4.0 8.1.9, Table 8-49", "the Register Locator DVSEC has Vendor ID 1E98h, DVSEC ID 0008h and DVSEC Revision 0h", "The DVSEC ID must be set to 0008h"),
        LocatorBlockOnce => ("CXL-IO18", "CXL 4.0 8.1.9", "each register block identifier occurs once in the Register Locator DVSEC (except Designated Vendor Specific and CPMU)", "Each register block identifier shall only occur once"),
        LocatorFields => ("CXL-IO19", "CXL 4.0 8.1.9.1, Table 8-50", "a Register Locator Offset Low entry has its reserved bits [7:3] cleared, a defined BIR (000b to 101b) and a 64-KB aligned block offset", "Register Block Offset is 64-KB aligned"),
        LocatorEmpty => ("CXL-IO20", "CXL 4.0 8.1.9.2, Table 8-52", "the Register Offset High of an empty entry (identifier 00h) is cleared", "Cleared to all 0s if the register block entry in the Register Locator"),
        BlockInBar => ("CXL-IO21", "CXL 4.0 8.1.9", "each register block is contained within the address range covered by its BAR", "must be contained within the address range covered by the associated BAR"),
        Func0Dvsecs => ("CXL-IO22", "CXL 4.0 8.1.3, 8.1.9", "Function 0 of a CXL device carries the DVSEC for CXL Devices, the DVSEC for Flex Bus Port and the Register Locator DVSEC", "shall include the PCIe DVSEC for CXL devices"),
        ClassHwInit => ("CXL-IO23", "CXL 4.0 8.1.3.1, Table 8-5", "a function with the CXL memory device class code sets Mem_HwInit_Mode", "shall set this"),
        NoIntx => ("CXL-IO24", "CXL 4.0 3.1.1", "a Function that participates in CXL.cache or CXL.mem does not generate INTx messages", "must not generate INTx messages if that Function"),
        PmVdmFormat => ("CXL-IO25", "CXL 4.0 3.1.2", "a CXL power management message is a Vendor Defined Type 0 message with data, Vendor ID 1E98h, VDM Code 68h in byte 15 and a 4-DWORD payload", "Byte 15 of the message header contains the VDM Code"),
        // ---- RT: link layer retry (4.2.8.3 - 4.2.8.6) ---------------------------------------------------------------------------
        RetryFraming => ("CXL-RT1", "CXL 4.0 4.2.8.4", "a RETRY.Req sequence and a RETRY.Ack sequence are five RETRY.Frame flits immediately followed by the RETRY.Req / RETRY.Ack flit", "a RETRY.Req sequence comprises 5 RETRY.Frame flits"),
        RetryReqAfterError => ("CXL-RT2", "CXL 4.0 4.2.8.5.3", "a link layer that received a flit with a CRC error sends the RETRY.Req sequence with priority over all other flits except an all-data flit sequence", "must send a Control flit with RETRY.Req over"),
        RetryReqEseq => ("CXL-RT3", "CXL 4.0 4.2.8.3", "RETRY.Req carries the receiver's ESeq: the number of error-free retryable flits received, modulo the peer's wrap value + 1", "The flit contains the expected sequence number (ESeq)"),
        RetryNumRetry => ("CXL-RT4", "CXL 4.0 4.2.8.5.1", "NUM_RETRY of successive RETRY.Req flits of one retry sequence increments by one and restarts at 0 after a successful retry", "NUM_RETRY: This counter is used to count the number of RETRY.Req"),
        RetryAckSent => ("CXL-RT5", "CXL 4.0 4.2.8.5.3", "an error-free RETRY.Req sequence is answered with a RETRY.Ack sequence with priority, echoing NUM_RETRY and ESeq; a RETRY.Ack sequence is sent only after a RETRY.Req", "the entity must give priority to"),
        ReplayContent => ("CXL-RT6", "CXL 4.0 4.2.8.1, 4.2.8.3", "after the RETRY.Ack sequence the flits from the requested ESeq on are retransmitted from the retry buffer in order, unchanged, before any new flit", "This flit will be followed by the flit identified for retry by"),
        RetryTimeout => ("CXL-RT7", "CXL 4.0 4.2.8.5.1, 4.2.8.5.2", "without a RETRY.Ack the RETRY.Req sequence is repeated once TIMEOUT transmitted flits have passed (TIMEOUT suggested >= 4096, defined here), not before", "It is suggested that the value of TIMEOUT should be no less than 4096"),
        RetryEscalation => ("CXL-RT8", "CXL 4.0 4.2.8.5.1", "after MAX_NUM_RETRY unanswered RETRY.Req the link layer asks the physical layer to retrain (RETRY_PHY_REINIT); after MAX_NUM_PHY_REINIT of those it aborts (suggested >= Ah, defined here)", "It is suggested that the value of MAX_NUM_RETRY should be no less than Ah"),
    }
}
