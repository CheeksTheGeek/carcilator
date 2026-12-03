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
| ETH-T4 | Fields | 1588-2019 13.3.2.8 Table 37, 13.3.2.10, 13.3.2.13, 13.3.2.14 Table 42 | twoStepFlag only in Sync (and Pdelay_Resp), the reserved flagField bits and the Announce flags zero, messageTypeSpecific and controlField zero, logMessageInterval 0x7F in Delay_Req, Pdelay_Resp and Pdelay_Resp_Follow_Up |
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

## RS-FEC

100GBASE-R RS-FEC (Clause 91): RS(528,514) / RS(544,514) codewords, transcoding, marker mapping (`eth::rules::RsRule`, `eth::rsfec`, `eth::rs`, `eth::trans257`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-S1 | Parity | 91.5.2.7 Equations 91-1 to 91-3, Table 91-1 | every codeword is a codeword of RS(528,514) or RS(544,514) over GF(2^10) (x^10 + x^3 + 1): the parity symbols are the remainder of the message polynomial divided by g(x) |
| ETH-S2 | Distribution | 91.5.2.8 Figure 91-6 | the 10-bit symbols of a codeword are distributed to FEC lanes 0..3 round robin, lowest lane first |
| ETH-S3 | Transcode | 91.5.2.5, 91.5.3.5 | every 257-bit block is the transcoding of four valid 66-bit blocks: a group of four with an invalid sync header, or with a control block whose block type cannot be restored, is not sent |
| ETH-S4 | AmMap | 91.5.2.6 Figure 91-4, Table 82-2 | the mapped alignment markers carry, per PCS lane, M0..M2 of Table 82-2 (lanes 0..3 those of lane 0, lanes 16..19 those of lane 16), M4..M6 their inversion and BIP7 = ~BIP3, in the symbol positions of Figure 91-4 |
| ETH-S5 | AmPeriod | 91.5.2.6 | the mapped alignment markers are the first 1285 message bits of every 4096th codeword and of no other |
| ETH-S6 | AmPad | 91.5.2.6 | the 5 pad bits after the mapped alignment markers are 00101 and 11010 in an alternating pattern |
| ETH-S7 | Bip3 | 91.5.2.4, 82.2.8 | the BIP3 carried for each PCS lane is the bit interleaved parity of the lane's blocks from and including the previous marker (the data after RS decoding and transcoding) |
| ETH-S8 | Correction | 91.5.3.3 | the decoder corrects every codeword with up to t = 7 (RS(528,514)) or t = 15 (RS(544,514)) symbol errors: the delivered message equals the message sent; with more errors it is flagged uncorrected |

## RS-FEC 25G

25GBASE-R RS-FEC (Clause 108): codeword marker and RS(528,514) (`eth::rules::Rs25Rule`, `eth::rsfec25`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-Q1 | Parity | 108.5.2.5, 91.5.2.7 | every codeword is a codeword of RS(528,514) over GF(2^10) (x^10 + x^3 + 1) with the generator of Table 91-1 |
| ETH-Q2 | Transcode | 108.5.2.3, 91.5.2.5 | every 257-bit block is the transcoding of four valid 66-bit blocks |
| ETH-Q3 | CwmContent | 108.5.2.4 | the codeword marker is a 257-bit block of four alignment markers (bits <65:2> of PCS lane 0 of Table 82-2 and lanes 1..3 of Table 82-3) with BIP3 = 0x33 and BIP7 = 0xCC, followed by a zero bit |
| ETH-Q4 | CwmPeriod | 108.5.2.4 | the codeword marker is the first 257 bits of every 1024th RS-FEC codeword and of no other |
| ETH-Q5 | Correction | 108.5.3.2 | the decoder corrects every codeword with up to 7 symbol errors: the delivered message equals the message sent; with more errors it is flagged uncorrected |

## EEE

Energy-Efficient Ethernet LPI at the 10GBASE-R PCS (Clause 49 with Clause 78): transmit and receive diagrams and timers (`eth::rules::EeeRule`, `eth::eee`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-E1 | SleepTime | 49.2.13.3.1 Figure 49-12, Table 49-2 (TSL) | the PCS leaves TX_SLEEP for TX_QUIET 4.9 to 5.1 us after entering TX_SLEEP while LPI is requested (a request that ends earlier returns to TX_ACTIVE) |
| ETH-E2 | QuietTime | 49.2.13.3.1 Figure 49-12, Table 49-2 (TQL) | the PCS leaves TX_QUIET for TX_ALERT after 1.7 to 1.8 ms when LPI is still requested (refresh) and at the latest after 1.8 ms when the request ended earlier |
| ETH-E3 | AlertTime | 49.2.13.3.1 Figure 49-12, Table 49-2 (T1U) | the PCS stays in TX_ALERT for 1.1 to 1.3 us |
| ETH-E4 | WakeTime | 49.2.13.3.1 Figure 49-12, Table 49-2 (TWL) | the PCS stays in TX_WAKE for 10.9 to 11.1 us, with tx_mode DATA |
| ETH-E5 | TxSequence | 49.2.13.3.1 Figure 49-12 | the LPI transmit states follow the diagram: TX_SLEEP only from TX_ACTIVE (or TX_WAKE) with LPI requested, TX_QUIET only from TX_SLEEP, TX_ALERT only from TX_QUIET, TX_WAKE only from TX_ALERT, and tx_mode is DATA, QUIET, ALERT in the states TX_ACTIVE / SLEEP / WAKE, TX_QUIET, TX_ALERT |
| ETH-E6 | LpiCoding | 49.2.4.4 Table 49-1, 49.2.13.3 (T_TYPE = LI), 78.1.3.3.1 | while LPI is requested the PCS sends LPI blocks (block type 0x1E, all eight control codes 0x06) in TX_SLEEP and TX_WAKE and no LPI block is sent otherwise |
| ETH-E7 | RxLpi | 49.2.13.3.1 Figure 49-13, Table 49-3 | rx_lpi_active, rx_mode and block_lock of a receiving PCS follow the LPI receive diagram: RX_SLEEP on LPI blocks, RX_QUIET when the signal goes away, RX_WAKE on energy, a wake time fault after TWR (11.5 us) and a link failure after TQR (2 to 3 ms) or TWTF (10 ms) |

## MAC Merge

MAC Merge sublayer (Clause 99): mPackets, SMD, frag_count, mCRC, verify (`eth::rules::MergeRule`, `eth::merge`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-V1 | Smd | 99.3.2, 99.3.3 Table 99-1, 99.3.4 | an mPacket has 7 preamble octets (6 with an SMD-C) of 0x55 then an SMD of Table 99-1 (SMD-E 0xD5, SMD-S0..S3 0xE6 0x4C 0x7F 0xB3, SMD-C0..C3 0x61 0x52 0x9E 0x2A, SMD-V 0x07, SMD-R 0x19); the frame count of SMD-S rolls modulo 4 per preemptable frame and the SMD-C of a frame carries its frame count |
| ETH-V2 | FragCount | 99.3.4 Table 99-2 | the frag_count octet of the continuation mPackets of a frame is 0xE6, 0x4C, 0x7F, 0xB3 for the counts 0, 1, 2, 3 in order, starting with 0 at the first continuation, and a continuation follows only an interrupted frame |
| ETH-V3 | Mcrc | 99.3.6 | a non-final mPacket ends with the mCRC (the FCS of 3.2.9 over the octets of the frame from the first one after the SFD to the last of this mPacket, with 0x0000FFFF XORed), the final mPacket with the FCS of the whole frame |
| ETH-V4 | MinMData | 99.3.5, 99.4.4 | the mData of an mPacket is at least 60 octets (a verify / respond mPacket exactly 60 octets of 0x00), and a non-final mPacket at least 64 (1 + addFragSize) - 4 octets |
| ETH-V5 | Interleave | 99.3.3, 99.4.4 | an express packet may interrupt a preemptable frame, a preemptable frame is not started before the interrupted one was completed |
| ETH-V6 | Verify | 99.4.3 Figure 99-8, 99.4.7.2 (verifyLimit), 99.4.7.6 (verify_timer) | a verify mPacket is repeated verifyTime +- 20 % after the previous one while unanswered, at most verifyLimit = 3 times, and a received verify mPacket is answered by a respond mPacket (response window defined here) |

## PTP peer delay

IEEE 1588-2019 peer delay mechanism (`eth::rules::PdelayRule`, `eth::pdelay`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-T9 | Sequence | 1588-2019 11.4.2, 11.4.3 Figure 21 | a Pdelay_Resp (and Pdelay_Resp_Follow_Up) answers a Pdelay_Req of the same sequenceId, requestingPortIdentity = the requester's portIdentity |
| ETH-T10 | ResponseTimestamps | 1588-2019 11.4.3, 11.4.2 | requestReceiptTimestamp of a Pdelay_Resp is the time the Pdelay_Req passed the timestamp point at the responder and responseOriginTimestamp (one-step: with the correctionField) the time the Pdelay_Resp passed it (two-step: sent in the Pdelay_Resp_Follow_Up) |
| ETH-T11 | PathDelay | 1588-2019 11.4.3 Equation (6) | meanLinkDelay = ((t4 - t1) - (t3 - t2)) / 2 of a completed exchange equals the delay the link has (corrected by the correctionFields of one-step responses) |
| ETH-T12 | Interval | 1588-2019 11.4.2, 8.2.15.3.2 (logMinPdelayReqInterval) | Pdelay_Req messages of one port are at least 2^logMinPdelayReqInterval seconds apart (the interval given to the checker: defined here) |

## Auto-negotiation

Backplane auto-negotiation (Clause 73): DME pages, link codewords, resolution, arbitration (`eth::rules::AnRule`, `eth::an`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-A1 | Structure | 73.5.2 Figure 73-3 | a DME page is 106 transition positions: a Manchester violation delimiter (transitions at positions 1 and 5 of the first eight), then 49 clock transitions at the odd positions and 49 data positions (a transition is a one) of which the first 48 carry the page, pages follow each other without a gap |
| ETH-A2 | Delimiter | 73.5.3 Table 73-2 (T6) | the Manchester violation delimiter (the distance between its transitions and from the last one to the first clock transition) is 12.6 to 13.0 ns |
| ETH-A3 | ClockSpacing | 73.5.3 Table 73-2 (T2) | the separation between consecutive clock transitions is 6.2 to 6.6 ns |
| ETH-A4 | DataSpacing | 73.5.3 Table 73-2 (T3) | the time from a clock transition to the data transition of a one is 3.0 to 3.4 ns |
| ETH-A5 | Transitions | 73.5.3 Table 73-2 (T4) | a DME page has 51 to 100 transitions |
| ETH-A6 | PageWidth | 73.5.3 Table 73-2 (T5) | the time from the start of one DME page to the start of the next is 338.8 to 339.6 ns |
| ETH-A7 | BitPeriod | 73.5.3 (T1) | the transition position period is 3.2 ns +- 0.01 %, measured over the clock transitions of a page |
| ETH-A8 | Randomizer | 73.5.2 Figure 73-2 | the 49th bit of each page is the output of a pseudo-random generator (x^7 + x^3 + 1 or x^7 + x^6 + 1) that advances once per page |
| ETH-A9 | BasePage | 73.6 Figure 73-6, 73.6.1, 73.6.4, Annex 28A | a base page has a defined selector field (00001 for IEEE 802.3), the reserved capability bit C2 and the reserved technology bits A16 .. A22 are zero |
| ETH-A10 | Nonce | 73.6.2, 73.6.3 | the echoed nonce is zero while Ack is zero and the partner's transmitted nonce while Ack is one; a new transmitted nonce is generated for each entry to Ability Detect (when the exchange restarts) |
| ETH-A11 | Acknowledge | 73.6.8, 73.10.3 (remaining_ack_cnt) | Ack is set only after at least three consecutive consistent pages were received (ignoring Ack), and the acknowledging codeword is sent at least six times after COMPLETE ACKNOWLEDGE |
| ETH-A12 | Priority | 73.7.6 Table 73-5 | the technology the link comes up with is the highest priority technology advertised by both ends (Table 73-5), reserved bits ignored |
| ETH-A13 | Fec | 73.6.5.1, 73.6.5.2 | FEC is enabled as 73.6.5 resolves F0 .. F3: for 25G PHYs RS-FEC when either end requests it (not for KR-S / CR-S), else BASE-R when either requests it; for 10 Gb/s per lane PHYs only when both advertise F0 and one requests F1 |
| ETH-A14 | Arbitration | 73.10.4 Figure 73-11, Table 73-7 | the arbitration state diagram: ABILITY DETECT, ACKNOWLEDGE DETECT, COMPLETE ACKNOWLEDGE, NEXT PAGE WAIT, AN GOOD CHECK with break_link_timer 60 .. 75 ms, autoneg_wait_timer 25 .. 50 ms and link_fail_inhibit_timer |
| ETH-A15 | NextPage | 73.7.7.1 Figures 73-7 and 73-8, 28.2.3.4 | next pages: the toggle bit of the first next page is the inverse of D11 of the base page and toggles with every new page, a device without further information sends Null message pages (M = 1, MP = 1, NP = 0) while the partner continues |

## Link training

10GBASE-KR link training (Clause 72.6.10): frame, control channel, coefficient update protocol, lock and training diagrams (`eth::rules::TrainRule`, `eth::train`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-R1 | FrameMarker | 72.6.10.2.1 Figure 72-2 | every 548-octet training frame starts with the 32-bit marker 0xFFFF0000 (ones first) |
| ETH-R2 | DmeCoding | 72.6.10.2.2 | the control channel is differential Manchester code of 8 UI per cell: a transition at each cell boundary, a mid-cell transition for a one |
| ETH-R3 | UpdateField | 72.6.10.2.3 Table 72-4, 72.6.10.2.3.1 .. .3 | the coefficient update field: reserved cells 15:14 and 11:6 are zero, 11 is not a coefficient update, preset is not sent with initialize or increment / decrement and initialize not with increment / decrement |
| ETH-R4 | StatusField | 72.6.10.2.4 Table 72-5 | the status report field: reserved cells 14:6 are zero |
| ETH-R5 | Pattern | 72.6.10.2.6 Figure 72-3, Equation 72-1 | the training pattern is 4094 bits of PRBS11 (1 + x^9 + x^11) followed by two zeros, 512 octets |
| ETH-R6 | Handshake | 72.6.10.2.3.3, 72.6.10.2.5 Figure 72-6 | an increment / decrement / preset / initialize request continues until the partner's status shows updated, maximum or minimum, then the request returns to hold, and the status reverts to not_updated once the request is hold (response time of 2 frames: defined here) |
| ETH-R7 | RequestSequence | 72.6.10.2.3.1, 72.6.10.2.3.2, 72.6.10.2.3.3 | a new preset, initialize, increment or decrement request is sent only after the incoming status of the coefficient reverted to not_updated (preset and initialize only when all of them are not_updated) |
| ETH-R8 | FrameLock | 72.6.10.4.1 Figure 72-4 | frame_lock follows the frame lock diagram: set after 2 consecutive good markers, cleared after 5 consecutive bad ones, a bad marker while not locked slips |
| ETH-R9 | Training | 72.6.10.4.2 Figure 72-5, 72.6.10.3.2 | the training state diagram: TRAINING_FAILURE after max_wait_timer (500 ms +- 1 %) without reaching SEND_DATA, wait_timer of 100 .. 300 frames in LINK_READY |

## PAM4 link training

PAM4 link training (Clause 136.8.11, variant 162.8.11 / 163.8.11): training frame, PRBS13 patterns, control and status fields, request / status handshake, coefficient update, frame lock and PMD control diagrams with their timers (`eth::rules::Train136Rule`, `eth::train136`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-K1 | Marker | 136.8.11.1.1, Figure 136-3 | a training frame starts with the frame marker: a run of 16 PAM4 symbols "3" followed by a run of 16 symbols "0" |
| ETH-K2 | Dme | 136.8.11.1.2 a), b), c) | the control and status fields are differential Manchester coded in cells of 8 UI: a 0 / 3 transition at the start of each cell, a mid-cell transition for a one, none for a zero; only the symbols 0 and 3 are used |
| ETH-K3 | ControlField | 136.8.11.2 Table 136-9, 162.8.11 Table 162-9 | the reserved bits of the control field are transmitted as 0 and no reserved code of the initial condition, modulation and precoding, or coefficient select field is sent (162.8.11: c(-3) and presets 4 and 5 added) |
| ETH-K4 | StatusField | 136.8.11.3 Table 136-10, 162.8.11 Table 162-10 | the reserved bits of the status field are transmitted as 0 and no reserved code of the modulation and precoding status, coefficient select echo or coefficient status field is sent |
| ETH-K5 | Parity | 136.8.11.3.5 | the parity bit (status bit 7) makes the parity of the 32 bits of the control and status fields even |
| ETH-K6 | Pattern | 136.8.11.1.3 Figure 136-4, Table 136-8 | the training pattern is the 16 382 PAM4 symbols of the PRBS13 generator of the selected polynomial and seed, in PAM2, PAM4 (Gray coded, 120.5.7.1) or precoded PAM4 (135.5.7.2, precoder state 0 at the start) form |
| ETH-K7 | ZeroPad | 136.8.11.1.4 | two "0" symbols follow the training pattern |
| ETH-K8 | PatternMode | 136.8.11.1.3, 136.8.11.5, 136.8.11.6 | the modulation and precoding mode of the pattern is PAM2 in the first frame (INITIALIZE) and afterwards the mode of the status field of that frame or of the next frame (the pattern changes before local_tp_mode confirms it) |
| ETH-K9 | FrameLockBit | 136.8.11.3.3, PC5 | the receiver frame lock bit is 0 until the transmitting node's receiver has local_tf_lock (two valid markers, Figure 136-8) |
| ETH-K10 | InitialCondition | 136.8.11.4.1, 136.8.11.4 | the initial condition request process: a preset is requested with coefficient request hold, kept until the status is updated, then individual control with hold is sent and no new request starts until both statuses are not updated |
| ETH-K11 | CoefRequest | 136.8.11.4.3, 136.8.11.4 | the coefficient update request process: select and request stay unchanged until the status is not not_updated with the echo of the select, then hold until the status is not_updated before the next request of the coefficient |
| ETH-K12 | Response | 136.8.11.4.2, 136.8.11.4.4 Figure 136-9, 162.8.11 b) | the status field follows the coefficient update state diagram and UPDATE_IC / UPDATE_C: updated, at limit, equalization limit, not supported, the select echo, back to not_updated on hold |
| ETH-K13 | HandshakeTime | 136.8.11.6, PC7 | while the transmitted receiver frame lock bit is 1 a new request (a control field that differs from the preceding one) is acknowledged by a transmitted frame within less than 2 ms |
| ETH-K14 | FrameLockFsm | 136.8.11.7.5 Figure 136-8 | local_tf_lock follows the training frame lock diagram: set after 2 consecutive valid markers, cleared and SLIP after 5 consecutive invalid ones, an invalid marker while not locked slips (good_markers = 2 read as at least 2: defined here) |
| ETH-K15 | PmdState | 136.8.11.7.5 Figure 136-7, 162.8.11 g) | the PMD control state follows Figure 136-7: INITIALIZE, SEND_TF, TRAIN_LOCAL, TRAIN_REMOTE, LINK_READY, SEND_DATA, TIMEOUT, QUIET, TRAINING_FAILED with the transmit mode of each (one transition per frame: defined here) |
| ETH-K16 | MaxWait | 136.8.11.7.3, 162.8.11 e) (12 s; the tolerance of 136.8.11.7.3 applied: defined here) | max_wait_timer: 3 s +- 2 % from the entry to TRAIN_LOCAL (Clause 162 / 163: 12 s); TIMEOUT is entered from TRAIN_LOCAL and TRAIN_REMOTE when it is done and not before |
| ETH-K17 | Holdoff | 136.8.11.7.3, Figure 136-7 | holdoff_timer: 80 ms +- 2 % from the entry to TIMEOUT or QUIET before QUIET / TRAINING_FAILED are entered |
| ETH-K18 | WaitTimer | 136.8.11.7.3, Figure 136-7 | wait_timer: between 25 us and 125 us from the entry to LINK_READY before SEND_DATA is entered |
| ETH-K19 | LostLock | 136.8.11.7.1 (lost_training_lock), Figure 136-7 | lost_training_lock: with use_quiet_in_training, TRAIN_LOCAL and TRAIN_REMOTE go to QUIET when local_tf_lock has been false continuously for 20 ms and not before |
| ETH-K20 | RemoteRuns | 136.8.11.7.1 (remote_rx_ready, remote_tf_lock) | remote_tf_lock and remote_rx_ready are not set to TRUE until at least three consecutive received training frames have the bit asserted |
| ETH-K21 | LockDeadline | 162.8.11 f) ("expected", checked as a limit: defined here) | a Clause 162 / 163 receiver asserts local_tf_lock within 275 ms from the start of a compliant signal with valid training frames |
| ETH-K22 | Precoding | 136.8.11.7.5, PC9, PC10, 135.5.7.2 | entering SEND_DATA with local_tp_mode (remote_tp_mode) precoded makes the PMA transmit (receive) precoded data: the precoder enables follow the modulation and precoding of the status and request |
| ETH-K23 | Quiet | 136.8.2, 136.8.11.7.2 TRANSMIT(QUIET), 162.8.11 g) | the transmit mode follows the state: TRANSMIT(TRAINING) from SEND_TF through TIMEOUT, TRANSMIT(QUIET) in QUIET (transmitter off, no training frames), TRANSMIT(DATA) in SEND_DATA |

