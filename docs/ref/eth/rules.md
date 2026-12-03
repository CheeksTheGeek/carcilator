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

## XGMII

XGMII character stream checker (`eth::rules::XgmiiRule`, `eth::xgmii`): control characters, start lane, framing, deficit idle count, ordered sets, link fault signalling.

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-X1 | ControlCode | 46.3.1.2 Table 46-3, 46.3.2.2 Table 46-4 | a control character (C = 1) is Idle 0x07, Sequence 0x9C, Start 0xFB, Terminate 0xFD or Error 0xFE; every other value is reserved (0x06, the LPI request, needs EEE, which is not supported here: defined here) |
| ETH-X2 | StartLane | 46.2.2, 46.3.1.4, Table 46-3 | the Start character is on lane 0 of an XGMII transfer (lane 0 or 4 of a 64-bit column) |
| ETH-X3 | SequenceLane | Table 46-3, 46.3.4 | the Sequence character is on lane 0 of an XGMII transfer (lane 0 or 4 of a 64-bit column) |
| ETH-X4 | InFrame | 46.2.2, 46.2.3, 46.2.4, 46.2.1 | between Start and Terminate every lane carries data (C = 0), the Error character excepted (no Idle, Start or Sequence character inside a frame), and outside a frame every lane carries a control character (no stray data) |
| ETH-X5 | AfterTerminate | 46.2.4, 49.2.13.2.3 (T_BLOCK_TYPE: all characters following /T/ are valid control characters) | the lanes after the Terminate character of a transfer are control characters, not data |
| ETH-X6 | SequenceSet | 46.3.4 Table 46-5 | a Sequence ordered set is the Sequence character on lane 0 then data octets 0x00, 0x00 and a type 0x01 (Local Fault), 0x02 (Remote Fault) or 0x03 (Link Interruption); 0x00 and 0x04 and up are reserved |
| ETH-X7 | DeficitIdle | 46.3.1.4 (method 2), 46.2.1, 4.4.2 | with IFG the octets from the Terminate character through the last Idle before the next Start (the Terminate counts), the deficit idle count DIC = max(0, DIC + 12 - IFG) never exceeds 3 |
| ETH-X8 | RxMinIpg | 46.2.1 | the interpacket gap at the XGMII of a receiving RS is at least five octets |
| ETH-X9 | LinkFaultTx | 46.3.4 (Figure 46-11) | while link_fault is Local Fault (four Local Fault ordered sets received, each less than 128 columns apart) the RS sends Remote Fault ordered sets continuously (reaction window defined here) |
| ETH-X10 | LinkFaultIdle | 46.3.4 (Figure 46-11) | while link_fault is Remote Fault or Link Interruption the RS sends only Idle control characters (reaction window defined here) |

## GMII

GMII pin timing and encodings (`eth::rules::GmiiRule`, `eth::gmii`), full duplex.

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-G1 | Period | 35.5.2.3 Table 35-8 (tPERIOD) | the GTX_CLK period is between 7.50 ns and 8.50 ns |
| ETH-G2 | Frequency | 35.2.2.1, Table 35-8 (fFREQ) | the GTX_CLK frequency is 125 MHz +- 100 ppm (judged on a window of 256 periods) |
| ETH-G3 | HighLow | 35.5.2.3 Table 35-8 (tHIGH, tLOW) | GTX_CLK is high for at least 2.50 ns and low for at least 2.50 ns |
| ETH-G4 | Setup | 35.5.2.3 Table 35-8 (tSETUP) | TXD, TX_EN and TX_ER are stable at least 2.50 ns before the rising edge of GTX_CLK |
| ETH-G5 | Hold | 35.5.2.3 Table 35-8 (tHOLD) | TXD, TX_EN and TX_ER stay stable at least 0.50 ns after the rising edge of GTX_CLK |
| ETH-G6 | Encoding | 35.2.2.4 Table 35-1 (full duplex: carrier extension and LPI are not used: defined here) | TX_ER is not asserted while TX_EN is deasserted (reserved codes, LPI 0x01, carrier extend 0x0F / 0x1F) |

## MII

