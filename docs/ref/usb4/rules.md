<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB4 rule catalogue

Generated from the `usb4::Rule` enum by `crates/usb4/tests/catalogue.rs` (`USB4_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is `USB4 <section>` = USB4 Specification 2.0 (November 2025), `ECN-V2 <title>`, `DROM`, `IDS` or `CMG` for the companion documents, or `defined here` (README.md section 5).
Every row has a negative test (`crates/usb4/tests/negatives.rs`) that must report exactly that ID.

| ID | Name | Source | Rule |
|----|------|--------|------|
| U4-H1 | HecValid | USB4 5.1.2.1.1 | every transmitted Transport Layer Packet header carries the HEC of bits 31:8 (CRC-8 poly 07h, init 00h, xor 55h) |
| U4-H2 | LengthMatches | USB4 5.1.2, 5.1.2.2 | a packet other than an Idle Packet carries 1 to 256 payload bytes (Length 00h = 256), padded to a whole number of DWs: the DWs sent are the header plus the padded Length |
| U4-H3 | HeaderReserved | USB4 5.1.1.2, Table 5-2 | header bits 26:23 are reserved and are transmitted as 0 |
| U4-H4 | SuppIdUse | USB4 5.1.2.1, 5.2.4.2 | SuppID is 1 only in an Idle Packet and in a Path Credit Sync Packet (PDF 0); a Tunneled Packet carries SuppID 0 |
| U4-H5 | LinkHopId | USB4 5.2.4.2 | HopIDs 2 and 4 through 7 are not used by any packet that crosses a Link |
| U4-H6 | IdleFormat | USB4 5.1.3.3.1, Figure 5-5 | an Idle Packet is exactly the header 08h 01h 00h 11h and carries no payload |
| U4-H7 | PathKnown | USB4 5.2.4.3 | a Tunneled Packet uses the HopID of an enabled Path of that Link direction (checked when the harness declares the Paths) |
| U4-M1 | GrantFormat | USB4 5.1.3.3.2, Tables 5-5, 5-6 | a Credit Grant Packet has HopID 01h, SuppID 0, PDF 1, 1 to 64 records (Length = 4 x records, 00h for 64) |
| U4-M2 | GrantRecord | USB4 5.1.3.3.2, Table 5-6 | a Credit Grant Record has a valid ECC and zero reserved bits, a Path record names HopID 0 or 8..127, a Shared Buffer record has CreditHopID 0 |
| U4-M3 | SyncFormat | USB4 5.1.3.3.3, 5.1.3.3.4, Tables 5-7..5-10 | a Path Credit Sync Packet is SuppID 1, PDF 0, Length 04h; a Shared Buffers Credit Sync Packet is HopID 01h, SuppID 0, PDF 2, Length 04h; the payload has a valid ECC and zero reserved bits |
| U4-M4 | PmFormat | USB4 5.1.3.1.1, Tables 5-3, 5-4 | a PM Packet is PDF Eh, SuppID 0, Length 04h, CLx State 00b, 01b or 11b, reserved payload bits 0 |
| U4-F1 | NoCredit | USB4 5.3.2.2.2 | a Tunneled Packet on a flow controlled Path is sent only while PCL - PCC is in 1..127 (modulo 256) |
| U4-F2 | GrantAhead | USB4 5.3.2.1.2 | the credits a Credit Grant Record advertises for a Path never exceed the credits first granted plus the packets received on the Path (credits are returned after dequeue) |
| U4-F3 | GrantInterval | USB4 5.3.2.1.2, Table 5-16 | while the Link is Active, a Credit Grant Record is sent for every Path that has been granted credits at least every tCredits (200 us) |
| U4-F4 | FirstGrant | USB4 5.3.2.1.2, Table 5-16 | when a Link first becomes Active the Lane 0 Adapter on each side sends a Credit Grant Record for HopID 0 (within tCredits) |
| U4-F5 | SyncCount | USB4 5.3.2.3, 5.1.3.3.3 | the PCC of a Path Credit Sync Packet equals the number of flow controlled packets sent on the Path before it, modulo 256 |
| U4-F6 | SyncInterval | USB4 5.3.2.3, Table 5-16 | a Path Credit Sync Packet is sent for every flow controlled Path at least every tSync (64 ms) |
| U4-F7 | SyncLowPower | USB4 5.3.2.3, Table 5-11 | no Credit Sync Packet is sent while the Adapter is in a Low Power state |
| U4-F8 | SyncUnused | USB4 5.3.2.3 | no Path Credit Sync Packet is sent for a Path that uses Flow Control Disabled (no Credit Grant Record for it was ever received) |
| U4-C1 | CtrlCrc | USB4 6.4.2.2, Table 6-1 | the CRC of a Control Packet (CRC-32C over Route String High onward) is valid |
| U4-C2 | CtrlFormat | USB4 6.4.2.3..6.4.2.12 | a Control Packet has HopID 00h, SuppID 0, a defined PDF (1..8) and the Length its type implies ([size + 4] x 4 for Read Response and Write Request, 10h for Read Request, Write Response, Notification, Hot Plug, Enhanced Acknowledgement, 0Ch for Notification Acknowledgement) |
| U4-C3 | CtrlReserved | USB4 6.4.2.2, 6.4.2.3, 6.4.2.7, 6.4.2.10 | reserved fields of a Control Packet (Route String bits 62:56 and level bits 7:6, request DW3 bits 31:29, Notification bits 29:15) are 0 |
| U4-C4 | CmBit | USB4 6.4.2.2, 6.4.3 | a Control Packet toward the Connection Manager has the CM bit set, one toward a Router has it clear |
| U4-C5 | ReqSize | USB4 6.4.2.3, 6.4.2.5 | a Read or Write Request addresses 1 to 60 DWs and the Adapter Num of a Router Configuration Space access is 0 |
| U4-C6 | RespMatches | USB4 6.4.2.4, 6.4.2.6 | a Read or Write Response repeats the Address, Size, Configuration Space and Sequence Number of its Request (and the Adapter Num, except for a Router Configuration Space Read) |
| U4-C7 | RespTime | USB4 6.4.4, Table 6-13 | a Response follows its Request within tCPResponse (2 ms) plus tCPForward (500 us) per Link crossed each way |
| U4-C8 | RespUnsolicited | USB4 6.4.4 | a Read or Write Response answers a Request that is outstanding |
| U4-C9 | OneOutstanding | USB4 6.4.2.3 note | the Connection Manager has one Read or Write Request outstanding at a time (until the Response, a Notification for it, or the 10 ms timeout) |
| U4-N1 | NotifFields | USB4 6.4.2.7, Table 6-12 | a Notification Packet has a defined Event Code, an Event Info value that code allows, and PG = 00b unless it is a Hot Plug Acknowledgment (10b / 11b with Event Code 07h) |
| U4-N2 | RetransmitLate | USB4 6.6, 6.8 | a Notification or Hot Plug Event Packet that is not acknowledged is retransmitted when the Notification Timeout has passed (not later than the timeout plus 1 ms) |
| U4-N3 | RetransmitEarly | USB4 6.6, 6.8 | an unacknowledged Notification or Hot Plug Event Packet is not retransmitted before the Notification Timeout has passed |
| U4-N4 | RetryLimit | ECN-V2 Notification Packet Retry Limit, USB4 6.6, 8.3.1.3.2.4 | with the Notification Retry Limit capability enabled a packet is retransmitted at most Notification Retry Limit times; with it disabled retransmission continues until acknowledged |
| U4-N5 | OnePendingNotif | USB4 6.6 | a Router does not send a Notification that needs an acknowledgment for a different event while an earlier one is still pending |
| U4-N6 | OnePendingHotPlug | USB4 6.8 | a Router does not send a Hot Plug Event Packet for a new event until the previous one was acknowledged |
| U4-N7 | HotPlugAlternate | USB4 6.8 | an Adapter's Hot Plug Events alternate: never two Hot Plugs or two Hot Unplugs in a row |
| U4-N8 | SeqBit | USB4 6.4.2.7, 6.6 | the Sq bit is 0 unless the Sequence bit capability is enabled; when enabled it flips for each new event that needs an acknowledgment and is kept on retransmission |
| U4-N9 | AckKind | USB4 6.6, 6.4.2.9 | the Connection Manager acknowledges with an Enhanced Notification Acknowledgement (carrying the Sq of the Notification) when the Sequence bit capability is enabled, with a Notification Acknowledgement when it is not |
| U4-E1 | EnumSingleWrite | USB4 8.2.1.1 CM note, CMG 3.2.1 | a Router is enumerated by one Write Request that sets Depth, TopologyID, the CM USB4 Version and the TopologyID Valid bit (DW1..DW4) |
| U4-E2 | EnumFields | USB4 8.2.1.1 CM note | the enumerating write has a Depth equal to the number of Route String levels, the TopologyID of the Route String it was sent on, the Upstream Adapter value that was read, and a Notification Timeout other than 0 |
| U4-E3 | WriteUninitialized | USB4 6.7 CM note | the Connection Manager sends no Write Request to an Uninitialized Router other than the one that enumerates it |
| U4-E4 | PathBeforeConfigValid | USB4 8.2.1.1 CM note | a Path through a Device Router is set up only after the Configuration Valid bit was set |
| U4-E5 | TunnelOnExclusive | USB4 8.2.1.1 CM note | the USB3 Tunneling On and Internal Host Controller On bits are not both set |
| U4-E6 | DfpUnlock | USB4 6.4.3.2 CM note, CMG 3.2.1 | the Connection Manager clears the Lock bit of a Downstream Facing Port before it sends a Control Packet through it |
| U4-R1 | ReadBack | USB4 8.1, Table 8-1 | a read of a R/W field returns the last value written (checked for the Router, Adapter and Path Configuration Space registers the Connection Manager wrote) |
| U4-R2 | ErrLen | USB4 6.4.3.3 | a Write Request whose Length does not equal (Write Size + 4) x 4, or a Request addressing more than 60 DWs, is answered with ERR_LEN and no Response |
| U4-R3 | ErrAdp | USB4 6.4.3.3 | a Request for a Configuration Space other than the Router's with an Adapter Num above Max Adapter is answered with ERR_ADP and no Response |
| U4-R4 | ErrLock | USB4 6.4.3.2 | a Control Packet for a Router behind a connected Downstream Facing Port with Lock set is dropped and answered with ERR_LOCK |
| U4-R5 | ErrAddr | USB4 6.4.3.3 | a Request beyond the address range of its Configuration Space is answered with ERR_ADDR and no Read Response / no Write Response |
| U4-O1 | OpComplete | USB4 8.3.1 | after a Router Operation is posted the Router sends ROP_CMPLT (Event Info 00h) and the Operation Valid bit reads 0 |
| U4-O2 | OpUnknown | USB4 8.3.1, Table 8-26 | a reserved Opcode completes with Operation Not Supported = 1 |
| U4-O3 | OpStatus | USB4 8.3.1, 8.3.1.1..8.3.1.3 | the Status of a completed Operation is one of the values defined for it and is 0 whenever Operation Not Supported = 1 |
| U4-O4 | OpIndexReset | ECN-V2 Reset Router Operation Index, USB4 8.3.1.3.1, 8.3.1.3.6 | the first Get PCIe Downstream Entry Mapping / Get Connectors Information after the Router became Enumerated returns Entry Index 0 and the index then advances by one and wraps |
| U4-O5 | OpCapabilities | USB4 8.3.1.3.2, ECN-V2 Notification Packet Retry Limit | Get Capabilities reports a capability enabled exactly after a Set Capabilities enabled it, Notification Retry Limit returns the limit that was set, Capability Index 0 lists every index up to Max Capability Index consistently |
| U4-P1 | PathEntryRanges | USB4 8.2.3.3 CM note, 5.2.2 | a valid Path entry has Weight 1..15, Priority 1..7, an Output HopID of at least 8 (1 for a Host Interface egress), and is written together with both DWs of the entry |
| U4-P2 | PathHopUnique | USB4 5.2.2 CM note | an Input HopID is used once per Ingress Adapter and an Output HopID once per Egress Adapter |
| U4-P3 | PathImmutable | USB4 8.2.3.4 CM note | after Valid is set the Connection Manager changes only Weight and Valid of the entry |
| U4-P4 | PathTeardownOrder | USB4 5.4 | a Path is torn down from the Destination Adapter toward the Source Adapter |
