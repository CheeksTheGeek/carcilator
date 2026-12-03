<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Ethernet rule catalogue

Generated from the `Rule` enums by `tests/catalogue.rs` (`ETH_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable. `Source` is a clause of IEEE Std 802.3-2022 (or the named standard: 802.1Q-2022, 1588-2019) or `defined here` (see README.md for the reasoning behind each such choice).

## MAC

MAC frame checker (`eth::rules::MacRule`, `eth::mac`): frame format, sizes, FCS, gap, VLAN tags, MAC Control, PAUSE and PFC.

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-M1 | Preamble | 3.2.1, 22.2.3.2.1 | a transmitted frame starts with exactly 7 preamble octets 10101010 (0x55 sent LSB first) before the SFD |
| ETH-M2 | Sfd | 3.2.2 | the start frame delimiter after the preamble is 10101011 (octet 0xD5 sent LSB first) |
| ETH-M3 | MinSize | 3.2.8, 4.4.2 Table 4-2 | a frame from DA through FCS is at least minFrameSize = 512 bits (64 octets) |
| ETH-M4 | MaxSize | 3.2.7, 4.4.2 Table 4-2 | a frame from DA through FCS is at most the configured maximum: 1518 octets (basic), 1522 (Q-tagged) or 2000 (envelope frames) |
| ETH-M5 | Fcs | 3.2.9, 3.4 c) | the FCS octets equal the CRC-32 of DA, SA, Length/Type, client data and pad |
| ETH-M6 | LengthTypeReserved | 3.2.6 | the Length/Type field is not in 1501..1535: values up to 1500 are a length, 1536 and up an EtherType |
| ETH-M7 | LengthField | 3.2.6 a), 3.4 a) | when Length/Type is a length (at most 1500) the frame carries at least that many client data octets, the rest being pad |
| ETH-M8 | PadSize | 3.2.8 | a frame whose Length/Type is a length is padded to exactly max[minFrameSize, header + length + FCS], no longer |
| ETH-M9 | Ipg | 4.2.3.2.2, 4.4.2 Table 4-2, 1.4.362 | the gap from the end of one frame to the start of the next preamble is at least interPacketGap = 96 bit times (checker parameter for a receive side, whose gap may shrink) |
| ETH-M10 | ControlLen | 31.4.1 | a MAC Control frame (EtherType 88-08) is exactly minFrameSize long: fixed length, parameters padded with zeros |
| ETH-M11 | ControlReserved | 31.4.1.6, 31D.2 | the Reserved field of a MAC Control frame is transmitted as zeros |
| ETH-M12 | ControlOpcode | 31.4.1.4, Annex 31A (defined here: only the PAUSE and PFC opcodes are supported) | a MAC Control frame carries the PAUSE (0x0001) or PFC (0x0101) opcode |
| ETH-M13 | PauseFormat | 31B.1, 31B.3.1, 31.4.1.2 | a PAUSE frame goes to 01-80-C2-00-00-01 and carries an individual (unicast) source address |
| ETH-M14 | PfcFormat | 31D.1, 31D.2, 31D.3 | a PFC frame goes to 01-80-C2-00-00-01, has an individual source address and a zero most significant octet of priority_enable_vector |
| ETH-M15 | PauseObey | 31B.3.3, 31B.2 | after a valid PAUSE with pause_time > 0 the receiving station starts no data frame (non-MAC-Control) until pause_time x 512 bit times have passed (the reaction time of one pause quantum is defined here) |
| ETH-M16 | PfcObey | 31D.2, 802.1Q 36.1.3 | after a valid PFC with e[n] = 1 and time[n] > 0 the receiving station starts no data frame of priority n (the VLAN PCP; untagged frames are priority 0) until time[n] x 512 bit times have passed (reaction time defined here) |
| ETH-M17 | VlanVid | 802.1Q 9.6 Table 9-2 | the VID of a transmitted VLAN tag is not the reserved value 0xFFF |
| ETH-M18 | VlanNest | 802.1Q 9.5, 3.2.7 | a customer tag (TPID 0x8100) is not followed by a service tag (TPID 0x88A8): the S-tag is the outer one |