MII pin timing and encodings (`eth::rules::MiiRule`, `eth::mii`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-I1 | Frequency | 22.2.2.1 | TX_CLK is 25% of the nominal data rate +- 100 ppm (25 MHz at 100 Mb/s, 2.5 MHz at 10 Mb/s; judged on a window of 64 periods) |
| ETH-I2 | Duty | 22.2.2.1 | the TX_CLK duty cycle is between 35% and 65% inclusive |
| ETH-I3 | ClockToOutput | 22.3.1, Figure 22-16 | TXD, TX_EN and TX_ER change within 25 ns after the rising edge of TX_CLK (the minimum of 0 ns cannot be violated: a change before an edge is a change after the previous one) |
| ETH-I4 | OddNibble | 22.2.3.5, 3.4 b) | a frame crosses the MII as a whole number of octets: an even number of nibbles while TX_EN is asserted |
| ETH-I5 | TxErIdle | 22.2.2.4 Table 22-1 (EEE and PLCA are not supported: defined here) | TX_ER is not asserted while TX_EN is deasserted (reserved 0000, LPI 0001, PLCA 0010 / 0011) |
| ETH-I6 | RxSetup | 22.3.2, Figure 22-17 | on the receive side RXD, RX_DV and RX_ER are stable at least 10 ns before the rising edge of RX_CLK |
| ETH-I7 | RxHold | 22.3.2, Figure 22-17 | on the receive side RXD, RX_DV and RX_ER stay stable at least 10 ns after the rising edge of RX_CLK |

## MDIO

MDIO management frames and timing (`eth::rules::MdioRule`, `eth::mdio`), Clause 22 and Clause 45.

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-D1 | Preamble | 22.2.4.5.2, 45.3.2 | a management frame is preceded by 32 contiguous one bits (the shorter preamble of a station that suppresses it is a checker option) |
| ETH-D2 | Opcode | 22.2.4.5.4, 45.3.4 | the operation code is 10 (read) or 01 (write) for ST = 01, and 00 (address), 01 (write), 11 (read) or 10 (post-read-increment-address) for ST = 00; ST = 01 with OP 00 or 11 is not defined |
| ETH-D3 | Turnaround | 22.2.4.5.7, 45.3.7 | the turnaround is 10 driven by the station for a write or address frame; for a read the PHY drives 0 in the second bit time after a high impedance first bit |
| ETH-D4 | StaSetup | 22.3.4 Figure 22-18, 45.4.2 | MDIO driven by the station is stable at least 10 ns before the rising edge of MDC |
| ETH-D5 | StaHold | 22.3.4 Figure 22-18, 45.4.2 | MDIO driven by the station stays stable at least 10 ns after the rising edge of MDC |
| ETH-D6 | PhyDelay | 22.3.4 Figure 22-19, 45.4.2 | MDIO driven by the PHY changes within 300 ns after the rising edge of MDC |
| ETH-D7 | MdcPeriod | 22.2.2.13 | the MDC period is at least 400 ns |
| ETH-D8 | MdcHighLow | 22.2.2.13 | MDC is high for at least 160 ns and low for at least 160 ns |

## PCS

