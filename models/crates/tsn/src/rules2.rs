// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rule enums added by later slices (re-exported from `rules`).

use periph::rule_enum;

rule_enum! {
    /// A VLAN priority rule (IDs `TSN-V`), 802.1Q-2022 6.9.3, 6.9.4, 8.6.6, 34.5.
    pub enum VlanRule {
        PcpEncode => ("TSN-V1", "6.9.3 Table 6-2", "the Priority Code Point of a transmitted VLAN tag is the entry of the Priority Code Point Encoding Table of the Port (row 8P0D, 7P1D, 6P2D or 5P3D) for the frame's priority and drop_eligible"),
        PcpDecode => ("TSN-V2", "6.9.3 Table 6-3", "the priority and drop_eligible a received PCP decodes to are the entries of the Priority Code Point Decoding Table of the Port"),
        EncodingConstraint => ("TSN-V3", "6.9.3 a), c)", "a modified encoding table never maps a lower priority (same drop_eligible) to a higher PCP, and, except for priorities 0 and 1, never maps a priority with drop_eligible to a higher PCP than the same priority without"),
        Regeneration => ("TSN-V4", "6.9.4 Table 6-4", "the default priority regeneration table maps each received priority to itself, within the range 0 to 7"),
        TcMap => ("TSN-V5", "8.6.6 Table 8-5, 34.5 Table 34-1, Table 34-2 (recommended mappings)", "the Traffic Class Table of a Port with N traffic classes is the recommended mapping of Table 8-5, or of Table 34-1 / Table 34-2 when the credit-based shaper carries SR class A and B / SR class B"),
    }
}

rule_enum! {
    /// A gPTP rule (IDs `TSN-A`), IEEE 802.1AS-2025 Clauses 10 and 11 and Annex B, full-duplex Ethernet.
    pub enum GptpRule {
        Header => ("TSN-A1", "10.6.2.2.1 .. 10.6.2.2.13, 11.4.2, 8.1 (majorSdoId 0x1, minorSdoId 0x00), 10.6.2.2.3 (minorVersionPTP 1), 10.6.2.2.4 (versionPTP 2)", "the common header of every gPTP message: majorSdoId 1, minorSdoId 0, versionPTP 2, minorVersionPTP 1, controlField 0, messageTypeSpecific 0 and the reserved octets of the message zero"),
        Transport => ("TSN-A2", "11.3.3, 11.3.4, 11.3.5, 11.3.9", "a gPTP message is an untagged frame (no VLAN tag, no priority tag) to 01-80-C2-00-00-0E with EtherType 0x88F7 and the MAC address of the egress port as individual source address"),
        Length => ("TSN-A3", "11.4.3 Table 11-8, 11.4.4 Table 11-10, 10.6.2.2.5", "messageLength is the number of octets of the message: Sync 44, Follow_Up 76, Pdelay_Req, Pdelay_Resp and Pdelay_Resp_Follow_Up 54"),
        Flags => ("TSN-A4", "10.6.2.2.8 Table 10-9", "twoStepFlag is TRUE in a two-step Sync and in Pdelay_Resp, every other flag bit of these messages is FALSE"),
        Domain => ("TSN-A5", "8.1, 10.6.2.2.6, 11.4.2.4", "domainNumber is 0 in Pdelay_Req, Pdelay_Resp and Pdelay_Resp_Follow_Up; the domainNumber of every message is in 0 to 127"),
        Sequence => ("TSN-A6", "11.3.8, 11.4.2.8", "the sequenceId of a Sync and of a Pdelay_Req is one more than that of the previous one of the port; a Follow_Up carries the sequenceId of its Sync"),
        LogInterval => ("TSN-A7", "11.4.2.9, 10.7.2.2", "logMessageInterval is currentLogSyncInterval in Sync and Follow_Up, currentLogPdelayReqInterval in Pdelay_Req, currentLogAnnounceInterval in Announce and 0x7F in Pdelay_Resp and Pdelay_Resp_Follow_Up"),
        SyncRate => ("TSN-A8", "10.7.2.3", "the arithmetic mean of the intervals between Sync messages is within +-30% of 2^currentLogSyncInterval seconds and at least 90% of the intervals are within +-30% of it"),
        PdelayRate => ("TSN-A9", "11.5.2.2, 11.5.2.2 NOTE 4, 11.2.19.4 Figure 11-9 (currentTime - pdelayIntervalTimer >= pdelayReqInterval)", "no interval between Pdelay_Req messages is shorter than 2^currentLogPdelayReqInterval seconds (this implies the shall of 11.5.2.2: an arithmetic mean not less than 0.9 x 2^currentLogPdelayReqInterval)"),
        FollowUpPair => ("TSN-A10", "11.2.15 Figure 11-7, 11.4.4, defined here: before the next Sync", "every two-step Sync is followed by exactly one Follow_Up before the next Sync, and a Follow_Up follows a Sync"),
        PdelayPair => ("TSN-A11", "11.2.20 Figure 11-10, 11.2.19.4 Figure 11-9", "a Pdelay_Req is answered by one Pdelay_Resp and one Pdelay_Resp_Follow_Up that carry its sequenceId and the requestingPortIdentity of the requester, the Pdelay_Resp_Follow_Up after the Pdelay_Resp"),
        Turnaround => ("TSN-A12", "B.2.3 (should)", "the pdelay turnaround time, from receipt of a Pdelay_Req to sending the Pdelay_Resp, is at most 10 ms (a recommendation: 'should')"),
        FollowUpTlv => ("TSN-A13", "11.4.4.3 Table 11-11", "the Follow_Up information TLV is present and has tlvType 3, lengthField 28, organizationId 00-80-C2 and organizationSubType 1"),
        MeanLinkDelay => ("TSN-A14", "11.2.19.3.4 Equation (11-5), 11.2.2 (meanLinkDelayThresh, Table 11-1)", "the meanLinkDelay of a Port equals (r (t4 - t1) - (t3 - t2)) / 2 over the timestamps of the exchange and the neighborRateRatio, within the tolerance of the timestamp unit, and agrees with the propagation delay of the link"),
        RateRatio => ("TSN-A15", "11.2.19.3.3, B.2.4", "the neighborRateRatio of a Port is the ratio of the elapsed times of the peer's and its own clock between two exchanges and its error does not exceed 0.1 ppm"),
        AsCapable => ("TSN-A16", "11.2.2, 11.2.19.4 Figure 11-9, 10.3.6.1 (DisabledPort), 11.5.3, 11.5.4", "a Port sends Sync and Follow_Up only while it is a time transmitter port with asCapable TRUE: asCapable is TRUE once peer delay responses have arrived, meanLinkDelay is at most the threshold (800 ns for 1000BASE-T), and falls after more than allowedLostResponses lost responses or allowedFaults faults"),
        TimeError => ("TSN-A17", "B.3", "the synchronized time of a PTP Instance within seven hops of the grandmaster is within 1 microsecond peak-to-peak of the grandmaster time in steady state"),
        AnnounceRate => ("TSN-A18", "10.7.2.2", "the arithmetic mean of the intervals between Announce messages is within +-30% of 2^currentLogAnnounceInterval seconds and at least 90% of the intervals are within +-30% of it"),
    }
}

