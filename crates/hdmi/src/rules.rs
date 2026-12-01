// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Named, cited rules of the HDMI checkers. Section numbers are those of the HDMI Specification Version 1.4; "CEC n" is Supplement 1; "defined here" marks a
//! limit or reading that is this library's choice (docs/ref/hdmi/README.md). `docs/ref/hdmi/rules.md` is generated from these enums and gated by
//! `tests/catalogue.rs`.

use periph::rule_enum;

rule_enum! {
    /// A TMDS link rule (IDs `HDMI-C` coding, `P` periods, `G` guard bands, `I` islands, `M` DVI / HDMI mode, `B` BCH, `K` packet formats, `A` audio,
    /// `D` deep colour, `F` InfoFrame cadence, `V` video).
    pub enum Rule {
        ControlChar => ("HDMI-C1", "5.4.2, Table 5-34", "outside video and data island periods every character is one of the four control characters (or the guard band that opens a period)"),
        VideoChar => ("HDMI-C2", "5.4.4.1", "every character of a video data period is one of the 460 characters the video encoder produces"),
        VideoBalance => ("HDMI-C3", "5.4.4.1, Figure 5-7, Table 5-35", "every video character equals the output of the Figure 5-7 encoder for the decoded byte, the disparity count being zero at the start of each video data period"),
        Terc4Char => ("HDMI-C4", "5.4.3", "inside a data island (guard bands excepted) every character is a TERC4 character"),
        MinControl => ("HDMI-P1", "5.2.1.2 Table 5-3, 5.2.3.2", "a control period between two other periods is at least tS,min = 12 characters long, its preamble included"),
        Preamble => ("HDMI-P2", "5.2.1.1, Table 5-2", "a guard band is preceded by exactly 8 identical control characters whose CTL0..CTL3 are 1000 before a video data period and 1010 before a data island"),
        StrayIslandPreamble => ("HDMI-P3", "5.2.1.1", "the data island preamble code CTL0..CTL3 = 1010 is not transmitted except as the preamble of a data island"),
        ExtendedControl => ("HDMI-P4", "5.2.1.2, Table 5-4", "a control period of at least tEXTS,min = 32 characters occurs at least every tEXTS,max_delay = 50 ms (the limit is a checker parameter, spec value by default)"),
        EncEn => ("HDMI-P5", "5.2.1", "the HDCP code ENC_EN (CTL0..CTL3 = 1001) is not used (no HDCP window is modelled)"),
        VideoGuard => ("HDMI-G1", "5.2.2, 5.2.2.1 Table 5-5", "after its preamble a video data period begins with exactly the two video leading guard band characters of Table 5-5"),
        IslandLeadGuard => ("HDMI-G2", "5.2.3.1, 5.2.3.3 Table 5-6", "after its preamble a data island begins with two leading guard band characters (channels 1 and 2: 0100110011, channel 0: TERC4 0xC..0xF)"),
        IslandTrailGuard => ("HDMI-G3", "5.2.3.1, 5.2.3.3 Table 5-6", "a data island ends with two trailing guard band characters after its last packet"),
        IslandPackets => ("HDMI-I1", "5.2.3.2", "a data island contains at least one and at most 18 packets"),
        IslandWhole => ("HDMI-I2", "5.2.3.2", "a data island contains an integer number of 32-character packets"),
        PacketStart => ("HDMI-I3", "5.2.3.1 Figures 5-3 and 5-4 (reading recorded in README section 1)", "bit 3 of channel 0 is 1 on the first character of each packet and 0 on the other 31"),
        IslandPerFields => ("HDMI-I4", "5.2.3.2", "while video is transmitted at least one data island is sent during every two video fields"),
        DviNoIsland => ("HDMI-M1", "Appendix C.2", "no data island is transmitted to a DVI sink"),
        DviNoGuard => ("HDMI-M2", "Appendix C.2", "no video guard band is transmitted to a DVI sink"),
        HdmiNeedsGuard => ("HDMI-M3", "Appendix C.2", "to an HDMI sink every video data period begins with a guard band (guard-less video is only for DVI sinks or while the sink type is being determined)"),
        HeaderParity => ("HDMI-B1", "5.2.3.5, 5.3.1", "the 8 BCH parity bits of a packet header match its 24 bits"),
        SubpacketParity => ("HDMI-B2", "5.2.3.5", "the 8 BCH parity bits of each subpacket match its 56 bits"),
        NullPacket => ("HDMI-K1", "5.3.2", "all bytes of a Null packet are zero"),
        InfoFrameType => ("HDMI-K2", "5.3.5, Table 5-8", "an InfoFrame packet has one of the types 0x81..0x85 (InfoFrames not defined by CEA-861-D or HDMI are not transmitted)"),
        InfoFrameChecksum => ("HDMI-K3", "5.3.5, Table 5-15", "the byte-wide sum of the three header bytes and PB0..PB(length) of an InfoFrame is zero"),
        InfoFrameLength => ("HDMI-K4", "5.3.5, Table 5-14", "an InfoFrame header has HB2[7:5] = 0 and InfoFrame_length at most 27"),
        AviFormat => ("HDMI-K5", "8.2.1, Tables 8-1 and 8-2", "an AVI InfoFrame has version 2, length 13, reserved bits and PB14..PB27 zero"),
        AudioIfFormat => ("HDMI-K6", "8.2.2, Tables 8-7 and 8-8", "an Audio InfoFrame has version 1, length 10, CT = 0, SS = 0, SF = 0, data byte 3 = 0 and reserved bits zero"),
        VsiFormat => ("HDMI-K7", "8.2.3, Tables 8-10..8-12", "a Vendor Specific InfoFrame has version 1, IEEE registration identifier 0x000C03, HDMI_Video_Format 0..2 and HDMI_VIC 1..4 for the extended resolution format"),
        AcrFormat => ("HDMI-K8", "5.3.3, Tables 5-10 and 5-11", "an Audio Clock Regeneration packet has HB1 = HB2 = 0, SB0 = 0, reserved bits zero and four identical subpackets"),
        AudioSampleFormat => ("HDMI-K9", "5.3.4, 7.6, Table 7-7", "an Audio Sample packet has HB1[7:5] = 0, a layout 0 sample_present pattern of Table 7-7, and B / sample_flat bits only for present subpackets"),
        GcpFormat => ("HDMI-K10", "5.3.6, Tables 5-16 and 5-17", "a General Control packet has four identical subpackets, reserved bits zero and not both Set_AVMUTE and Clear_AVMUTE"),
        GamutFormat => ("HDMI-K11", "5.3.12, Table 5-30", "a Gamut Metadata packet has GBD_profile 0..3, Affected_Gamut_Seq_Num equal to Current_Gamut_Seq_Num or one more (mod 16), and Packet_Seq = 3 for profile P0"),
        MpegIfFormat => ("HDMI-K12", "5.3.5, Table 5-8 (type 85h; the body layout of CEA-861-D is defined here)", "an MPEG Source InfoFrame has version 1, length 10, the reserved bits of PB5 (bits 7:5, 3:2) and PB6..PB10 zero"),
        AcpFormat => ("HDMI-K13", "5.3.7, 9.3.3 .. 9.3.5, Tables 5-18, 5-19, 9-1", "an ACP packet has ACP_Type 0..3 and HB2 = 0; types 0 and 1 have all of PB0..PB27 zero, type 2 (DVD-Audio) PB0 = 1 and PB2..PB27 zero"),
        IsrcFormat => ("HDMI-K14", "5.3.8, 8.8, Tables 5-20 .. 5-23", "an ISRC1 packet has reserved HB1 bits 5:3 and HB2 zero and ISRC_Status 001b, 010b or 100b when ISRC_Valid is set, an ISRC2 packet has HB1 and HB2 zero"),
        IsrcSequence => ("HDMI-K15", "5.3.8, 8.8", "an ISRC1 packet with ISRC_Cont set is followed by an ISRC2 packet as the very next packet (the specification says subsequent, read here as the next packet: defined here) and an ISRC2 packet follows only an ISRC1 packet with ISRC_Cont set"),
        AiRequired => ("HDMI-M4", "8.8, 9.3", "a Source does not send ACP, ISRC1 or ISRC2 packets to a Sink whose HDMI VSDB has Supports_AI = 0"),
        AudioParity => ("HDMI-A1", "5.3.4, Table 5-13", "the PL and PR bits of an audio sample subpacket are the even parity bits of the IEC 60958 sub-frames"),
        AcrN => ("HDMI-A2", "7.2.1", "N satisfies 128 fS / 1500 Hz <= N <= 128 fS / 300 Hz"),
        AcrCts => ("HDMI-A3", "7.2.2, tolerance defined here", "CTS is 0 or within 2 of f_TMDS * N / (128 fS)"),
        AcrRate => ("HDMI-A4", "7.8.2, factor defined here", "while audio is transmitted an Audio Clock Regeneration packet is sent at least every 2 * f_TMDS * N / (128 fS) clocks"),
        ChannelStatusFs => ("HDMI-A5", "7.3, Table 7-4", "channel status bits 24..27 carry one of the Table 7-4 values and equal the sample rate indicated"),
        GcpAvmuteWindow => ("HDMI-D1", "5.3.6", "a General Control packet with Set_AVMUTE or Clear_AVMUTE is sent only between the active edge of VSYNC and 384 pixels after it"),
        GcpDepthFields => ("HDMI-D2", "6.5.3, Tables 6-1 and 6-2", "a General Control packet has a defined CD value (0, 4, 5, 6, 7), PP = 0 when CD = 0 and a defined PP value"),
        GcpPhase => ("HDMI-D3", "6.5.3, Table 6-2", "PP of a General Control packet with CD = 30, 36 or 48 bit is the packing phase of the last character of the preceding video data period (periods start at phase 0)"),
        GcpDefaultPhase => ("HDMI-D4", "6.5.3", "with Default_Phase set every video data period ends on a pixel group boundary and PP is the last phase of the group"),
        GcpCadence => ("HDMI-D5", "6.5.3 (should)", "once a General Control packet with CD != 0 was sent, one is sent at least every video field"),
        DeepColorSupported => ("HDMI-D6", "6.2.4, 6.5.3, 8.3.2", "a General Control packet announces only a colour depth the sink's EDID declares (DC_30bit, DC_36bit, DC_48bit)"),
        AviCadence => ("HDMI-F1", "8.2.1", "an AVI InfoFrame is sent at least once per two video fields"),
        AudioIfCadence => ("HDMI-F2", "8.2.2", "while audio samples are sent an Audio InfoFrame is sent at least once per two video fields"),
        VsiCadence => ("HDMI-F3", "8.2.3", "once a Vendor Specific InfoFrame has been sent it is sent at least once per two video fields"),
        PixelRepetition => ("HDMI-V1", "6.4", "the AVI pixel repetition count PR is accurate: every group of PR + 1 pixels of a video data period is identical (24 bit colour)"),
    }
}

