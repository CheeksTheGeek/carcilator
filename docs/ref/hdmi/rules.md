<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI rule catalogue

Generated from the `Rule` enums by `tests/catalogue.rs` (`HDMI_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable. `Source` is a section of the HDMI Specification Version 1.4 ("CEC n": Supplement 1) or `defined here` (see README.md for the reasoning behind each such choice).

## TMDS link

Link checker (`hdmi::rules::Rule`, `hdmi::checker`): coding C, periods P, guard bands G, islands I, DVI / HDMI mode M, BCH B, packet formats K, audio A, deep colour D, InfoFrame cadence F, video V.

| ID | Name | Source | Rule |
|----|------|--------|------|
| HDMI-C1 | ControlChar | 5.4.2, Table 5-34 | outside video and data island periods every character is one of the four control characters (or the guard band that opens a period) |
| HDMI-C2 | VideoChar | 5.4.4.1 | every character of a video data period is one of the 460 characters the video encoder produces |
| HDMI-C3 | VideoBalance | 5.4.4.1, Figure 5-7, Table 5-35 | every video character equals the output of the Figure 5-7 encoder for the decoded byte, the disparity count being zero at the start of each video data period |
| HDMI-C4 | Terc4Char | 5.4.3 | inside a data island (guard bands excepted) every character is a TERC4 character |
| HDMI-P1 | MinControl | 5.2.1.2 Table 5-3, 5.2.3.2 | a control period between two other periods is at least tS,min = 12 characters long, its preamble included |
| HDMI-P2 | Preamble | 5.2.1.1, Table 5-2 | a guard band is preceded by exactly 8 identical control characters whose CTL0..CTL3 are 1000 before a video data period and 1010 before a data island |
| HDMI-P3 | StrayIslandPreamble | 5.2.1.1 | the data island preamble code CTL0..CTL3 = 1010 is not transmitted except as the preamble of a data island |
| HDMI-P4 | ExtendedControl | 5.2.1.2, Table 5-4 | a control period of at least tEXTS,min = 32 characters occurs at least every tEXTS,max_delay = 50 ms (the limit is a checker parameter, spec value by default) |
| HDMI-P5 | EncEn | 5.2.1 | the HDCP code ENC_EN (CTL0..CTL3 = 1001) is not used (no HDCP window is modelled) |
| HDMI-G1 | VideoGuard | 5.2.2, 5.2.2.1 Table 5-5 | after its preamble a video data period begins with exactly the two video leading guard band characters of Table 5-5 |
| HDMI-G2 | IslandLeadGuard | 5.2.3.1, 5.2.3.3 Table 5-6 | after its preamble a data island begins with two leading guard band characters (channels 1 and 2: 0100110011, channel 0: TERC4 0xC..0xF) |
| HDMI-G3 | IslandTrailGuard | 5.2.3.1, 5.2.3.3 Table 5-6 | a data island ends with two trailing guard band characters after its last packet |
| HDMI-I1 | IslandPackets | 5.2.3.2 | a data island contains at least one and at most 18 packets |
| HDMI-I2 | IslandWhole | 5.2.3.2 | a data island contains an integer number of 32-character packets |
| HDMI-I3 | PacketStart | 5.2.3.1 Figures 5-3 and 5-4 (reading recorded in README section 1) | bit 3 of channel 0 is 1 on the first character of each packet and 0 on the other 31 |
| HDMI-I4 | IslandPerFields | 5.2.3.2 | while video is transmitted at least one data island is sent during every two video fields |
| HDMI-M1 | DviNoIsland | Appendix C.2 | no data island is transmitted to a DVI sink |
| HDMI-M2 | DviNoGuard | Appendix C.2 | no video guard band is transmitted to a DVI sink |
| HDMI-M3 | HdmiNeedsGuard | Appendix C.2 | to an HDMI sink every video data period begins with a guard band (guard-less video is only for DVI sinks or while the sink type is being determined) |
| HDMI-B1 | HeaderParity | 5.2.3.5, 5.3.1 | the 8 BCH parity bits of a packet header match its 24 bits |
| HDMI-B2 | SubpacketParity | 5.2.3.5 | the 8 BCH parity bits of each subpacket match its 56 bits |
| HDMI-K1 | NullPacket | 5.3.2 | all bytes of a Null packet are zero |
| HDMI-K2 | InfoFrameType | 5.3.5, Table 5-8 | an InfoFrame packet has one of the types 0x81..0x85 (InfoFrames not defined by CEA-861-D or HDMI are not transmitted) |
| HDMI-K3 | InfoFrameChecksum | 5.3.5, Table 5-15 | the byte-wide sum of the three header bytes and PB0..PB(length) of an InfoFrame is zero |
| HDMI-K4 | InfoFrameLength | 5.3.5, Table 5-14 | an InfoFrame header has HB2[7:5] = 0 and InfoFrame_length at most 27 |
| HDMI-K5 | AviFormat | 8.2.1, Tables 8-1 and 8-2 | an AVI InfoFrame has version 2, length 13, reserved bits and PB14..PB27 zero |
| HDMI-K6 | AudioIfFormat | 8.2.2, Tables 8-7 and 8-8 | an Audio InfoFrame has version 1, length 10, CT = 0, SS = 0, SF = 0, data byte 3 = 0 and reserved bits zero |
| HDMI-K7 | VsiFormat | 8.2.3, Tables 8-10..8-12 | a Vendor Specific InfoFrame has version 1, IEEE registration identifier 0x000C03, HDMI_Video_Format 0..2 and HDMI_VIC 1..4 for the extended resolution format |
| HDMI-K8 | AcrFormat | 5.3.3, Tables 5-10 and 5-11 | an Audio Clock Regeneration packet has HB1 = HB2 = 0, SB0 = 0, reserved bits zero and four identical subpackets |
| HDMI-K9 | AudioSampleFormat | 5.3.4, 7.6, Table 7-7 | an Audio Sample packet has HB1[7:5] = 0, a layout 0 sample_present pattern of Table 7-7, and B / sample_flat bits only for present subpackets |
| HDMI-K10 | GcpFormat | 5.3.6, Tables 5-16 and 5-17 | a General Control packet has four identical subpackets, reserved bits zero and not both Set_AVMUTE and Clear_AVMUTE |
| HDMI-K11 | GamutFormat | 5.3.12, Table 5-30 | a Gamut Metadata packet has GBD_profile 0..3, Affected_Gamut_Seq_Num equal to Current_Gamut_Seq_Num or one more (mod 16), and Packet_Seq = 3 for profile P0 |
| HDMI-K12 | MpegIfFormat | 5.3.5, Table 5-8 (type 85h; the body layout of CEA-861-D is defined here) | an MPEG Source InfoFrame has version 1, length 10, the reserved bits of PB5 (bits 7:5, 3:2) and PB6..PB10 zero |
| HDMI-K13 | AcpFormat | 5.3.7, 9.3.3 .. 9.3.5, Tables 5-18, 5-19, 9-1 | an ACP packet has ACP_Type 0..3 and HB2 = 0; types 0 and 1 have all of PB0..PB27 zero, type 2 (DVD-Audio) PB0 = 1 and PB2..PB27 zero |
| HDMI-K14 | IsrcFormat | 5.3.8, 8.8, Tables 5-20 .. 5-23 | an ISRC1 packet has reserved HB1 bits 5:3 and HB2 zero and ISRC_Status 001b, 010b or 100b when ISRC_Valid is set, an ISRC2 packet has HB1 and HB2 zero |
| HDMI-K15 | IsrcSequence | 5.3.8, 8.8 | an ISRC1 packet with ISRC_Cont set is followed by an ISRC2 packet as the very next packet (the specification says subsequent, read here as the next packet: defined here) and an ISRC2 packet follows only an ISRC1 packet with ISRC_Cont set |
| HDMI-M4 | AiRequired | 8.8, 9.3 | a Source does not send ACP, ISRC1 or ISRC2 packets to a Sink whose HDMI VSDB has Supports_AI = 0 |
| HDMI-A1 | AudioParity | 5.3.4, Table 5-13 | the PL and PR bits of an audio sample subpacket are the even parity bits of the IEC 60958 sub-frames |
| HDMI-A2 | AcrN | 7.2.1 | N satisfies 128 fS / 1500 Hz <= N <= 128 fS / 300 Hz |
| HDMI-A3 | AcrCts | 7.2.2, tolerance defined here | CTS is 0 or within 2 of f_TMDS * N / (128 fS) |
| HDMI-A4 | AcrRate | 7.8.2, factor defined here | while audio is transmitted an Audio Clock Regeneration packet is sent at least every 2 * f_TMDS * N / (128 fS) clocks |
| HDMI-A5 | ChannelStatusFs | 7.3, Table 7-4 | channel status bits 24..27 carry one of the Table 7-4 values and equal the sample rate indicated |
| HDMI-D1 | GcpAvmuteWindow | 5.3.6 | a General Control packet with Set_AVMUTE or Clear_AVMUTE is sent only between the active edge of VSYNC and 384 pixels after it |
| HDMI-D2 | GcpDepthFields | 6.5.3, Tables 6-1 and 6-2 | a General Control packet has a defined CD value (0, 4, 5, 6, 7), PP = 0 when CD = 0 and a defined PP value |
| HDMI-D3 | GcpPhase | 6.5.3, Table 6-2 | PP of a General Control packet with CD = 30, 36 or 48 bit is the packing phase of the last character of the preceding video data period (periods start at phase 0) |
| HDMI-D4 | GcpDefaultPhase | 6.5.3 | with Default_Phase set every video data period ends on a pixel group boundary and PP is the last phase of the group |
| HDMI-D5 | GcpCadence | 6.5.3 (should) | once a General Control packet with CD != 0 was sent, one is sent at least every video field |
| HDMI-D6 | DeepColorSupported | 6.2.4, 6.5.3, 8.3.2 | a General Control packet announces only a colour depth the sink's EDID declares (DC_30bit, DC_36bit, DC_48bit) |
| HDMI-F1 | AviCadence | 8.2.1 | an AVI InfoFrame is sent at least once per two video fields |
| HDMI-F2 | AudioIfCadence | 8.2.2 | while audio samples are sent an Audio InfoFrame is sent at least once per two video fields |
| HDMI-F3 | VsiCadence | 8.2.3 | once a Vendor Specific InfoFrame has been sent it is sent at least once per two video fields |
| HDMI-V1 | PixelRepetition | 6.4 | the AVI pixel repetition count PR is accurate: every group of PR + 1 pixels of a video data period is identical (24 bit colour) |

## E-EDID

E-EDID checker (`hdmi::rules::EdidRule`, `hdmi::edid::check`). The base block header and checksum are VESA E-EDID, named by HDMI 8.3 but not specified in it.

| ID | Name | Source | Rule |
|----|------|--------|------|
| HDMI-E1 | Header | 8.3 (EDID 1.3 structure; the header bytes are VESA E-EDID) | the EDID starts with the fixed 8-byte header 00 FF FF FF FF FF FF 00 |
| HDMI-E2 | Checksum | 8.3 (VESA E-EDID) | the bytes of every 128-byte block sum to zero modulo 256 |
| HDMI-E3 | Version | 8.3 | the base block is an EDID 1.3 (or 1.4) structure: version 1, revision 3 or 4 |
| HDMI-E4 | CeaVersion | 8.3.1 | the first extension is a CEA Extension (tag 0x02) of version 3, never version 1 or 2 |
| HDMI-E5 | VsdbPresent | 8.3.2, 8.3.5 | the first CEA Extension of an HDMI sink contains an HDMI Vendor-Specific Data Block (tag 3, IEEE 0x000C03) |
| HDMI-E6 | VsdbLength | 8.3.2, Table 8-15 | the HDMI VSDB length N is 5..31 and covers every field its flags announce (latency, HDMI_VIC, 3D) |
| HDMI-E7 | MaxTmdsClock | 8.3.2 | Max_TMDS_Clock is non-zero when any Deep Color bit or DVI_Dual is set |
| HDMI-E8 | DeepColor36 | 6.2.4 | a sink that supports any Deep Color mode supports 36 bit: DC_30bit or DC_48bit imply DC_36bit |
| HDMI-E9 | LatencyFlags | 8.3.2 | I_Latency_Fields_Present implies Latency_Fields_Present, and a latency value is 0, 1..251 or 255 |
| HDMI-E10 | YcbcrFlags | 8.3.6 | CEA Extension byte 3 bits 4 and 5 (YCbCr 4:4:4 and 4:2:2) are both set or both clear |

## DDC and HPD

E-DDC and Hot Plug Detect checker (`hdmi::rules::DdcRule`, `hdmi::ddc::DdcChecker`). The I2C timing is `periph::i2c::Checker` in Standard mode (rules I2C-*).

| ID | Name | Source | Rule |
|----|------|--------|------|
| HDMI-S1 | SegmentSequence | 8.4.2, 8.4.3 | an E-DDC segment pointer write (address 0x60) is followed by a repeated START to the EDID address 0xA0: a STOP resets the pointer |
| HDMI-S2 | SegmentRange | 8.4.3 | the segment pointer value is at most 127 (32 Kbytes of E-EDID in 256-byte segments) |
| HDMI-H1 | HpdPower | 8.5 | the sink asserts Hot Plug Detect only while the +5 V power from the source is present |
| HDMI-H2 | HpdPulse | 8.5 | a Hot Plug Detect low pulse that signals a changed E-EDID lasts at least 100 ms (checker parameter, spec value by default) |
| HDMI-H3 | HpdEdid | 8.4.4, 8.5 | while Hot Plug Detect is high the E-EDID is readable: the sink acknowledges address 0xA0 |

## CEC

CEC line checker (`hdmi::rules::CecRule`, `hdmi::cec::CecChecker`), Supplement 1.

| ID | Name | Source | Rule |
|----|------|--------|------|
| CEC-T1 | StartLow | CEC 5.2.1, CEC Figure 3 | the low time of the start bit is 3.5 .. 3.9 ms |
| CEC-T2 | StartPeriod | CEC 5.2.1, CEC Figure 3 | the start bit lasts 4.3 .. 4.7 ms from its falling edge to the next falling edge |
| CEC-T3 | BitPeriod | CEC 5.2.2, CEC Figure 4 | a data bit lasts 2.05 .. 2.75 ms between falling edges |
| CEC-T4 | OneLow | CEC 5.2.2, CEC Figure 4 | a logical 1 is pulled low for 0.4 .. 0.8 ms |
| CEC-T5 | ZeroLow | CEC 5.2.2, CEC Figure 4 | a logical 0 is pulled low for 1.3 .. 1.7 ms |
| CEC-T6 | AckLow | CEC 5.2.2, CEC Figure 5 | an acknowledge (a follower asserted 0) holds the line low for 1.3 .. 1.7 ms from the bit start |
| CEC-T7 | ErrorPulse | CEC 7.4 | an error notification is a low period of 1.4 .. 1.6 nominal data bit periods |
| CEC-S1 | SignalFree | CEC 9.1, CEC Table 4 | a start bit follows the start of the previous frame's final bit by at least 7 nominal bit periods (same initiator sending again), 5 (new initiator) or 3 (previous attempt unsuccessful) |
| CEC-F1 | MaxBlocks | CEC 6, CEC Table 3 | a message has at most 16 blocks |
| CEC-F2 | EomLast | CEC 6.1.1 | no block follows a block with EOM = 1 |
| CEC-F3 | EomMissing | CEC 6.1.1 | a frame does not end after a block with EOM = 0 |
| CEC-F4 | OperandCount | CEC 7.3, CEC Tables 8-26 | a message carries at least the operand blocks its opcode requires |
| CEC-F5 | ReservedAddress | CEC 10.2.1, CEC Table 5 | the reserved logical addresses 12 and 13 are neither initiator nor destination |
| CEC-F6 | Retransmit | CEC 7.1 | a frame is retransmitted at most 5 times |