rule_enum! {
    /// A best timeTransmitter clock algorithm rule (IDs `TSN-B`), IEEE 802.1AS-2025 10.3.
    pub enum BmcaRule {
        VectorOrder => ("TSN-B1", "10.3.2, 10.3.4", "priority vectors are totally ordered with a lesser value better and an earlier component more significant (rootSystemIdentity, stepsRemoved, sourcePortIdentity, receiving portNumber), a grandmaster-capable root always better than a non-capable one"),
        AnnounceFields => ("TSN-B2", "10.3.5, 10.6.3.2.2 .. 10.6.3.2.6", "an Announce carries the first three components of the timeTransmitterPriorityVector of the sending Port: the root's identity and the stepsRemoved of the sender (the gm path plus one when not the root)"),
        Selection => ("TSN-B3", "10.3.5", "the grandmaster priority vector of an instance is the best of its system priority vector and every gmPathPriorityVector (a received vector with stepsRemoved + 1) not originating from the instance itself"),
        PortState => ("TSN-B4", "10.3.6.1", "the state of a Port is DisabledPort when not operational or not asCapable, TimeReceiverPort for the source of the gm vector, TimeTransmitterPort when its timeTransmitterPriorityVector is better than the vector it holds, PassivePort otherwise"),
        AnnounceTimeout => ("TSN-B5", "10.7.3.2", "announceReceiptTimeout is the number of announce intervals without an Announce before a time receiver Port times out: default 3, range 2 through 255"),
    }
}

rule_enum! {
    /// A per-stream filtering and policing rule (IDs `TSN-F`), 802.1Q-2022 8.6.5.2 .. 8.6.5.5, 8.6.10.
    pub enum PsfpRule {
        MaxSdu => ("TSN-F1", "8.6.5.3.1", "a frame whose SDU exceeds the maximum SDU size of its stream filter (when not 0) is discarded, and with StreamBlockedDueToOversizeFrameEnable every later frame of the filter is discarded too"),
        GateClosed => ("TSN-F2", "8.6.5.4 b), Table 8-4, 8.6.10", "a frame received while the operational stream gate state of its stream filter is closed is discarded"),
        OctetsLeft => ("TSN-F3", "8.6.5.4 Table 8-4 (IntervalOctetMax), 8.6.10.8 (IntervalOctetsLeft)", "a frame is discarded when its SDU is larger than the octets left in the current interval of the stream gate (IntervalOctetsLeft is reset to IntervalOctetMax when an operation starts, 8.6.10.8: a frame larger than the octets left is discarded, otherwise its octets are subtracted; a frame exactly as large as the octets left passes: defined here)"),
        Permanent => ("TSN-F4", "8.6.5.4 i), j), 8.6.5.5 (MarkAllFramesRed)", "after a discard caused by a closed gate or exceeded octets with the permanent discarding enabled, every later frame of the gate is discarded until management resets the condition"),
        Ipv => ("TSN-F5", "8.6.5.4 c), 8.6.6", "a frame that passes a stream gate whose operational IPV specification is an IPV is queued by that IPV instead of its priority; the null IPV leaves the priority"),
        MeterColor => ("TSN-F6", "8.6.5.5 (MEF 10.3 bandwidth profile, DropOnYellow; the bucket algorithm is defined here)", "a frame is discarded when the flow meter marks it red, or yellow with DropOnYellow, and is marked drop eligible when yellow without DropOnYellow"),
        Pass => ("TSN-F7", "8.6.5.2 a), 8.6.5.2", "a frame that no stream filter, stream gate or flow meter discards, and a frame that matches no stream filter, is queued"),
        Counters => ("TSN-F8", "8.6.5.3 h) .. m)", "the counters of a stream filter (matching, passing SDU, not passing SDU, passing frame, not passing frame, red frames) count exactly the frames of those outcomes"),
    }
}