rule_enum! {
    /// An E-EDID rule (checked on the bytes the sink serves).
    pub enum EdidRule {
        Header => ("HDMI-E1", "8.3 (EDID 1.3 structure; the header bytes are VESA E-EDID)", "the EDID starts with the fixed 8-byte header 00 FF FF FF FF FF FF 00"),
        Checksum => ("HDMI-E2", "8.3 (VESA E-EDID)", "the bytes of every 128-byte block sum to zero modulo 256"),
        Version => ("HDMI-E3", "8.3", "the base block is an EDID 1.3 (or 1.4) structure: version 1, revision 3 or 4"),
        CeaVersion => ("HDMI-E4", "8.3.1", "the first extension is a CEA Extension (tag 0x02) of version 3, never version 1 or 2"),
        VsdbPresent => ("HDMI-E5", "8.3.2, 8.3.5", "the first CEA Extension of an HDMI sink contains an HDMI Vendor-Specific Data Block (tag 3, IEEE 0x000C03)"),
        VsdbLength => ("HDMI-E6", "8.3.2, Table 8-15", "the HDMI VSDB length N is 5..31 and covers every field its flags announce (latency, HDMI_VIC, 3D)"),
        MaxTmdsClock => ("HDMI-E7", "8.3.2", "Max_TMDS_Clock is non-zero when any Deep Color bit or DVI_Dual is set"),
        DeepColor36 => ("HDMI-E8", "6.2.4", "a sink that supports any Deep Color mode supports 36 bit: DC_30bit or DC_48bit imply DC_36bit"),
        LatencyFlags => ("HDMI-E9", "8.3.2", "I_Latency_Fields_Present implies Latency_Fields_Present, and a latency value is 0, 1..251 or 255"),
        YcbcrFlags => ("HDMI-E10", "8.3.6", "CEA Extension byte 3 bits 4 and 5 (YCbCr 4:4:4 and 4:2:2) are both set or both clear"),
    }
}

