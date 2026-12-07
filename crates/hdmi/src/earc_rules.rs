// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rules of the HDMI 2.1 eARC (section 9.5): the Common Mode Data Channel (`HDMI21-A1` .. `A37`, [`EarcRule`]) and the Differential Mode Audio Channel (`A38` .. `A50`,
//! [`DmacRule`]). All are new in 2.1 (H20 has no eARC). Timing limits are those of Tables 9-30 to 9-32, 9-38 and 9-40; "defined here" marks a reading the text leaves open.

use periph::rule_enum;

rule_enum! {
    /// eARC Common Mode Data Channel, discovery, heartbeat, transactions, registers and the Capabilities Data Structure.
    pub enum EarcRule {
        CommaOn => ("HDMI21-A1", "9.5.3.2.6 Table 9-31 (TeARC_RX_CONN_COMMA_ON)", "a COMMA ON interval sent by the eARC RX lasts 9 .. 11 ms"),
        CommaOff => ("HDMI21-A2", "9.5.3.2.6 Table 9-31 (TeARC_RX_CONN_COMMA_OFF)", "a COMMA OFF interval of the eARC RX lasts 9 .. 11 ms"),
        CommaCount => ("HDMI21-A3", "9.5.3.2.6 Table 9-31 (NeARC_RX_CONN_COMMA_COUNT)", "an eARC RX that gets no heartbeat sends 9 .. 11 COMMA ON / OFF intervals in one discovery attempt (fewer only when the heartbeat came first)"),
        CommaPattern => ("HDMI21-A4", "9.5.3.2.6 Figures 9-24, 9-25", "a COMMA ON interval is the biphase-mark coding of the alternating bits 1 0 1 0 ..."),
        RxConnStart => ("HDMI21-A5", "9.5.3.2 Table 9-31 (TeARC_RX_CONN_START)", "the eARC RX starts its first COMMA ON at most 200 ms after HPD goes high"),
        HbWindow => ("HDMI21-A7", "9.5.3.2.3 Table 9-31 (TeARC_TX_CONN_EARC_VALID)", "the eARC TX answers a COMMA with its first heartbeat 1 .. 7 ms after the start of the COMMA OFF interval"),
        TxCommaCount => ("HDMI21-A8", "9.5.3.2 Table 9-31 (NeARC_TX_CONN_COMMA_COUNT)", "the eARC TX starts its heartbeat only after at least 3 consecutive valid COMMA ON periods separated by valid COMMA OFF periods"),
        HpdLow => ("HDMI21-A9", "9.5.3.2", "the eARC TX keeps physical HPD low for at least 100 ms"),
        RxDisconn => ("HDMI21-A10", "9.5.3.2 Table 9-31 (TeARC_RX_DISCONN)", "50 ms after HPD goes low the eARC RX has returned to idle: it neither drives the line nor sends COMMA"),
        TxDisconn => ("HDMI21-A11", "9.5.3.2 Table 9-31 (TeARC_TX_DISCONN)", "50 ms after HPD goes low the eARC TX has returned to idle: it no longer drives the line"),
        Heartbeat => ("HDMI21-A12", "9.5.3.4 Table 9-31 (TeARC_HEARTBEAT)", "in the eARC state the eARC TX starts a heartbeat sequence at least every 55 ms (the 45 ms minimum is a recommendation)"),
        LostHeartbeat => ("HDMI21-A13", "9.5.3.4, 9.5.3.2.2 Table 9-31 (TeARC_LOST_HEARTBEAT)", "an eARC RX that gets no heartbeat starts a new COMMA sequence 120 .. 130 ms after the last one"),
        CmBitTime => ("HDMI21-A14", "9.5.3.1 Table 9-30 (TeARC_BIT_CM)", "a Common Mode Data Channel bit time (a logical 0 between two level changes) is 0.95 .. 1.05 us"),
        CmToggle => ("HDMI21-A15", "9.5.3.1 Table 9-30 (TeARC_TGL_CM)", "the level of a logical 1 toggles 0.475 .. 0.525 us after the start of its bit interval"),
        PktFraming => ("HDMI21-A16", "9.5.3.3.1 Figure 9-26", "a packet is 26 biphase-mark bits: preamble 111111, sync 0000, C/D, Rsvd = 0, 8 payload bits, 5 ECC bits and a parity bit"),
        PktEcc => ("HDMI21-A17", "9.5.3.3.1 Figure 9-27", "the 5 ECC bits are the BCH(15,10) code G(x) = x5 + x4 + x2 + 1 of C/D, Rsvd and the payload"),
        PktParity => ("HDMI21-A18", "9.5.3.3.1", "PARITY is the parity (0 for an even number of ones) of C/D, Rsvd, payload and ECC"),
        CmdOpcode => ("HDMI21-A19", "9.5.3.3.2 Table 9-33", "a command packet (C/D = 1) has one of the op codes 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40"),
        CmdIssuer => ("HDMI21-A20", "9.5.3.3.2 Table 9-33", "<eARC_READ>, <eARC_WRITE>, <CONT>, <STOP> and <RETRY> are issued by the eARC TX (Master), <ACK> and <NACK> by the eARC RX (Slave)"),
        Sequence => ("HDMI21-A21", "9.5.3.3.4 Table 9-36, Figures 9-30 .. 9-33", "packets follow the read and write transaction sequences of Table 9-36 (command, device ID, offset, data, CONT / STOP / RETRY, each answered by ACK, NACK or data)"),
        NackUnsupported => ("HDMI21-A22", "9.5.3.3.4, Table 9-35", "an eARC Slave answers a <Device ID> other than 0x74 and 0xA0 with <NACK>"),
        Turnover => ("HDMI21-A23", "9.5.3.3.1 Table 9-32 (TeARC_CM_TURNOVER)", "the Slave starts its response at least 7 us after the parity bit of the Master packet"),
        Response => ("HDMI21-A24", "9.5.3.3.1 Table 9-32 (TeARC_CM_RESPONSE)", "the Slave starts a required response at most 27 us after the parity bit"),
        DriveStop => ("HDMI21-A25", "9.5.3.3.1 Table 9-32 (TeARC_CM_DRIVE_STOP)", "the Sender stops driving the line at most 2 us after the parity bit (the 1 us is read as typical)"),
        MasterQuiet => ("HDMI21-A26", "9.5.3.3.1", "the Master sends no packet during the Slave response window or while the Slave responds"),
        StatReserved => ("HDMI21-A27", "9.5.3.4 Table 9-37", "the reserved bits of EARC_RX_STAT (7:5, 2:1) and EARC_TX_STAT (6:5, 2:1) are 0"),
        EarcValid => ("HDMI21-A28", "9.5.3.4 (EARC_VALID)", "every eARC Write to EARC_TX_STAT in [TX DISC2] and [TX eARC] sets EARC_VALID"),
        EarcHpdLow => ("HDMI21-A29", "9.5.3.4 Table 9-38 (TEARC_HPD_LOW_MIN)", "after the eARC RX clears EARC_HPD it does not set it again for 100 ms"),
        HdmiHpdLow => ("HDMI21-A30", "9.5.3.4 Table 9-38 (THDMI_HPD_LOW_MIN)", "after the eARC TX clears HDMI_HPD it does not set it again for 100 ms + TeARC_HEARTBEAT,MAX (155 ms), measured between the ends of the two eARC Writes"),
        ConfCopy => ("HDMI21-A31", "9.5.3.4 (CAP_CHNG_CONF, STAT_CHNG_CONF)", "the eARC TX copies CAP_CHNG and STAT_CHNG to CAP_CHNG_CONF and STAT_CHNG_CONF within 200 ms of the change"),
        StatUpdate => ("HDMI21-A32", "9.5.3.4 Table 9-38 (TEARC_CAP_CHNG_UPD, TEARC_STAT_CHNG_UPD)", "the eARC RX sets CAP_CHNG (STAT_CHNG) within 100 ms of updating the Capabilities Data Structure (ERX_LATENCY)"),
        CdsRead => ("HDMI21-A33", "9.5.3.4 Table 9-38 (TEARC_CDS_RD_MAX), 9.5.3.6", "an eARC TX that sends more than Basic Audio starts reading the Capabilities Data Structure within 2 s after changing CAP_CHNG_CONF from 1 to 0"),
        LatencyReq => ("HDMI21-A34", "9.5.3.5 Table 9-39", "ERX_LATENCY_REQ is written with 0 .. 250, 254 or 255 (251 .. 253 are reserved)"),
        CdsStructure => ("HDMI21-A35", "9.5.3.6 Table 9-41", "the Capabilities Data Structure starts with version 0x01, has at most 256 bytes and ends with an End Marker (0) when the last block does not end at offset 255"),
        CdsBlocks => ("HDMI21-A36", "9.5.3.6 Tables 9-42, 9-43", "a Capabilities Block has reserved bits 7:5 clear, a BLOCK_ID of 1 .. 3 used once and a PAYLOAD_LENGTH of at least 1 that fits the structure"),
        CdsLayout => ("HDMI21-A37", "9.5.3.6 Table 9-44", "the Audio Stream Layout block has PAYLOAD_LENGTH 1, reserved bits clear, ONE_BIT_AUDIO_LAYOUT 0 .. 1 and MULTI_CH_LPCM_LAYOUT 0 .. 2"),
    }
}