10GBASE-R PCS block stream checker and receive state models (`eth::rules::PcsRule`, `eth::pcs`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-P1 | SyncHeader | 49.2.4.3, 49.2.4.6 a) | the sync header of a block is 01 (data) or 10 (control); 00 and 11 are invalid |
| ETH-P2 | BlockType | 49.2.4.3 Figure 49-7, 49.2.4.6 b) | the block type field of a control block is one of 0x1E, 0x2D, 0x33, 0x4B, 0x55, 0x66, 0x78, 0x87, 0x99, 0xAA, 0xB4, 0xCC, 0xD2, 0xE1, 0xFF; all other values are reserved |
| ETH-P3 | ControlCode | 49.2.4.4 Table 49-1, 49.2.4.6 c) | every 7-bit control code of a control block is one of Table 49-1 (idle 0x00, error 0x1E and the reserved codes; /E/ is not sent inside a block of valid control characters; LPI 0x06 needs EEE, not supported here: defined here) |
| ETH-P4 | OrderedSet | 49.2.4.5, Table 49-1, 49.2.4.6 d) | the O code of an ordered set is 0x0 (Sequence); 0xF (signal ordered set) is invalid on an Ethernet PHY |
| ETH-P5 | BlockSequence | 49.2.13.3 Figures 49-16 and 49-17, 49.2.4.9 | blocks follow the transmit state diagram: a Start block opens a frame, only data blocks follow until the Terminate block, which is followed by a control block; no data or Terminate block outside a frame, no control or Start block inside one |
| ETH-P6 | Reserved | 49.2.4.3 | the single-bit and blank fields of a control block (the 4 bits after the control codes of 0x33 and 0x66, the bits of the Terminate position) are sent as zero |
| ETH-P7 | Scrambler | 49.2.6 Figure 49-8 (a run of 8 undecodable blocks as the symptom: defined here) | the payload is scrambled with 1 + x^39 + x^58: eight consecutive blocks that do not decode after descrambling are one scrambler violation, not eight bad blocks |
| ETH-P8 | BlockLock | 49.2.13.3 Figure 49-14, 49.2.9 | block_lock and the SLIP requests follow the lock state diagram: lock after 64 valid sync headers without an invalid one, no lock while invalid headers hunt, loss of lock at 16 invalid headers of 64 (judged against the state diagram model on the same headers) |
| ETH-P9 | HiBer | 49.2.13.3 Figure 49-15, 49.2.13.2.5 | hi_ber is set when 16 invalid sync headers are counted within a 125 us window and cleared at the end of the first window with fewer (judged against the state diagram model on the same headers, window length checker parameter) |
| ETH-P10 | TestPattern | 49.2.12, 49.2.8 | in pseudo-random test pattern mode the test-pattern error counter counts blocks that differ from the data pattern or its inverse, except the first of each 128-block window |

## PTP

