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
    }
}