rule_enum! {
    /// A DDC / E-DDC / HPD rule (the I2C timing itself is checked by `periph::i2c::Checker` in Standard mode).
    pub enum DdcRule {
        SegmentSequence => ("HDMI-S1", "8.4.2, 8.4.3", "an E-DDC segment pointer write (address 0x60) is followed by a repeated START to the EDID address 0xA0: a STOP resets the pointer"),
        SegmentRange => ("HDMI-S2", "8.4.3", "the segment pointer value is at most 127 (32 Kbytes of E-EDID in 256-byte segments)"),
        HpdPower => ("HDMI-H1", "8.5", "the sink asserts Hot Plug Detect only while the +5 V power from the source is present"),
        HpdPulse => ("HDMI-H2", "8.5", "a Hot Plug Detect low pulse that signals a changed E-EDID lasts at least 100 ms (checker parameter, spec value by default)"),
        HpdEdid => ("HDMI-H3", "8.4.4, 8.5", "while Hot Plug Detect is high the E-EDID is readable: the sink acknowledges address 0xA0"),
    }
}

rule_enum! {
    /// A CEC rule (Supplement 1).
    pub enum CecRule {
        StartLow => ("CEC-T1", "CEC 5.2.1, CEC Figure 3", "the low time of the start bit is 3.5 .. 3.9 ms"),
        StartPeriod => ("CEC-T2", "CEC 5.2.1, CEC Figure 3", "the start bit lasts 4.3 .. 4.7 ms from its falling edge to the next falling edge"),
        BitPeriod => ("CEC-T3", "CEC 5.2.2, CEC Figure 4", "a data bit lasts 2.05 .. 2.75 ms between falling edges"),
        OneLow => ("CEC-T4", "CEC 5.2.2, CEC Figure 4", "a logical 1 is pulled low for 0.4 .. 0.8 ms"),
        ZeroLow => ("CEC-T5", "CEC 5.2.2, CEC Figure 4", "a logical 0 is pulled low for 1.3 .. 1.7 ms"),
        AckLow => ("CEC-T6", "CEC 5.2.2, CEC Figure 5", "an acknowledge (a follower asserted 0) holds the line low for 1.3 .. 1.7 ms from the bit start"),
        ErrorPulse => ("CEC-T7", "CEC 7.4", "an error notification is a low period of 1.4 .. 1.6 nominal data bit periods"),
        SignalFree => ("CEC-S1", "CEC 9.1, CEC Table 4", "a start bit follows the start of the previous frame's final bit by at least 7 nominal bit periods (same initiator sending again), 5 (new initiator) or 3 (previous attempt unsuccessful)"),
        MaxBlocks => ("CEC-F1", "CEC 6, CEC Table 3", "a message has at most 16 blocks"),
        EomLast => ("CEC-F2", "CEC 6.1.1", "no block follows a block with EOM = 1"),
        EomMissing => ("CEC-F3", "CEC 6.1.1", "a frame does not end after a block with EOM = 0"),
        OperandCount => ("CEC-F4", "CEC 7.3, CEC Tables 8-26", "a message carries at least the operand blocks its opcode requires"),
        ReservedAddress => ("CEC-F5", "CEC 10.2.1, CEC Table 5", "the reserved logical addresses 12 and 13 are neither initiator nor destination"),
        Retransmit => ("CEC-F6", "CEC 7.1", "a frame is retransmitted at most 5 times"),
    }
}