## PCS 200G / 400G / 800G

200GBASE-R / 400GBASE-R PCS lanes (Clause 119) and each flow of 800GBASE-R (Clause 172): marker group, PRBS9 pad, RS(544,514), interleaving (`eth::rules::Pcs119Rule`, `eth::pcs119`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-N1 | AmGroup | 119.2.4.4 Figure 119-4, Tables 119-1 and 119-2, 172.2.4.6 Tables 172-2 and 172-3 | the alignment marker group is the markers of all PCS lanes ({CM0, CM1, CM2, UP0, CM3, CM4, CM5, UP1, UM0, UM1, UM2, UP2, UM3, UM4, UM5}, octets LSB first), 10-bit interleaved in pairs with the A / B order swapped every symbol of a lane pair |
| ETH-N2 | AmPeriod | 119.2.4.4 Figures 119-5 to 119-8, 172.2.4.6 | the alignment marker group opens every 81920 (200GBASE-R) or 163840 (400GBASE-R, each flow of 800GBASE-R) 257-bit blocks, which is every 2048 or 4096 pairs of codewords, and no other pair |
| ETH-N3 | AmPad | 119.2.4.4, 119.2.4.6, 172.2.4.6 | the pad after the markers (65 or 133 bits) is a PRBS9 sequence (x^9 + x^5 + 1) and the status field tx_am_sf<2:0> (am_mapped<1027:1025>) is {degrade, 0, 0} for an RS-FEC client or {TXRD, TXLD, 0} for a PHY XS client: bit 0 is always zero, bit 1 for an RS-FEC client |
| ETH-N4 | Parity | 119.2.4.6 Equations 119-1 to 119-3, Table 119-3 | both codewords of a pair are codewords of RS(544,514) over GF(2^10) (x^10 + x^3 + 1) |
| ETH-N6 | AmAlign | 172.2.4.6 Figure 172-3 | 800GBASE-R: the alignment marker groups of the two flows are inserted at the same point relative to the stream of 66-bit blocks before block distribution: both flows open the same codeword pair with a group |
| ETH-N7 | Collection | 172.2.4.3, 172.2.5.8 | 800GBASE-R: the 66-bit blocks are distributed alternately to the two flows, the first to flow 0; collected the same way (the first block after the marker group of flow 0 followed by the first of flow 1) the descrambled, reverse transcoded blocks of the flows are one valid 64B/66B block stream |
| ETH-N5 | Distribution | 119.2.4.5, 119.2.4.7, 119.2.4.8 | the two codewords are interleaved on a 10-bit basis (the A / B order swapped every 4 or 8 symbols of a codeword) and the symbols go to the PCS lanes one at a time from the lowest to the highest lane |

## Pins

Four-state pin check shared by every monitor (`eth::rules::PinRule`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| ETH-U1 | Unknown | defined here (four-state pins: IEEE 1800 4.2) | an active interface carries only 0 and 1: an X or Z value on a monitored pin after the interface left reset is a violation (the value is never trusted or indexed) |