IEEE 1588 messages over Ethernet and timestamp correctness at the xMII (`eth::rules::PtpRule`, `eth::ptp`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-T1 | Transport | 1588-2019 Annex E.2, E.3 Table E.1 | a PTP message has EtherType 0x88F7 and goes to 01-1B-19-00-00-00 (peer delay messages to 01-80-C2-00-00-0E) |
| ETH-T2 | Version | 1588-2019 13.3.2.4, 13.3.2.5 | versionPTP is 2 and minorVersionPTP is 0 or 1 |
| ETH-T3 | Length | 1588-2019 13.3.2.6, 13.6, 13.7, 13.8 (TLVs: defined here, none are generated) | messageLength is the fixed length of the message (Sync, Delay_Req, Follow_Up 44 octets, Delay_Resp 54) and does not exceed the client data of the frame |
| ETH-T4 | Fields | 1588-2019 13.3.2.8 Table 37, 13.3.2.10, 13.3.2.13, 13.3.2.14 Table 42 | twoStepFlag only in Sync (and Pdelay_Resp), the reserved flagField bits and the Announce flags zero, messageTypeSpecific and controlField zero, logMessageInterval 0x7F in Delay_Req |
| ETH-T5 | TimestampRange | 1588-2019 5.3.3 | the nanosecondsField of a Timestamp is below 10^9 |
| ETH-T6 | OriginTimestamp | 1588-2019 7.3.4.1, 7.3.4.2, 9.5.9, 11.2.2 (one-step) | a one-step Sync carries originTimestamp + correctionField equal to the time its message timestamp point (the first symbol after the SFD) passed the observation plane, within the tolerance (defined here: 1 ps, the rounding of the correctionField) |
| ETH-T7 | TwoStep | 1588-2019 13.3.2.8 Table 37, 13.7, 9.5.10 (window defined here) | a Sync with twoStepFlag is followed by a Follow_Up of the same sequenceId whose preciseOriginTimestamp is the time the Sync passed its timestamp point; a Follow_Up belongs to such a Sync |
| ETH-T8 | DelayResp | 1588-2019 13.8, 11.3.2 (window defined here) | a Delay_Resp echoes the sequenceId and sourcePortIdentity of an open Delay_Req and its receiveTimestamp is the time that Delay_Req passed the timestamp point at the responder |

## FEC

BASE-R FEC (Clause 74) block checker and receive judge (`eth::rules::FecRule`, `eth::fec74`, `eth::fecchk`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-F1 | Parity | 74.7.4.4 Equations 74-1 to 74-3, Table 74-1 | the 32 parity bits of an FEC block are p(x) = x^32 m(x) mod g(x), g(x) = x^32 + x^23 + x^21 + x^11 + x^2 + 1, over the 2080 transcoded bits, sent last |
| ETH-F2 | Scrambled | 74.7.4.4.1 (Figure 74-8, Table 74A-4) | the 2112 bits of an FEC block are scrambled with the PN-2112 sequence (polynomial 1 + x^39 + x^58, initial state S57 = 1, S(i-1) = Si xor 1) |
| ETH-F3 | Transcode | 74.7.3, 74.7.4.2 | the transcode bit of a 65-bit word is the second sync header bit XOR payload bit 8 (the first sync bit is dropped) |
| ETH-F4 | ErrorIndication | 74.7.4.5 b), 74.7.4.5.1 | with FEC_Enable_Error_to_PCS an uncorrectable FEC block sets both sync bits to 11 in blocks 1, 9, 17, 25 and 32 (10GBASE-R, 25GBASE-R) or in all 32 blocks (40GBASE-R, 100GBASE-R); a correctable or good block is never marked |
| ETH-F5 | Correction | 74.7.1, 74.7.4.5.1 | the decoder corrects every burst of up to 11 bits in an FEC block: the blocks it delivers equal the blocks sent |
| ETH-F6 | Lock | 74.7.4.7, 74.10.3 Figure 74-11 (n = 4, m = 8) | fec_block_lock follows the FEC lock state diagram: set after 4 consecutive blocks with good parity, cleared after 8 consecutive blocks with bad parity, a bad block while not locked slips the candidate start by one bit |

## MLPCS

40GBASE-R / 100GBASE-R multi-lane PCS (Clause 82): lanes, alignment markers, BIP, skew, receive diagrams (`eth::rules::MlRule`, `eth::mlpcs`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-L1 | AmFixed | 82.2.7 Figure 82-9, Tables 82-2 and 82-3 | an alignment marker is 10 M0 M1 M2 BIP3 M4 M5 M6 BIP7 with M0..M2 the entry of the lane marker table, M4..M6 their bit-wise inversion and BIP7 the inversion of BIP3 |
| ETH-L2 | AmPeriod | 82.2.7 | alignment markers are inserted after every 16383 66-bit blocks on each PCS lane |
| ETH-L3 | LaneUnique | 82.2.19.3 (deskew), 82.2.14 | the lane markers of the physical lanes are all different and cover every PCS lane number (0..3 or 0..19) |
| ETH-L4 | Bip3 | 82.2.8 Table 82-4 | BIP3 of a marker is the even parity, per bit of Table 82-4, over the blocks of the lane from and including the previous marker, excluding the marker itself |
| ETH-L5 | Skew | Table 80-8 (at PCS receive) | the skew between PCS lanes at the PCS receive input is at most 1856 UI (40GBASE-R) or 928 UI (100GBASE-R) |
| ETH-L6 | AmLockState | 82.2.19.3 Figure 82-13 | am_lock of a lane follows the alignment marker lock diagram: two equal valid markers 16384 blocks apart lock, four in a row that differ from the locked marker unlock |
| ETH-L7 | Deskew | 82.2.19.3 Figure 82-14 | align_status is true exactly when every lane has am_lock, the lanes carry different markers and the skew is within the limit |
| ETH-L8 | LaneBlockLock | 82.2.19.3 Figure 82-12 | rx_block_lock of a lane follows the lane block lock diagram: 64 valid sync headers in a row lock, 65 invalid headers within a window of 1024 unlock, an invalid header while not locked slips |

## Pins

Four-state pin check shared by every monitor (`eth::rules::PinRule`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-U1 | Unknown | defined here (four-state pins: IEEE 1800 4.2) | an active interface carries only 0 and 1: an X or Z value on a monitored pin after the interface left reset is a violation (the value is never trusted or indexed) |
