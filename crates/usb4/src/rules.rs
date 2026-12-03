// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 rule catalogue. `H`: Transport Layer Packet header (5.1). `M`: Link Management Packets (5.1.3.3). `F`: flow control (5.3.2). `C`: Control Packets (6.4). `N`: Notifications
//! and Hot Plug (6.5, 6.6, 6.8, ECN "Notification Packet Retry Limit"). `E`: enumeration and configuration rules for the Connection Manager (6.7, 8.2, 5.2.2). `R`: Router behaviour on
//! Requests (6.4.3). `O`: Router Operations (8.3.1, ECNs). `P`: Paths (5.2, 5.4). `T`: time synchronization (Chapter 7). `D`: DROM. `X`: PCIe tunneling (Chapter 11). `U`: USB3 tunneling
//! (Chapter 9). `G`: DisplayPort tunneling (Chapter 10). `I`: host interface (Chapter 12). `S`: inter-domain (Inter-Domain Service Specification).
//! `docs/ref/usb4/rules.md` is generated from this enum by `tests/catalogue.rs` and gated against it. "USB4 n" is the USB4 Specification Version 2.0 (November 2025) by section or table;
//! "ECN-x" an ECN of the V2.0 set; "DROM n", "IDS n", "CMG n" the DROM Specification 1.2, the Inter-Domain Service Specification 2.0 and the Connection Manager Guide 2.0;
//! "defined here" marks a number or a choice the specifications leave open (README section 5).

use periph::rule_enum;