rule_enum! {
    /// A frame preemption rule (IDs `TSN-P`), 802.1Q-2022 6.7.2, 8.6.8, 8.6.8.4 Table 8-7, 12.30, on the MAC Merge sublayer of 802.3-2022 Clause 99.
    pub enum PreRule {
        StatusTable => ("TSN-P1", "6.7.2, 12.30.1.1.1, 8.6.8", "a frame of a priority whose frame preemption status is express is sent as an express packet and never fragmented; a frame of a preemptable priority is sent as a preemptable packet"),
        Hold => ("TSN-P2", "8.6.8, Table 8-7 (Set-And-Hold-MAC), 12.30.1.2", "no preemptable frame is in progress or starts from the start of a Set-And-Hold-MAC operation until the next Set-And-Release-MAC: the hold has taken effect by then"),
        Release => ("TSN-P3", "Table 8-7 (Set-And-Release-MAC), 12.30.1.3, 8.6.8, defined here: a frame that becomes available within holdAdvance plus one selection latency before a hold is treated as available at the release (it cannot be cut before the hold takes effect)", "a preemptable frame that is available once the MAC is released starts within the selection latency (defined here) of the release or of its availability; an interrupted frame restarts (each continuation fragment) within the selection latency of the line being free"),
        ExpressDelay => ("TSN-P4", "99.3.5 (minimum mData), 99.4.4 (preemption only if at least 60 octets were sent and at least 64 remain), 8.6.8, defined here (bound)", "an express frame (of an express priority) is delayed behind a preemptable frame only until the next preemption point: at most the time of a minimum fragment, its mCRC and the interpacket gap; behind an mPacket that 99.4.4 does not let it interrupt (fewer than 64 octets would remain) it waits for the end of that mPacket and its gap"),
        Advance => ("TSN-P5", "Table 8-7, 12.30.1.2, 12.30.1.3, 12.30.1.5", "holdRequest hold is issued at least holdAdvance, and release at least releaseAdvance, before the gate operation it belongs to"),
    }
}

rule_enum! {
    /// A Bridge Port rule (IDs `TSN-BR`), 802.1Q-2022 8.6.6 on the way from per-stream classification to the queues.
    pub enum BridgeRule {
        Queue => ("TSN-BR1", "8.6.6 c), d), e)", "a frame that passes the stream filters is queued in the traffic class the Traffic Class Table gives for its IPV when the stream gate assigned one, otherwise for its priority"),
        KeepsPriority => ("TSN-BR2", "8.6.6 (the IPV is used only to determine the traffic class)", "the IPV selects the queue only: the frame is transmitted with the priority it was received with"),
    }
}

rule_enum! {
    /// An end station (Talker) rule (IDs `TSN-E`), 802.1Q-2022 34.4, 34.6.1.1.
    pub enum EndRule {
        SrExclusive => ("TSN-E1", "34.6.1.1", "a Talker uses the priorities associated with the SR classes exclusively for the frames of its registered streams"),
        Tspec => ("TSN-E2", "34.4, 34.6.1.1, Equations (34-1), (34-2)", "a Talker places no frame longer than MaxFrameSize into a stream's queue (the at most MaxIntervalFrames frames per classMeasurementInterval follow from the per-stream shaper of TSN-E3, which paces the stream at its bandwidth)"),
        StreamShaper => ("TSN-E3", "34.6.1.1, Figure 34-1, 8.6.8.2", "the per-stream queue of a Talker uses the credit-based shaper algorithm with idleSlope the stream's bandwidth (Equation (34-3)): a frame is released only with credit zero or positive"),
        ClassSlope => ("TSN-E4", "34.6.1.1, 34.4 Equation (34-3)", "the idleSlope of the outbound queue of a priority is the sum of the idleSlope values of all streams using that priority on the Port"),
    }
}
