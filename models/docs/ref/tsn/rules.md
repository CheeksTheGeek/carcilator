<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# TSN rule catalogue

Generated from the `Rule` enums by `tests/catalogue.rs` (`TSN_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable. `Source` is a clause of IEEE Std 802.1Q-2022 (or the named standard: 802.1AS-2025, 802.3-2022, 802.1Qcw-2023, 802.1Qdx-2024) or `defined here` (see README.md for the reasoning behind each such choice). `history.md` gives, for every rule, the revision of the standard that introduced or changed it.

## Scheduled traffic

Transmission gates and the gate control list as seen at a transmitting Port (`tsn::rules::GclRule`, `tsn::gcl`, `tsn::port`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-G1 | GateClosed | 8.6.8.4 (Closed: queued frames are not selected for transmission), 8.6.8 a) | a frame is not started from a queue whose transmission gate is closed |
| TSN-G2 | GuardBand | 8.6.8.4, 12.4.2.2 | a frame is not started unless the frame plus the media-dependent overhead (12.4.2.2: 20 octets for 802.3, defined as preamble, SFD and a 12 octet minimal gap) fits before the next gate-close event of its queue |
| TSN-G3 | MaxSdu | 8.6.8.4 (queueMaxSDU), 6.5.2 b8), 12.29 (queue-max-sdu, 0 = the maximum of the MAC) | a frame whose mac_service_data_unit exceeds queueMaxSDU of its traffic class is discarded, not transmitted |
| TSN-G4 | GateState | 8.6.9.1, 8.6.9.2, 8.6.9.4.21 OperGateStates, Figure 8-19, Figure 8-20 | the OperGateStates reported by the Port equal, at every observation, the gate states the Cycle Timer and List Execute state machines produce from the configured list: base time, cycle time, operation order and TimeIntervals to the picosecond |
| TSN-G5 | OverrunCount | 8.6.8.4 (TransmissionOverrun), 12.29.1.1.2 | the TransmissionOverrun counter of a traffic class counts exactly the frames of that queue still being transmitted when its gate-close event occurs |
| TSN-G6 | CfgCycle | 8.6.9.4.3, 8.6.9.4.19 (rational number of seconds), Qcw-2023 YANG admin-cycle-time (denominator 1..4294967295), defined here: not shorter than one tick | AdminCycleTime is a positive rational number of seconds, at least one tick |
| TSN-G7 | CfgList | 8.6.9.4.6, 12.29.1.5 SupportedListMax, Qcw-2023 YANG supported-list-max | AdminControlListLength does not exceed the SupportedListMax of the Port |
| TSN-G8 | CfgInterval | 8.6.9.2.1, 12.29.1.2.3 timeIntervalValue, Qcw-2023 YANG gate-control-entry/time-interval-value must be <= supported-interval-max | a TimeInterval does not exceed the supported-interval-max of the Port |
| TSN-G9 | CfgTick | 8.6.9.4.16 (Tick), 12.29.1.4 TickGranularity, defined here: a TimeInterval is a whole number of ticks | a TimeInterval is an integer multiple of the tick granularity of the Port's cycle timer clock |
| TSN-G10 | ConfigChangeError | 8.6.9.3.1 c), 12.29.1 ConfigChangeError | the ConfigChangeError counter increments exactly once for each re-configuration requested while the schedule is running with AdminBaseTime in the past |

## Transmission selection

Strict priority, Traffic Class Table, queue order (`tsn::rules::SelRule`, `tsn::port`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-S1 | Priority | 8.6.8 b) | a frame is selected from a queue only when no queue of a numerically higher traffic class has a frame available for transmission |
| TSN-S2 | WorkConserving | 8.6.8 a) (selected if and only if the algorithm of the queue says a frame is available), defined here: the selection latency is a checker parameter; 802.3-2022 46.3.1.4: a frame starts on lane 0 of the transmit interface, the grid of the Port (`PortCfg::start_align`) | an idle Port starts a frame whenever a queue has one available: it does not leave the line idle for longer than the selection latency while a frame is available (an instant between two grid points is available at the next one) |
| TSN-S3 | Order | 8.6.6 a), 8.6.8.1 | the frames of one traffic class (one queue) are transmitted in the order they were queued, each exactly once, with the queued length |
| TSN-S4 | ClassMap | 8.6.6, Table 8-5, 34.5 Table 34-1 / Table 34-2 | a frame is transmitted from the queue of the traffic class its priority maps to in the Traffic Class Table of the Port |

## Credit-based shaper

Credit-based shaper algorithm and its bandwidth parameters (`tsn::rules::CbsRule`, `tsn::cbs`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-C1 | Credit | 8.6.8.2 a), b), h) | a frame is started from a credit-based shaper queue only while transmitAllowed is TRUE, i.e. the credit is zero or positive |
| TSN-C2 | IdleSlopeMax | 8.6.8.2 d), Qdx-2024 YANG admin-idle-slope | idleSlope never exceeds portTransmitRate |
| TSN-C3 | SendSlope | 8.6.8.2 g) | sendSlope equals idleSlope - portTransmitRate |
| TSN-C4 | ClassOrder | 8.6.8.2 NOTE 5, 34.5 b), c) | every traffic class that uses the credit-based shaper is numerically higher than every class that uses strict priority, and at least one class uses strict priority |
| TSN-C5 | Reservable | 34.3.1, 34.3.2 (deltaBandwidth, lockClassBandwidth) | the sum of operIdleSlope over a traffic class and every higher class does not exceed the reservable bandwidth: the sum of deltaBandwidth percentages of portTransmitRate |
| TSN-C6 | GatedSlope | 8.6.8.2 d) (idleSlope = operIdleSlope x OperCycleTime / GateOpenTime when scheduled traffic is enabled) | with a gate control list the credit of a queue accumulates only while its gate is open, at idleSlope scaled by OperCycleTime / GateOpenTime |
| TSN-C7 | CreditBound | Annex L L.1 Equation (L-2), (L-3) | credit stays between loCredit = maxFrameSize x sendSlope / portTransmitRate and hiCredit = maxInterferenceSize x idleSlope / portTransmitRate when the configured maxima hold |

## VLAN priority

Priority Code Point encoding / decoding, priority regeneration, Traffic Class Table (`tsn::rules::VlanRule`, `tsn::vlan`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-V1 | PcpEncode | 6.9.3 Table 6-2 | the Priority Code Point of a transmitted VLAN tag is the entry of the Priority Code Point Encoding Table of the Port (row 8P0D, 7P1D, 6P2D or 5P3D) for the frame's priority and drop_eligible |
| TSN-V2 | PcpDecode | 6.9.3 Table 6-3 | the priority and drop_eligible a received PCP decodes to are the entries of the Priority Code Point Decoding Table of the Port |
| TSN-V3 | EncodingConstraint | 6.9.3 a), c) | a modified encoding table never maps a lower priority (same drop_eligible) to a higher PCP, and, except for priorities 0 and 1, never maps a priority with drop_eligible to a higher PCP than the same priority without |
| TSN-V4 | Regeneration | 6.9.4 Table 6-4 | the default priority regeneration table maps each received priority to itself, within the range 0 to 7 |
| TSN-V5 | TcMap | 8.6.6 Table 8-5, 34.5 Table 34-1, Table 34-2 (recommended mappings) | the Traffic Class Table of a Port with N traffic classes is the recommended mapping of Table 8-5, or of Table 34-1 / Table 34-2 when the credit-based shaper carries SR class A and B / SR class B |

## Per-stream filtering and policing

Stream filters, maximum SDU, stream gates, flow meters, counters (`tsn::rules::PsfpRule`, `tsn::psfp`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-F1 | MaxSdu | 8.6.5.3.1 | a frame whose SDU exceeds the maximum SDU size of its stream filter (when not 0) is discarded, and with StreamBlockedDueToOversizeFrameEnable every later frame of the filter is discarded too |
| TSN-F2 | GateClosed | 8.6.5.4 b), Table 8-4, 8.6.10 | a frame received while the operational stream gate state of its stream filter is closed is discarded |
| TSN-F3 | OctetsLeft | 8.6.5.4 Table 8-4 (IntervalOctetMax), 8.6.10.8 (IntervalOctetsLeft) | a frame is discarded when its SDU is larger than the octets left in the current interval of the stream gate (IntervalOctetsLeft is reset to IntervalOctetMax when an operation starts, 8.6.10.8: a frame larger than the octets left is discarded, otherwise its octets are subtracted; a frame exactly as large as the octets left passes: defined here) |
| TSN-F4 | Permanent | 8.6.5.4 i), j), 8.6.5.5 (MarkAllFramesRed) | after a discard caused by a closed gate or exceeded octets with the permanent discarding enabled, every later frame of the gate is discarded until management resets the condition |
| TSN-F5 | Ipv | 8.6.5.4 c), 8.6.6 | a frame that passes a stream gate whose operational IPV specification is an IPV is queued by that IPV instead of its priority; the null IPV leaves the priority |
| TSN-F6 | MeterColor | 8.6.5.5 (MEF 10.3 bandwidth profile, DropOnYellow; the bucket algorithm is defined here) | a frame is discarded when the flow meter marks it red, or yellow with DropOnYellow, and is marked drop eligible when yellow without DropOnYellow |
| TSN-F7 | Pass | 8.6.5.2 a), 8.6.5.2 | a frame that no stream filter, stream gate or flow meter discards, and a frame that matches no stream filter, is queued |
| TSN-F8 | Counters | 8.6.5.3 h) .. m) | the counters of a stream filter (matching, passing SDU, not passing SDU, passing frame, not passing frame, red frames) count exactly the frames of those outcomes |

## Frame preemption

Frame preemption status table, hold and release, express latency (`tsn::rules::PreRule`, `tsn::preempt`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-P1 | StatusTable | 6.7.2, 12.30.1.1.1, 8.6.8 | a frame of a priority whose frame preemption status is express is sent as an express packet and never fragmented; a frame of a preemptable priority is sent as a preemptable packet |
| TSN-P2 | Hold | 8.6.8, Table 8-7 (Set-And-Hold-MAC), 12.30.1.2 | no preemptable frame is in progress or starts from the start of a Set-And-Hold-MAC operation until the next Set-And-Release-MAC: the hold has taken effect by then |
| TSN-P3 | Release | Table 8-7 (Set-And-Release-MAC), 12.30.1.3, 8.6.8, defined here: a frame that becomes available within holdAdvance plus one selection latency before a hold is treated as available at the release (it cannot be cut before the hold takes effect) | a preemptable frame that is available once the MAC is released starts within the selection latency (defined here) of the release or of its availability; an interrupted frame restarts (each continuation fragment) within the selection latency of the line being free |
| TSN-P4 | ExpressDelay | 99.3.5 (minimum mData), 99.4.4 (preemption only if at least 60 octets were sent and at least 64 remain), 8.6.8, defined here (bound) | an express frame (of an express priority) is delayed behind a preemptable frame only until the next preemption point: at most the time of a minimum fragment, its mCRC and the interpacket gap; behind an mPacket that 99.4.4 does not let it interrupt (fewer than 64 octets would remain) it waits for the end of that mPacket and its gap |
| TSN-P5 | Advance | Table 8-7, 12.30.1.2, 12.30.1.3, 12.30.1.5 | holdRequest hold is issued at least holdAdvance, and release at least releaseAdvance, before the gate operation it belongs to |

## Bridge Port

Per-stream classification to queue (`tsn::rules::BridgeRule`, `tsn::bridge`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-BR1 | Queue | 8.6.6 c), d), e) | a frame that passes the stream filters is queued in the traffic class the Traffic Class Table gives for its IPV when the stream gate assigned one, otherwise for its priority |
| TSN-BR2 | KeepsPriority | 8.6.6 (the IPV is used only to determine the traffic class) | the IPV selects the queue only: the frame is transmitted with the priority it was received with |

## End station

Talker: Tspec, per-stream shaper, SR class priorities (`tsn::rules::EndRule`, `tsn::endstation`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-E1 | SrExclusive | 34.6.1.1 | a Talker uses the priorities associated with the SR classes exclusively for the frames of its registered streams |
| TSN-E2 | Tspec | 34.4, 34.6.1.1, Equations (34-1), (34-2) | a Talker places no frame longer than MaxFrameSize into a stream's queue (the at most MaxIntervalFrames frames per classMeasurementInterval follow from the per-stream shaper of TSN-E3, which paces the stream at its bandwidth) |
| TSN-E3 | StreamShaper | 34.6.1.1, Figure 34-1, 8.6.8.2 | the per-stream queue of a Talker uses the credit-based shaper algorithm with idleSlope the stream's bandwidth (Equation (34-3)): a frame is released only with credit zero or positive |
| TSN-E4 | ClassSlope | 34.6.1.1, 34.4 Equation (34-3) | the idleSlope of the outbound queue of a priority is the sum of the idleSlope values of all streams using that priority on the Port |

## gPTP

IEEE 802.1AS-2025 messages, intervals, peer delay, neighborRateRatio, asCapable, time accuracy (`tsn::rules::GptpRule`, `tsn::gptp`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-A1 | Header | 10.6.2.2.1 .. 10.6.2.2.13, 11.4.2, 8.1 (majorSdoId 0x1, minorSdoId 0x00), 10.6.2.2.3 (minorVersionPTP 1), 10.6.2.2.4 (versionPTP 2) | the common header of every gPTP message: majorSdoId 1, minorSdoId 0, versionPTP 2, minorVersionPTP 1, controlField 0, messageTypeSpecific 0 and the reserved octets of the message zero |
| TSN-A2 | Transport | 11.3.3, 11.3.4, 11.3.5, 11.3.9 | a gPTP message is an untagged frame (no VLAN tag, no priority tag) to 01-80-C2-00-00-0E with EtherType 0x88F7 and the MAC address of the egress port as individual source address |
| TSN-A3 | Length | 11.4.3 Table 11-8, 11.4.4 Table 11-10, 10.6.2.2.5 | messageLength is the number of octets of the message: Sync 44, Follow_Up 76, Pdelay_Req, Pdelay_Resp and Pdelay_Resp_Follow_Up 54 |
| TSN-A4 | Flags | 10.6.2.2.8 Table 10-9 | twoStepFlag is TRUE in a two-step Sync and in Pdelay_Resp, every other flag bit of these messages is FALSE |
| TSN-A5 | Domain | 8.1, 10.6.2.2.6, 11.4.2.4 | domainNumber is 0 in Pdelay_Req, Pdelay_Resp and Pdelay_Resp_Follow_Up; the domainNumber of every message is in 0 to 127 |
| TSN-A6 | Sequence | 11.3.8, 11.4.2.8 | the sequenceId of a Sync and of a Pdelay_Req is one more than that of the previous one of the port; a Follow_Up carries the sequenceId of its Sync |
| TSN-A7 | LogInterval | 11.4.2.9, 10.7.2.2 | logMessageInterval is currentLogSyncInterval in Sync and Follow_Up, currentLogPdelayReqInterval in Pdelay_Req, currentLogAnnounceInterval in Announce and 0x7F in Pdelay_Resp and Pdelay_Resp_Follow_Up |
| TSN-A8 | SyncRate | 10.7.2.3 | the arithmetic mean of the intervals between Sync messages is within +-30% of 2^currentLogSyncInterval seconds and at least 90% of the intervals are within +-30% of it |
| TSN-A9 | PdelayRate | 11.5.2.2, 11.5.2.2 NOTE 4, 11.2.19.4 Figure 11-9 (currentTime - pdelayIntervalTimer >= pdelayReqInterval) | no interval between Pdelay_Req messages is shorter than 2^currentLogPdelayReqInterval seconds (this implies the shall of 11.5.2.2: an arithmetic mean not less than 0.9 x 2^currentLogPdelayReqInterval) |
| TSN-A10 | FollowUpPair | 11.2.15 Figure 11-7, 11.4.4, defined here: before the next Sync | every two-step Sync is followed by exactly one Follow_Up before the next Sync, and a Follow_Up follows a Sync |
| TSN-A11 | PdelayPair | 11.2.20 Figure 11-10, 11.2.19.4 Figure 11-9 | a Pdelay_Req is answered by one Pdelay_Resp and one Pdelay_Resp_Follow_Up that carry its sequenceId and the requestingPortIdentity of the requester, the Pdelay_Resp_Follow_Up after the Pdelay_Resp |
| TSN-A12 | Turnaround | B.2.3 (should) | the pdelay turnaround time, from receipt of a Pdelay_Req to sending the Pdelay_Resp, is at most 10 ms (a recommendation: 'should') |
| TSN-A13 | FollowUpTlv | 11.4.4.3 Table 11-11 | the Follow_Up information TLV is present and has tlvType 3, lengthField 28, organizationId 00-80-C2 and organizationSubType 1 |
| TSN-A14 | MeanLinkDelay | 11.2.19.3.4 Equation (11-5), 11.2.2 (meanLinkDelayThresh, Table 11-1) | the meanLinkDelay of a Port equals (r (t4 - t1) - (t3 - t2)) / 2 over the timestamps of the exchange and the neighborRateRatio, within the tolerance of the timestamp unit, and agrees with the propagation delay of the link |
| TSN-A15 | RateRatio | 11.2.19.3.3, B.2.4 | the neighborRateRatio of a Port is the ratio of the elapsed times of the peer's and its own clock between two exchanges and its error does not exceed 0.1 ppm |
| TSN-A16 | AsCapable | 11.2.2, 11.2.19.4 Figure 11-9, 10.3.6.1 (DisabledPort), 11.5.3, 11.5.4 | a Port sends Sync and Follow_Up only while it is a time transmitter port with asCapable TRUE: asCapable is TRUE once peer delay responses have arrived, meanLinkDelay is at most the threshold (800 ns for 1000BASE-T), and falls after more than allowedLostResponses lost responses or allowedFaults faults |
| TSN-A17 | TimeError | B.3 | the synchronized time of a PTP Instance within seven hops of the grandmaster is within 1 microsecond peak-to-peak of the grandmaster time in steady state |
| TSN-A18 | AnnounceRate | 10.7.2.2 | the arithmetic mean of the intervals between Announce messages is within +-30% of 2^currentLogAnnounceInterval seconds and at least 90% of the intervals are within +-30% of it |

## Best timeTransmitter clock algorithm

IEEE 802.1AS-2025 10.3 (`tsn::rules::BmcaRule`, `tsn::bmca`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-B1 | VectorOrder | 10.3.2, 10.3.4 | priority vectors are totally ordered with a lesser value better and an earlier component more significant (rootSystemIdentity, stepsRemoved, sourcePortIdentity, receiving portNumber), a grandmaster-capable root always better than a non-capable one |
| TSN-B2 | AnnounceFields | 10.3.5, 10.6.3.2.2 .. 10.6.3.2.6 | an Announce carries the first three components of the timeTransmitterPriorityVector of the sending Port: the root's identity and the stepsRemoved of the sender (the gm path plus one when not the root) |
| TSN-B3 | Selection | 10.3.5 | the grandmaster priority vector of an instance is the best of its system priority vector and every gmPathPriorityVector (a received vector with stepsRemoved + 1) not originating from the instance itself |
| TSN-B4 | PortState | 10.3.6.1 | the state of a Port is DisabledPort when not operational or not asCapable, TimeReceiverPort for the source of the gm vector, TimeTransmitterPort when its timeTransmitterPriorityVector is better than the vector it holds, PassivePort otherwise |
| TSN-B5 | AnnounceTimeout | 10.7.3.2 | announceReceiptTimeout is the number of announce intervals without an Announce before a time receiver Port times out: default 3, range 2 through 255 |

## Pins

Four-state pin check shared by every monitor (`tsn::rules::PinRule`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TSN-U1 | Unknown | defined here (four-state pins: IEEE 1800 4.2) | an active interface carries only 0 and 1: an X or Z value on a monitored pin after the interface became active |