rule_enum! {
    /// A USB4 protocol rule.
    pub enum Rule {
        // ---- H: Transport Layer Packet header ------------------------------------------------------------------------------
        HecValid => ("U4-H1", "USB4 5.1.2.1.1", "every transmitted Transport Layer Packet header carries the HEC of bits 31:8 (CRC-8 poly 07h, init 00h, xor 55h)"),
        LengthMatches => ("U4-H2", "USB4 5.1.2, 5.1.2.2", "a packet other than an Idle Packet carries 1 to 256 payload bytes (Length 00h = 256), padded to a whole number of DWs: the DWs sent are the header plus the padded Length"),
        HeaderReserved => ("U4-H3", "USB4 5.1.1.2, Table 5-2", "header bits 26:23 are reserved and are transmitted as 0"),
        SuppIdUse => ("U4-H4", "USB4 5.1.2.1, 5.2.4.2", "SuppID is 1 only in an Idle Packet and in a Path Credit Sync Packet (PDF 0); a Tunneled Packet carries SuppID 0"),
        LinkHopId => ("U4-H5", "USB4 5.2.4.2", "HopIDs 2 and 4 through 7 are not used by any packet that crosses a Link"),
        IdleFormat => ("U4-H6", "USB4 5.1.3.3.1, Figure 5-5", "an Idle Packet is exactly the header 08h 01h 00h 11h and carries no payload"),
        PathKnown => ("U4-H7", "USB4 5.2.4.3", "a Tunneled Packet uses the HopID of an enabled Path of that Link direction (checked when the harness declares the Paths)"),
        // ---- M: Link Management Packets --------------------------------------------------------------------------------------
        GrantFormat => ("U4-M1", "USB4 5.1.3.3.2, Tables 5-5, 5-6", "a Credit Grant Packet has HopID 01h, SuppID 0, PDF 1, 1 to 64 records (Length = 4 x records, 00h for 64)"),
        GrantRecord => ("U4-M2", "USB4 5.1.3.3.2, Table 5-6", "a Credit Grant Record has a valid ECC and zero reserved bits, a Path record names HopID 0 or 8..127, a Shared Buffer record has CreditHopID 0"),
        SyncFormat => ("U4-M3", "USB4 5.1.3.3.3, 5.1.3.3.4, Tables 5-7..5-10", "a Path Credit Sync Packet is SuppID 1, PDF 0, Length 04h; a Shared Buffers Credit Sync Packet is HopID 01h, SuppID 0, PDF 2, Length 04h; the payload has a valid ECC and zero reserved bits"),
        PmFormat => ("U4-M4", "USB4 5.1.3.1.1, Tables 5-3, 5-4", "a PM Packet is PDF Eh, SuppID 0, Length 04h, CLx State 00b, 01b or 11b, reserved payload bits 0"),
        // ---- F: flow control -------------------------------------------------------------------------------------------------
        NoCredit => ("U4-F1", "USB4 5.3.2.2.2", "a Tunneled Packet on a flow controlled Path is sent only while PCL - PCC is in 1..127 (modulo 256)"),
        GrantAhead => ("U4-F2", "USB4 5.3.2.1.2", "the credits a Credit Grant Record advertises for a Path never exceed the credits first granted plus the packets received on the Path (credits are returned after dequeue)"),
        GrantInterval => ("U4-F3", "USB4 5.3.2.1.2, Table 5-16", "while the Link is Active, a Credit Grant Record is sent for every Path that has been granted credits at least every tCredits (200 us)"),
        FirstGrant => ("U4-F4", "USB4 5.3.2.1.2, Table 5-16", "when a Link first becomes Active the Lane 0 Adapter on each side sends a Credit Grant Record for HopID 0 (within tCredits)"),
        SyncCount => ("U4-F5", "USB4 5.3.2.3, 5.1.3.3.3", "the PCC of a Path Credit Sync Packet equals the number of flow controlled packets sent on the Path before it, modulo 256"),
        SyncInterval => ("U4-F6", "USB4 5.3.2.3, Table 5-16", "a Path Credit Sync Packet is sent for every flow controlled Path at least every tSync (64 ms)"),
        SyncLowPower => ("U4-F7", "USB4 5.3.2.3, Table 5-11", "no Credit Sync Packet is sent while the Adapter is in a Low Power state"),
        SyncUnused => ("U4-F8", "USB4 5.3.2.3", "no Path Credit Sync Packet is sent for a Path that uses Flow Control Disabled (no Credit Grant Record for it was ever received)"),
        // ---- C: Control Packets ----------------------------------------------------------------------------------------------
        CtrlCrc => ("U4-C1", "USB4 6.4.2.2, Table 6-1", "the CRC of a Control Packet (CRC-32C over Route String High onward) is valid"),
        CtrlFormat => ("U4-C2", "USB4 6.4.2.3..6.4.2.12", "a Control Packet has HopID 00h, SuppID 0, a defined PDF (1..8) and the Length its type implies ([size + 4] x 4 for Read Response and Write Request, 10h for Read Request, Write Response, Notification, Hot Plug, Enhanced Acknowledgement, 0Ch for Notification Acknowledgement)"),
        CtrlReserved => ("U4-C3", "USB4 6.4.2.2, 6.4.2.3, 6.4.2.7, 6.4.2.10", "reserved fields of a Control Packet (Route String bits 62:56 and level bits 7:6, request DW3 bits 31:29, Notification bits 29:15) are 0"),
        CmBit => ("U4-C4", "USB4 6.4.2.2, 6.4.3", "a Control Packet toward the Connection Manager has the CM bit set, one toward a Router has it clear"),
        ReqSize => ("U4-C5", "USB4 6.4.2.3, 6.4.2.5", "a Read or Write Request addresses 1 to 60 DWs and the Adapter Num of a Router Configuration Space access is 0"),
        RespMatches => ("U4-C6", "USB4 6.4.2.4, 6.4.2.6", "a Read or Write Response repeats the Address, Size, Configuration Space and Sequence Number of its Request (and the Adapter Num, except for a Router Configuration Space Read)"),
        RespTime => ("U4-C7", "USB4 6.4.4, Table 6-13", "a Response follows its Request within tCPResponse (2 ms) plus tCPForward (500 us) per Link crossed each way"),
        RespUnsolicited => ("U4-C8", "USB4 6.4.4", "a Read or Write Response answers a Request that is outstanding"),
        OneOutstanding => ("U4-C9", "USB4 6.4.2.3 note", "the Connection Manager has one Read or Write Request outstanding at a time (until the Response, a Notification for it, or the 10 ms timeout)"),
        // ---- N: Notifications and Hot Plug -----------------------------------------------------------------------------------
        NotifFields => ("U4-N1", "USB4 6.4.2.7, Table 6-12", "a Notification Packet has a defined Event Code, an Event Info value that code allows, and PG = 00b unless it is a Hot Plug Acknowledgment (10b / 11b with Event Code 07h)"),
        RetransmitLate => ("U4-N2", "USB4 6.6, 6.8", "a Notification or Hot Plug Event Packet that is not acknowledged is retransmitted when the Notification Timeout has passed (not later than the timeout plus 1 ms)"),
        RetransmitEarly => ("U4-N3", "USB4 6.6, 6.8", "an unacknowledged Notification or Hot Plug Event Packet is not retransmitted before the Notification Timeout has passed"),
        RetryLimit => ("U4-N4", "ECN-V2 Notification Packet Retry Limit, USB4 6.6, 8.3.1.3.2.4", "with the Notification Retry Limit capability enabled a packet is retransmitted at most Notification Retry Limit times; with it disabled retransmission continues until acknowledged"),
        OnePendingNotif => ("U4-N5", "USB4 6.6", "a Router does not send a Notification that needs an acknowledgment for a different event while an earlier one is still pending"),
        OnePendingHotPlug => ("U4-N6", "USB4 6.8", "a Router does not send a Hot Plug Event Packet for a new event until the previous one was acknowledged"),
        HotPlugAlternate => ("U4-N7", "USB4 6.8", "an Adapter's Hot Plug Events alternate: never two Hot Plugs or two Hot Unplugs in a row"),
        SeqBit => ("U4-N8", "USB4 6.4.2.7, 6.6", "the Sq bit is 0 unless the Sequence bit capability is enabled; when enabled it flips for each new event that needs an acknowledgment and is kept on retransmission"),
        AckKind => ("U4-N9", "USB4 6.6, 6.4.2.9", "the Connection Manager acknowledges with an Enhanced Notification Acknowledgement (carrying the Sq of the Notification) when the Sequence bit capability is enabled, with a Notification Acknowledgement when it is not"),
        WakeAllowed => ("U4-N10", "USB4 11.1.4.2", "a Device Router sends a Notification Packet with Event Code PCIE_WAKE only while its Enumerated State PCIe Wake bit is 1b and its Sleep Ready bit is 0b"),
        WakeSent => ("U4-N11", "USB4 11.1.4.2, Table 6-13 (tCPResponse used as the bound, defined here)", "a Device Router in the Enumerated state whose Upstream PCIe Adapter detects a PCIe Wake event with the Enumerated State PCIe Wake bit 1b and the Sleep Ready bit 0b sends the PCIE_WAKE Notification Packet within tCPResponse (2 ms)"),
        // ---- E: enumeration and configuration (Connection Manager) ---------------------------------------------------------------
        EnumSingleWrite => ("U4-E1", "USB4 8.2.1.1 CM note, CMG 3.2.1", "a Router is enumerated by one Write Request that sets Depth, TopologyID, the CM USB4 Version and the TopologyID Valid bit (DW1..DW4)"),
        EnumFields => ("U4-E2", "USB4 8.2.1.1 CM note", "the enumerating write has a Depth equal to the number of Route String levels, the TopologyID of the Route String it was sent on, the Upstream Adapter value that was read, and a Notification Timeout other than 0"),
        WriteUninitialized => ("U4-E3", "USB4 6.7 CM note", "the Connection Manager sends no Write Request to an Uninitialized Router other than the one that enumerates it"),
        PathBeforeConfigValid => ("U4-E4", "USB4 8.2.1.1 CM note", "a Path through a Device Router is set up only after the Configuration Valid bit was set"),
        TunnelOnExclusive => ("U4-E5", "USB4 8.2.1.1 CM note", "the USB3 Tunneling On and Internal Host Controller On bits are not both set"),
        DfpUnlock => ("U4-E6", "USB4 6.4.3.2 CM note, CMG 3.2.1", "the Connection Manager clears the Lock bit of a Downstream Facing Port before it sends a Control Packet through it"),
        // ---- R: Router behaviour on Requests ---------------------------------------------------------------------------------------
        ReadBack => ("U4-R1", "USB4 8.1, Table 8-1", "a read of a R/W field returns the last value written (checked for the Router, Adapter and Path Configuration Space registers the Connection Manager wrote)"),
        ErrLen => ("U4-R2", "USB4 6.4.3.3", "a Write Request whose Length does not equal (Write Size + 4) x 4, or a Request addressing more than 60 DWs, is answered with ERR_LEN and no Response"),
        ErrAdp => ("U4-R3", "USB4 6.4.3.3", "a Request for a Configuration Space other than the Router's with an Adapter Num above Max Adapter is answered with ERR_ADP and no Response"),
        ErrLock => ("U4-R4", "USB4 6.4.3.2", "a Control Packet for a Router behind a connected Downstream Facing Port with Lock set is dropped and answered with ERR_LOCK"),
        ErrAddr => ("U4-R5", "USB4 6.4.3.3", "a Request beyond the address range of its Configuration Space is answered with ERR_ADDR and no Read Response / no Write Response"),
        // ---- O: Router Operations -----------------------------------------------------------------------------------------------------
        OpComplete => ("U4-O1", "USB4 8.3.1", "after a Router Operation is posted the Router sends ROP_CMPLT (Event Info 00h) and the Operation Valid bit reads 0"),
        OpUnknown => ("U4-O2", "USB4 8.3.1, Table 8-26", "a reserved Opcode completes with Operation Not Supported = 1"),
        OpStatus => ("U4-O3", "USB4 8.3.1, 8.3.1.1..8.3.1.3", "the Status of a completed Operation is one of the values defined for it and is 0 whenever Operation Not Supported = 1"),
        OpIndexReset => ("U4-O4", "ECN-V2 Reset Router Operation Index, USB4 8.3.1.3.1, 8.3.1.3.6", "the first Get PCIe Downstream Entry Mapping / Get Connectors Information after the Router became Enumerated returns Entry Index 0 and the index then advances by one and wraps"),
        OpCapabilities => ("U4-O5", "USB4 8.3.1.3.2, ECN-V2 Notification Packet Retry Limit", "Get Capabilities reports a capability enabled exactly after a Set Capabilities enabled it, Notification Retry Limit returns the limit that was set, Capability Index 0 lists every index up to Max Capability Index consistently"),
        // ---- P: Paths ---------------------------------------------------------------------------------------------------------------
        PathEntryRanges => ("U4-P1", "USB4 8.2.3.3 CM note, 5.2.2", "a valid Path entry has Weight 1..15, Priority 1..7, an Output HopID of at least 8 (1 for a Host Interface egress), and is written together with both DWs of the entry"),
        PathHopUnique => ("U4-P2", "USB4 5.2.2 CM note", "an Input HopID is used once per Ingress Adapter and an Output HopID once per Egress Adapter"),
        PathImmutable => ("U4-P3", "USB4 8.2.3.4 CM note", "after Valid is set the Connection Manager changes only Weight and Valid of the entry"),
        PathTeardownOrder => ("U4-P4", "USB4 5.4", "a Path is torn down from the Destination Adapter toward the Source Adapter"),
        // ---- T: time synchronization ------------------------------------------------------------------------------------------
        TmuPacket => ("U4-T1", "USB4 7.3.3.2, 7.3.3.3, Tables 7-8, 7-9", "a Follow-Up Packet is HopID 03h, SuppID 0, PDF 1, Length 3Ch and an Inter-Domain Time Stamp Packet PDF 2, Length 1Ch, both with a valid CRC32 and zero reserved bits"),
        TmuS2u => ("U4-T2", "USB4 7.3.1.3.1, Table 7-8", "in Enhanced Uni-Directional mode the S2U bit of the Follow-Up Packets is 0 for the first DirSwitchN - 1 handshakes and 1 from the DirSwitchN-th on"),
        TmuSleepCycles => ("U4-T3", "USB4 7.3.1.3.2, Table 7-8", "SleepCyclesN is 0 in Bi-Directional, Uni-Directional and Inversed Bi-Directional handshakes"),
        TmuInitiator => ("U4-T4", "USB4 7.3.1.1, 7.3.1.2, 7.3.1.3", "only the Upstream Facing Port sends a Delay Request in Bi-Directional mode, only the Downstream Facing Port in Inversed Bi-Directional mode, and in Uni-Directional and Adaptive Uni-Directional mode only the Downstream Facing Port sends (Delay Response)"),
        TmuResponseTime => ("U4-T5", "USB4 7.3.1.1, Table 7-2", "a Delay Response follows its Delay Request within RespTimeout (1 us, recommended value of Tables 7-2, 7-5)"),
        TmuFollowUpTime => ("U4-T6", "USB4 7.3.1, Tables 7-2, 7-4", "the Downstream Facing Port sends the Follow-Up Packet within SendTimeout (8 us, recommended value) of its Delay Response or of the Delay Response it received"),
        TmuUnsupported => ("U4-T7", "ECN-V2 Configuration and Behavior When TMU is Disabled, USB4 7 CM note", "the Connection Manager does not enable time synchronization on a Downstream Facing Port whose Router reports Time Synchronization Protocol Not Supported"),
        PostArm => ("U4-T8", "USB4 7.6.3, 8.2.1.2", "Time Posting is activated only by a write of Post Time High, and a Router clears Post Time Low / High (updates its Local Time) only when the Host Router Time Nanoseconds field has reached the Post Time"),
        PostValue => ("U4-T9", "USB4 7.6.3, CTS TMU Time Posting #1..#5", "after Time Posting the LocalTime counter reads at least the Post Local Time and at most the Post Local Time plus the time since the activation plus 100 ms"),
        PostLate => ("U4-T10", "USB4 7.6.3, CTS TD 7.030 Time Posting #3 step 5", "a Router clears Post Time Low / High within 2 s of the Host Router Time reaching it (activation time for an immediate post)"),
        PostNeedsTd => ("U4-T11", "USB4 7.6.4 CM note", "the Connection Manager sets the Time Disruption bit before it activates Time Posting"),
        // ---- D: DROM ----------------------------------------------------------------------------------------------------------------
        DromHeader => ("U4-D1", "DROM 5, Table 5-1", "the DROM header has zero reserved bytes, Version 3, a Length that fits the image and zero reserved Length bits"),
        DromCrc => ("U4-D2", "DROM 5, Table 5-1", "the CRC32 (CRC-32C) covers the DROM from the Version field for Length bytes"),
        DromEntry => ("U4-D3", "DROM 6, 7, Tables 6-1, 6-2, 7-1", "Unused Adapter Entries are 2 bytes (AD = 1, AE = 1), DP Adapter Entries 5 bytes (AD = 0, AE = 1, reserved 0), Generic Entries have AE = 0 and a zero reserved bit, entry lengths stay inside the image, Adapter Entries precede the Generic Entries"),
        DromContent => ("U4-D4", "DROM 7.1, Tables 7-2..7-5", "a DROM has an ASCII Vendor Name, ASCII Model Name, TMU Minimum Requested Mode and Product Descriptor entry; names are NUL terminated, the TMU entry is 3 bytes with a defined mode and refresh rate, the Product Descriptor 15 bytes"),
        // ---- X: PCIe tunneling -----------------------------------------------------------------------------------------------------
        PcieFormat => ("U4-X1", "USB4 11.1.1, Tables 11-1, 11-2", "a PCIe Tunneled Packet has a defined PDF (1..7), a TLP Pre-Header with TYPE 1111b, correct CHK and LEN for the TLP that follows, DLLPs with Pre-Header 0FACh and a valid CRC-16"),
        PcieSegments => ("U4-X2", "USB4 11.1.1.1.3", "a TLP larger than 252 bytes with its DLLPs is sent as one PDF 3 packet of 252 payload bytes followed by PDF 4 packets of 252 bytes and a last one of up to 252 bytes; a PDF 4 packet does not follow a complete TLP"),
        PcieAggregation => ("U4-X3", "USB4 11.1.1.1.3", "a Tunneled Packet carries at most 2 DLLPs (3 with Extended Encapsulation), or at most 1 DLLP (2) followed by one TLP"),
        PcieNullified => ("U4-X4", "USB4 11.1.1.1.3, Table 11-1", "a nullified TLP is ended by a PDF 7 (EDB) packet after the pieces of the TLP, never sent as a complete PDF 3 packet"),
        PtmFormat => ("U4-X5", "USB4 11.2.4.1, Figure 11-8", "a PTM ResponseD Tunneled Packet is one PDF 3 packet of 28 bytes: the TLP Pre-Header, TLP header byte 0 = 74h and byte 3 = 01h, message code 53h, TMU_to_PTM_B, TMU_to_PTM_A and a valid LCRC; a PTM Request is the message code 52h with header byte 0 = 34h"),
        PtmParams => ("U4-X6", "USB4 11.2.4.3", "TMU_to_PTM_A of a PTM ResponseD is not 0 (a 32 bit fixed-point slope of 0 < A < 2, binary point between bit 31 and bit 30)"),
        PtmEcho => ("U4-X7", "USB4 11.2.4.2", "the TMU_to_PTM Parameters a Parameter Consumer sends in a PTM ResponseD through a Downstream PCIe Adapter equal the last ones received on its Upstream PCIe Adapter"),
        PtmSilent => ("U4-X8", "USB4 11.2.4.1, 11.2.4.2", "a Parameter Generator sends no PTM ResponseD while the Time Disruption bit of its Router is 1b, and a Parameter Consumer none while it is 1b or before it received TMU_to_PTM Parameters after the bit was cleared"),
        // ---- U: USB3 tunneling ------------------------------------------------------------------------------------------------------
        Usb3Pdf => ("U4-U1", "USB4 9.1.1, Table 9-2", "a USB3 Tunneled Packet has a PDF defined for its Adapter (Gen X: 0..7, Gen T: 0, 2..7 and Eh)"),
        Usb3LinkCommand => ("U4-U2", "USB4 9.1.1.3, Figures 9-3, 9-4", "a Gen X Link Command packet is 2 DWs: SLC SLC SLC EPF and the Link Command Word twice with a valid CRC-5; a Gen T coalesced Link Command is 1 or 2 DWs"),
        Usb3Segments => ("U4-U3", "USB4 9.1.1.8", "a USB3 Data Packet is one Start Segment (252 bytes or less) or Start, Middle (252 bytes each) and End segments; a Middle or End Segment only follows a Start or Middle Segment of 252 bytes"),
        Usb3GenT => ("U4-U4", "ECN-V2 USB3 Gen T Isochronous Deprecation, USB4 9.4.2.1", "in a Gen T header packet the CRC-16 field is zero and the Isochronous Transfer Type value (101b) is not used"),
        HcaTime => ("U4-U5", "USB4 9.1.2, Table 9-6 (tSetHCA)", "a Router sets the Host Controller Ack bit of the USB3 Gen X Adapter Configuration Capability to 1b within tSetHCA (100 ms) of the Connection Manager Request bit being set"),
        HcaFollows => ("U4-U6", "USB4 9.1.2, Figure 9-12", "the Host Controller Ack bit is 1b only while the Connection Manager Request bit is 1b (it returns to 0b within tSetHCA of the Request being cleared)"),
        BwCmAccess => ("U4-U7", "USB4 9.1.2 CM note, Table 8-14", "while the Host Controller Ack bit is 0b the Connection Manager does not change Scale or the Allocated Upstream / Downstream Bandwidth fields; it never allocates more than the Maximum Supported Link Rate and keeps Scale 0 when that rate is 0"),
        BwConsumed => ("U4-U8", "USB4 9.1.2, Table 8-14", "with the Host Controller Ack bit 0b the Consumed Upstream / Downstream Bandwidth does not exceed the Allocated one; the bandwidth fields and the Ack bit of a Device Router read 0"),
        ItpFormat => ("U4-U9", "USB4 9.1.1.7, Figures 9-5, 9-6", "an ITP Tunneled Packet is PDF 3 with Length 1Ch (Gen X: 5 DWs of framed Isochronous Timestamp Packet) or 18h (Gen T) followed by a TMU Time Capture greater than zero"),
        ItpInterval => ("U4-U10", "USB3 CTS TD 9.010 step 6.d", "the TMU Time Capture values of consecutive ITP Tunneled Packets of a Path are 125 us +/- 1 us apart (Delta of the ITP as it leaves the Host Controller is 0)"),
        // ---- G: DisplayPort tunneling ----------------------------------------------------------------------------------------------------
        DpPdf => ("U4-G1", "USB4 10.3.4.1, Tables 10-4, 10-5", "an AUX Path packet has PDF 0..3 (Eh is a PM Packet), a Main-Link Path packet PDF 1..Bh (Eh PM Packet)"),
        DpAux => ("U4-G2", "USB4 10.3.4.2.1, Figure 10-6", "an AUX Packet has Length 6..25: CRC32 over the AUX payload padded to 21 bytes, 1 to 20 AUX bytes, one reserved byte 00h"),
        DpHpd => ("U4-G3", "USB4 10.3.4.2.2, Figure 10-8", "an HPD Packet has Length 4, a valid ECC and zero reserved bits"),
        DpClockSync => ("U4-G4", "USB4 10.6.1.3, Figure 10-67", "a DP Clock Sync Packet has Length 20h, zero reserved DWs, FLC[71:0] and a CRC32 over DW1, DW3, DW2, DW7, DW6, DW5, DW4"),
        DpClockPpm => ("U4-G5", "ECN-V2 DP Clock Sync Window Count ppm, USB4 10.6.2.1", "consecutive Window Count values of the DP Clock Sync Packets deviate by at most 10 ppm"),
        DpBwNotify => ("U4-G6", "USB4 10.7.1, 10.7.3 (tCPResponse used as the bound, defined here)", "a DP IN Adapter sends a DP_BW Notification Packet (Event Info = its Adapter Number) within tCPResponse (2 ms) after the DPTX enabled DP BW Allocation Mode or wrote REQUESTED_BW"),
        DpBwAlloc => ("U4-G7", "USB4 10.7.2.1, 10.7.3 CM note", "the Allocated BW a Connection Manager writes for a DP IN Adapter does not exceed the Estimated BW it wrote for that Adapter"),
        DpBwHandshake => ("U4-G8", "USB4 10.7.3, Figure 10-70", "a DP IN Adapter clears DPTX Req only after the Connection Manager set CM Ack; the Connection Manager sets CM Ack only for a pending request and clears it only after it read DPTX Req as 0b"),
        DpBwShared => ("U4-G9", "USB4 10.7.2.1 CM note", "the Allocated BW of all DP IN Adapters of the Domain together does not exceed the bandwidth the DP tunnels may use (declared by the harness: the Estimated BW of an Adapter is the available bandwidth plus what is allocated to it)"),
        // ---- I: host interface -----------------------------------------------------------------------------------------------------------
        E2eFormat => ("U4-I1", "USB4 12.2.1, Tables 12-2..12-5", "an E2E Credit Grant / Sync Packet is PDF Fh, SuppID 0, Length 04h, with a valid ECC, zero reserved bits and a Credits value below 8192"),
        E2eCredit => ("U4-I2", "USB4 12.2.2.3", "a Tunneled Packet of a Raw Mode ring with E2E flow control is sent only while the granted credits exceed the credits consumed"),
        E2eSync => ("U4-I3", "USB4 12.2.2.3", "the Credits of an E2E Credit Sync Packet equal the credits consumed by the Transmit Ring (modulo 8192)"),
        NhiReadBack => ("U4-I4", "USB4 12.6, Tables 12-14..12-36", "a Host Interface register that is Read / Write reads back the bits last written (ring base address, ring size, Ring Control, PDF Bit Masks, Interrupt Mask, ITR Interval, IVAR, Receive Ring Vacancy Control, Host Interface Control / CL1 / CL2 Enable)"),
        NhiIndexReset => ("U4-I5", "USB4 12.6.3.2, 12.6.3.3, Tables 12-17, 12-18, 12-20, 12-22, 12-23, 12-25", "writing the Base Address Low / High or the Ring Size of a Descriptor Ring sets its Producer and Consumer Index to their default 0"),
        NhiStatus => ("U4-I6", "USB4 12.5.1, 12.6.3.4, Tables 12-28..12-30", "an Interrupt Status register read returns the causes pending (raised by the device or set through Interrupt Status Set, not cleared through Interrupt Status Clear) and, unless Disable ISR Auto-Clear is 1b, clears them"),
        NhiIrq => ("U4-I7", "USB4 12.5.2, 12.5.3, 12.6.3.4", "an interrupt message of a vector is issued only for an unmasked pending cause whose Interrupt Vector Allocation names that vector (vector 0 in MSI mode), and is issued for it once the moderation counter allows (within 10 us, defined here)"),
        NhiThrottle => ("U4-I8", "USB4 12.5.4, Figure 12-7, Table 12-34", "two interrupt messages of one vector are at least Interval x 256 ns apart when the ITR Interval of that vector is not 0"),
        NhiVacancy => ("U4-I9", "USB4 12.5.1, 12.6.3.4, Tables 12-36, 12-37", "a Receive Ring Vacancy Status bit is 1b exactly when the unused Receive Descriptors of the ring (Consumer - Producer Index) are at most the threshold of its Receive Ring Vacancy Control field (0: none, j: 2^(j-1))"),
        NhiReset => ("U4-I10", "USB4 6.10, 12.6.3.1.2, 12.6.3.1.3, Tables 6-13 (tHRReset), 12-38 (tHIReset)", "the Host Router Reset bit reads 0b within tHRReset (500 ms) and the Host Interface Reset RST bit within tHIReset (10 ms) of being set to 1b, and after a reset (and before the first write) the Host Interface registers read their default values"),
        NhiCaps => ("U4-I11", "USB4 12, 12.6.3.1.1, Table 12-11", "the Host Interface Capabilities register reports Total Paths of at least 3 and at most 21 (the number of rings of the Host Interface) and Host Interface Version 40h"),
        NhiReserved => ("U4-I12", "USB4 12.6.1, Tables 12-9, 12-11, 12-12, 12-20, 12-21, 12-25, 12-26", "reserved and RsvdZ register bits read 0 and a write to a read only field (the Consumer Index of a Transmit Ring, the Producer Index of a Receive Ring) has no effect"),
        DvsecHeader => ("U4-I13", "DVSEC 3, Figure 3-1, Table 3-1", "the USB4 DVSEC header has Capability ID 0023h, Capability Version 1h, a Next Capability Offset of 000h or above 0FFh, DVSEC Vendor ID 8086h or 1EC0h, DVSEC Rev 0h, DVSEC Length 10h and DVSEC ID 06h (8086h) or 01h (1EC0h)"),
        DvsecAttrs => ("U4-I14", "DVSEC 3, 4, 5, 6, Tables 3-1, 4-1, 5-1, 6-1", "the USB4 DVSEC Port Type is 0..2, its reserved header bits are 0 and the port specific attributes keep their reserved bits and reserved values (Port_Expandability 3, Host_Router_Indication 10b) clear"),
        // ---- S: inter-domain -----------------------------------------------------------------------------------------------------------------
        IdsHeader => ("U4-S1", "IDS 2.1, Table 2-1", "an Inter-Domain packet carries the IDP UUID B638D70E-42FF-40BB-97C2-90E2C0B2FF07, a Data Size equal to its DWs after DW3 up to the CRC, a defined Packet Type of the right direction (requests PDF 6, responses PDF 7) and zero reserved bits"),
        IdsResponse => ("U4-S2", "IDS 2.1, 2.3, 2.5", "a response repeats the Sequence Number of its request and answers a request type with its response type"),
        IdsBlock => ("U4-S3", "IDS 4.3", "the Properties Block has Version 1, the fixed value 555844h, a root directory that fits, and entries of a defined Type whose offsets and lengths stay inside the block, Text leaves NUL terminated"),
        IdsRequired => ("U4-S4", "IDS 4.3.4.2", "the root directory holds vendorid, deviceid and maxhopid as Immediate Values, maxhopid being 1..127"),
    }
}
