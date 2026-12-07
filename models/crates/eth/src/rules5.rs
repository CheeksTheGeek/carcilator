// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rule enums of Energy-Efficient Ethernet (LPI), MAC merge and the peer delay mechanism (re-exported from `rules`). Section numbers are those of IEEE Std 802.3-2022 (with
//! Cor 1-2024) unless a standard is named.

use periph::rule_enum;

rule_enum! {
    /// An EEE LPI rule (IDs `ETH-E`), Clause 49 (10GBASE-R PCS) with the parameters of Clause 78: E1 .. E5 judge a transmitting PCS from its LPI transmit state (Figure 49-12) and
    /// the blocks it sends, E6 .. E7 a receiving one (Figure 49-13).
    pub enum EeeRule {
        SleepTime => ("ETH-E1", "49.2.13.3.1 Figure 49-12, Table 49-2 (TSL)", "the PCS leaves TX_SLEEP for TX_QUIET 4.9 to 5.1 us after entering TX_SLEEP while LPI is requested (a request that ends earlier returns to TX_ACTIVE)"),
        QuietTime => ("ETH-E2", "49.2.13.3.1 Figure 49-12, Table 49-2 (TQL)", "the PCS leaves TX_QUIET for TX_ALERT after 1.7 to 1.8 ms when LPI is still requested (refresh) and at the latest after 1.8 ms when the request ended earlier"),
        AlertTime => ("ETH-E3", "49.2.13.3.1 Figure 49-12, Table 49-2 (T1U)", "the PCS stays in TX_ALERT for 1.1 to 1.3 us"),
        WakeTime => ("ETH-E4", "49.2.13.3.1 Figure 49-12, Table 49-2 (TWL)", "the PCS stays in TX_WAKE for 10.9 to 11.1 us, with tx_mode DATA"),
        TxSequence => ("ETH-E5", "49.2.13.3.1 Figure 49-12", "the LPI transmit states follow the diagram: TX_SLEEP only from TX_ACTIVE (or TX_WAKE) with LPI requested, TX_QUIET only from TX_SLEEP, TX_ALERT only from TX_QUIET, TX_WAKE only from TX_ALERT, and tx_mode is DATA, QUIET, ALERT in the states TX_ACTIVE / SLEEP / WAKE, TX_QUIET, TX_ALERT"),
        LpiCoding => ("ETH-E6", "49.2.4.4 Table 49-1, 49.2.13.3 (T_TYPE = LI), 78.1.3.3.1", "while LPI is requested the PCS sends LPI blocks (block type 0x1E, all eight control codes 0x06) in TX_SLEEP and TX_WAKE and no LPI block is sent otherwise"),
        RxLpi => ("ETH-E7", "49.2.13.3.1 Figure 49-13, Table 49-3", "rx_lpi_active, rx_mode and block_lock of a receiving PCS follow the LPI receive diagram: RX_SLEEP on LPI blocks, RX_QUIET when the signal goes away, RX_WAKE on energy, a wake time fault after TWR (11.5 us) and a link failure after TQR (2 to 3 ms) or TWTF (10 ms)"),
    }
}

rule_enum! {
    /// A MAC merge rule (IDs `ETH-V`), Clause 99, on the mPackets of one link.
    pub enum MergeRule {
        Smd => ("ETH-V1", "99.3.2, 99.3.3 Table 99-1, 99.3.4", "an mPacket has 7 preamble octets (6 with an SMD-C) of 0x55 then an SMD of Table 99-1 (SMD-E 0xD5, SMD-S0..S3 0xE6 0x4C 0x7F 0xB3, SMD-C0..C3 0x61 0x52 0x9E 0x2A, SMD-V 0x07, SMD-R 0x19); the frame count of SMD-S rolls modulo 4 per preemptable frame and the SMD-C of a frame carries its frame count"),
        FragCount => ("ETH-V2", "99.3.4 Table 99-2", "the frag_count octet of the continuation mPackets of a frame is 0xE6, 0x4C, 0x7F, 0xB3 for the counts 0, 1, 2, 3 in order, starting with 0 at the first continuation, and a continuation follows only an interrupted frame"),
        Mcrc => ("ETH-V3", "99.3.6", "a non-final mPacket ends with the mCRC (the FCS of 3.2.9 over the octets of the frame from the first one after the SFD to the last of this mPacket, with 0x0000FFFF XORed), the final mPacket with the FCS of the whole frame"),
        MinMData => ("ETH-V4", "99.3.5, 99.4.4", "the mData of an mPacket is at least 60 octets (a verify / respond mPacket exactly 60 octets of 0x00), and a non-final mPacket at least 64 (1 + addFragSize) - 4 octets"),
        Interleave => ("ETH-V5", "99.3.3, 99.4.4", "an express packet may interrupt a preemptable frame, a preemptable frame is not started before the interrupted one was completed"),
        Verify => ("ETH-V6", "99.4.3 Figure 99-8, 99.4.7.2 (verifyLimit), 99.4.7.6 (verify_timer)", "a verify mPacket is repeated verifyTime +- 20 % after the previous one while unanswered, at most verifyLimit = 3 times, and a received verify mPacket is answered by a respond mPacket (response window defined here)"),
    }
}

rule_enum! {
    /// An IEEE 1588 peer delay rule (IDs `ETH-T`, continued): the peer delay mechanism of 1588-2019 11.4 over Ethernet.
    pub enum PdelayRule {
        Sequence => ("ETH-T9", "1588-2019 11.4.2, 11.4.3 Figure 21", "a Pdelay_Resp (and Pdelay_Resp_Follow_Up) answers a Pdelay_Req of the same sequenceId, requestingPortIdentity = the requester's portIdentity"),
        ResponseTimestamps => ("ETH-T10", "1588-2019 11.4.3, 11.4.2", "requestReceiptTimestamp of a Pdelay_Resp is the time the Pdelay_Req passed the timestamp point at the responder and responseOriginTimestamp (one-step: with the correctionField) the time the Pdelay_Resp passed it (two-step: sent in the Pdelay_Resp_Follow_Up)"),
        PathDelay => ("ETH-T11", "1588-2019 11.4.3 Equation (6)", "meanLinkDelay = ((t4 - t1) - (t3 - t2)) / 2 of a completed exchange equals the delay the link has (corrected by the correctionFields of one-step responses)"),
        Interval => ("ETH-T12", "1588-2019 11.4.2, 8.2.15.3.2 (logMinPdelayReqInterval)", "Pdelay_Req messages of one port are at least 2^logMinPdelayReqInterval seconds apart (the interval given to the checker: defined here)"),
    }
}