rule_enum! {
    /// eARC Differential Mode Audio Channel.
    pub enum DmacRule {
        DmRate => ("HDMI21-A38", "9.5.2.1 Table 9-21 (ReARC_BIT_AUDIO); outward rounding defined here", "a falling-edge-modulated cell lasts between 1/98.304 MHz and 1/4.096 MHz (10172 .. 244141 ps, rounded outward)"),
        DmAccuracy => ("HDMI21-A39", "9.5.2.1 Table 9-21 (VarianceeARC_TX_BitRate); averaging over a sub-frame defined here", "the bit rate of the eARC TX stays within 1000 ppm of the nominal rate, measured over each sub-frame (64 cells)"),
        DmDuty => ("HDMI21-A40", "9.5.2.1 Table 9-21 (DeARC_DM1); Figure 9-13 geometry defined here", "the falling edge of a cell lies 35 .. 65 % of the cell after its rising edge (0.4 for a 0 cell, 0.6 for a 1 cell nominally)"),
        DmBmc => ("HDMI21-A41", "9.5.2.1 Figure 9-11", "in time slots 4 to 31 the biphase-mark code changes level at every bit boundary"),
        DmParity => ("HDMI21-A42", "9.5.2.1 (IEC 60958-1 parity bit); defined here", "the parity bit (slot 31) makes the number of ones in slots 4 to 31 even"),
        DmPreamble => ("HDMI21-A43", "9.5.2.1, 9.5.2.2 (IEC 60958-1 preambles B, M, W; codes defined here)", "sub-frames start with the preambles B (block start), W and M in the order B W M W M W ... with 192 frames per block"),
        CsCombo => ("HDMI21-A44", "9.5.2.2 Table 9-23", "channel status bits 0, 1, 3, 4, 5 of sub-frame 1 are one of the combinations of Table 9-23"),
        CsLayout => ("HDMI21-A45", "9.5.2.2 Tables 9-24 .. 9-27", "channel status bits 44 .. 47 (and 32 .. 35 for One Bit Audio) carry a layout code defined for the audio type signalled in bits 0, 1, 3, 4, 5"),
        MuteLead => ("HDMI21-A46", "9.5.2.5 Table 9-28", "the MUTE channel status bit is set for at least two IEC 60958-1 blocks before the audio format (any other channel status change) changes"),
        FormatGap => ("HDMI21-A47", "9.5.2.5 Table 9-31 (TeARC_TX_FORMAT_CHG)", "the eARC TX holds the differential signal for at least 100 ms before it starts a new audio format"),
        EccSyndrome => ("HDMI21-A48", "9.5.2.4 Figure 9-19", "IEC 61937 audio carries the BCH(32,24) syndrome p0..p7 of each 24-bit word in bits 16..23 of the 27-bit payload, even bits of the two sub-frames interleaved"),
        UbitCrc => ("HDMI21-A49", "9.5.2.3 Figure 9-18", "the CRC of an ACP / ISRC1 / ISRC2 U-bit message is the CRC-8 G(x) = 1 + x2 + x3 + x4 + x8 (all ones initial) of CH7 .. PB27.0"),
        UbitFraming => ("HDMI21-A50", "9.5.2.3 Table 9-29", "a U-bit message has the IU 1 constant, Count = 45, start bits 1 and the Common Header CH = 0"),
    }
}
