// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Named, cited rules of the Ethernet checkers. Section numbers are those of IEEE Std 802.3-2022 (with Cor 1-2024) unless a standard is named (802.1Q-2022,
//! 1588-2019); "defined here" marks a limit or reading that is this library's choice (docs/ref/eth/README.md). `docs/ref/eth/rules.md` is generated from these
//! enums and gated by `tests/catalogue.rs`.

use crate::mutation::enabled;
use periph::Violation;
use periph::rule_enum;
use periph::rules::HasId;

pub use crate::rules2::*;
pub use crate::rules3::*;
pub use crate::rules4::*;
pub use crate::rules5::*;
pub use crate::rules6::*;
pub use crate::rules7::*;
pub use crate::rules8::*;

/// A violation log: `report` drops the rule when the mutation hook switched it off.
#[derive(Clone, Debug)]
pub struct Log<R> {
    pub v: Vec<Violation<R>>,
}

impl<R> Default for Log<R> {
    fn default() -> Self {
        Log { v: Vec::new() }
    }
}

impl<R: HasId> Log<R> {
    pub fn report(&mut self, rule: R, t: u64, msg: String) {
        if enabled(rule.rid()) {
            self.v.push(Violation { rule, t, msg });
        }
    }
    /// The distinct rules reported, sorted by catalogue id.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut x: Vec<&'static str> = self.v.iter().map(|v| v.rule.rid()).collect();
        x.sort_unstable();
        x.dedup();
        x
    }
    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }
}

rule_enum! {
    /// A MAC frame rule (IDs `ETH-M`): frame format, sizes, FCS, interpacket gap, VLAN tags, MAC Control, PAUSE (Annex 31B) and PFC (Annex 31D).
    pub enum MacRule {
        Preamble => ("ETH-M1", "3.2.1, 22.2.3.2.1", "a transmitted frame starts with exactly 7 preamble octets 10101010 (0x55 sent LSB first) before the SFD"),
        Sfd => ("ETH-M2", "3.2.2", "the start frame delimiter after the preamble is 10101011 (octet 0xD5 sent LSB first)"),
        MinSize => ("ETH-M3", "3.2.8, 4.4.2 Table 4-2", "a frame from DA through FCS is at least minFrameSize = 512 bits (64 octets)"),
        MaxSize => ("ETH-M4", "3.2.7, 4.4.2 Table 4-2", "a frame from DA through FCS is at most the configured maximum: 1518 octets (basic), 1522 (Q-tagged) or 2000 (envelope frames)"),
        Fcs => ("ETH-M5", "3.2.9, 3.4 c)", "the FCS octets equal the CRC-32 of DA, SA, Length/Type, client data and pad"),
        LengthTypeReserved => ("ETH-M6", "3.2.6", "the Length/Type field is not in 1501..1535: values up to 1500 are a length, 1536 and up an EtherType"),
        LengthField => ("ETH-M7", "3.2.6 a), 3.4 a)", "when Length/Type is a length (at most 1500) the frame carries at least that many client data octets, the rest being pad"),
        PadSize => ("ETH-M8", "3.2.8", "a frame whose Length/Type is a length is padded to exactly max[minFrameSize, header + length + FCS], no longer"),
        Ipg => ("ETH-M9", "4.2.3.2.2, 4.4.2 Table 4-2, 1.4.362", "the gap from the end of one frame to the start of the next preamble is at least interPacketGap = 96 bit times (checker parameter for a receive side, whose gap may shrink)"),
        ControlLen => ("ETH-M10", "31.4.1", "a MAC Control frame (EtherType 88-08) is exactly minFrameSize long: fixed length, parameters padded with zeros"),
        ControlReserved => ("ETH-M11", "31.4.1.6, 31D.2", "the Reserved field of a MAC Control frame is transmitted as zeros"),
        ControlOpcode => ("ETH-M12", "31.4.1.4, Annex 31A (defined here: only the PAUSE and PFC opcodes are supported)", "a MAC Control frame carries the PAUSE (0x0001) or PFC (0x0101) opcode"),
        PauseFormat => ("ETH-M13", "31B.1, 31B.3.1, 31.4.1.2", "a PAUSE frame goes to 01-80-C2-00-00-01 and carries an individual (unicast) source address"),
        PfcFormat => ("ETH-M14", "31D.1, 31D.2, 31D.3", "a PFC frame goes to 01-80-C2-00-00-01, has an individual source address and a zero most significant octet of priority_enable_vector"),
        PauseObey => ("ETH-M15", "31B.3.3, 31B.2", "after a valid PAUSE with pause_time > 0 the receiving station starts no data frame (non-MAC-Control) until pause_time x 512 bit times have passed (the reaction time of one pause quantum is defined here)"),
        PfcObey => ("ETH-M16", "31D.2, 802.1Q 36.1.3", "after a valid PFC with e[n] = 1 and time[n] > 0 the receiving station starts no data frame of priority n (the VLAN PCP; untagged frames are priority 0) until time[n] x 512 bit times have passed (reaction time defined here)"),
        VlanVid => ("ETH-M17", "802.1Q 9.6 Table 9-2", "the VID of a transmitted VLAN tag is not the reserved value 0xFFF"),
        VlanNest => ("ETH-M18", "802.1Q 9.5, 3.2.7", "a customer tag (TPID 0x8100) is not followed by a service tag (TPID 0x88A8): the S-tag is the outer one"),
    }
}

rule_enum! {
    /// A pin-level rule shared by every interface monitor (ID `ETH-U`).
    pub enum PinRule {
        Unknown => ("ETH-U1", "defined here (four-state pins: IEEE 1800 4.2)", "an active interface carries only 0 and 1: an X or Z value on a monitored pin after the interface left reset is a violation (the value is never trusted or indexed)"),
    }
}

rule_enum! {
    /// An XGMII rule (IDs `ETH-X`), Clause 46, at the 64-bit column view (lanes 0..3 first transfer, lanes 4..7 second).
    pub enum XgmiiRule {
        ControlCode => ("ETH-X1", "46.3.1.2 Table 46-3, 46.3.2.2 Table 46-4", "a control character (C = 1) is Idle 0x07, Sequence 0x9C, Start 0xFB, Terminate 0xFD or Error 0xFE; every other value is reserved (0x06, the LPI request, needs EEE, which is not supported here: defined here)"),
        StartLane => ("ETH-X2", "46.2.2, 46.3.1.4, Table 46-3", "the Start character is on lane 0 of an XGMII transfer (lane 0 or 4 of a 64-bit column)"),
        SequenceLane => ("ETH-X3", "Table 46-3, 46.3.4", "the Sequence character is on lane 0 of an XGMII transfer (lane 0 or 4 of a 64-bit column)"),
        InFrame => ("ETH-X4", "46.2.2, 46.2.3, 46.2.4, 46.2.1", "between Start and Terminate every lane carries data (C = 0), the Error character excepted (no Idle, Start or Sequence character inside a frame), and outside a frame every lane carries a control character (no stray data)"),
        AfterTerminate => ("ETH-X5", "46.2.4, 49.2.13.2.3 (T_BLOCK_TYPE: all characters following /T/ are valid control characters)", "the lanes after the Terminate character of a transfer are control characters, not data"),
        SequenceSet => ("ETH-X6", "46.3.4 Table 46-5", "a Sequence ordered set is the Sequence character on lane 0 then data octets 0x00, 0x00 and a type 0x01 (Local Fault), 0x02 (Remote Fault) or 0x03 (Link Interruption); 0x00 and 0x04 and up are reserved"),
        DeficitIdle => ("ETH-X7", "46.3.1.4 (method 2), 46.2.1, 4.4.2", "with IFG the octets from the Terminate character through the last Idle before the next Start (the Terminate counts), the deficit idle count DIC = max(0, DIC + 12 - IFG) never exceeds 3"),
        RxMinIpg => ("ETH-X8", "46.2.1", "the interpacket gap at the XGMII of a receiving RS is at least five octets"),
        LinkFaultTx => ("ETH-X9", "46.3.4 (Figure 46-11)", "while link_fault is Local Fault (four Local Fault ordered sets received, each less than 128 columns apart) the RS sends Remote Fault ordered sets continuously (reaction window defined here)"),
        LinkFaultIdle => ("ETH-X10", "46.3.4 (Figure 46-11)", "while link_fault is Remote Fault or Link Interruption the RS sends only Idle control characters (reaction window defined here)"),
    }
}

rule_enum! {
    /// A GMII rule (IDs `ETH-G`), Clause 35, full duplex.
    pub enum GmiiRule {
        Period => ("ETH-G1", "35.5.2.3 Table 35-8 (tPERIOD)", "the GTX_CLK period is between 7.50 ns and 8.50 ns"),
        Frequency => ("ETH-G2", "35.2.2.1, Table 35-8 (fFREQ)", "the GTX_CLK frequency is 125 MHz +- 100 ppm (judged on a window of 256 periods)"),
        HighLow => ("ETH-G3", "35.5.2.3 Table 35-8 (tHIGH, tLOW)", "GTX_CLK is high for at least 2.50 ns and low for at least 2.50 ns"),
        Setup => ("ETH-G4", "35.5.2.3 Table 35-8 (tSETUP)", "TXD, TX_EN and TX_ER are stable at least 2.50 ns before the rising edge of GTX_CLK"),
        Hold => ("ETH-G5", "35.5.2.3 Table 35-8 (tHOLD)", "TXD, TX_EN and TX_ER stay stable at least 0.50 ns after the rising edge of GTX_CLK"),
        Encoding => ("ETH-G6", "35.2.2.4 Table 35-1 (full duplex: carrier extension and LPI are not used: defined here)", "TX_ER is not asserted while TX_EN is deasserted (reserved codes, LPI 0x01, carrier extend 0x0F / 0x1F)"),
    }
}

rule_enum! {
    /// An MII rule (IDs `ETH-I`), Clause 22, nibble data path and timing at the MII connector.
    pub enum MiiRule {
        Frequency => ("ETH-I1", "22.2.2.1", "TX_CLK is 25% of the nominal data rate +- 100 ppm (25 MHz at 100 Mb/s, 2.5 MHz at 10 Mb/s; judged on a window of 64 periods)"),
        Duty => ("ETH-I2", "22.2.2.1", "the TX_CLK duty cycle is between 35% and 65% inclusive"),
        ClockToOutput => ("ETH-I3", "22.3.1, Figure 22-16", "TXD, TX_EN and TX_ER change within 25 ns after the rising edge of TX_CLK (the minimum of 0 ns cannot be violated: a change before an edge is a change after the previous one)"),
        OddNibble => ("ETH-I4", "22.2.3.5, 3.4 b)", "a frame crosses the MII as a whole number of octets: an even number of nibbles while TX_EN is asserted"),
        TxErIdle => ("ETH-I5", "22.2.2.4 Table 22-1 (EEE and PLCA are not supported: defined here)", "TX_ER is not asserted while TX_EN is deasserted (reserved 0000, LPI 0001, PLCA 0010 / 0011)"),
        RxSetup => ("ETH-I6", "22.3.2, Figure 22-17", "on the receive side RXD, RX_DV and RX_ER are stable at least 10 ns before the rising edge of RX_CLK"),
        RxHold => ("ETH-I7", "22.3.2, Figure 22-17", "on the receive side RXD, RX_DV and RX_ER stay stable at least 10 ns after the rising edge of RX_CLK"),
    }
}

rule_enum! {
    /// An MDIO rule (IDs `ETH-D`), Clause 22.2.4.5 and Clause 45.3 / 45.4 management frames and timing, seen at MDC and MDIO.
    pub enum MdioRule {
        Preamble => ("ETH-D1", "22.2.4.5.2, 45.3.2", "a management frame is preceded by 32 contiguous one bits (the shorter preamble of a station that suppresses it is a checker option)"),
        Opcode => ("ETH-D2", "22.2.4.5.4, 45.3.4", "the operation code is 10 (read) or 01 (write) for ST = 01, and 00 (address), 01 (write), 11 (read) or 10 (post-read-increment-address) for ST = 00; ST = 01 with OP 00 or 11 is not defined"),
        Turnaround => ("ETH-D3", "22.2.4.5.7, 45.3.7", "the turnaround is 10 driven by the station for a write or address frame; for a read the PHY drives 0 in the second bit time after a high impedance first bit"),
        StaSetup => ("ETH-D4", "22.3.4 Figure 22-18, 45.4.2", "MDIO driven by the station is stable at least 10 ns before the rising edge of MDC"),
        StaHold => ("ETH-D5", "22.3.4 Figure 22-18, 45.4.2", "MDIO driven by the station stays stable at least 10 ns after the rising edge of MDC"),
        PhyDelay => ("ETH-D6", "22.3.4 Figure 22-19, 45.4.2", "MDIO driven by the PHY changes within 300 ns after the rising edge of MDC"),
        MdcPeriod => ("ETH-D7", "22.2.2.13", "the MDC period is at least 400 ns"),
        MdcHighLow => ("ETH-D8", "22.2.2.13", "MDC is high for at least 160 ns and low for at least 160 ns"),
    }
}

rule_enum! {
    /// A 10GBASE-R PCS rule (IDs `ETH-P`), Clause 49, on the block stream at the PMA service interface (P1 .. P7 judge a transmitting PCS, P8 .. P10 a receiving one).
    pub enum PcsRule {
        SyncHeader => ("ETH-P1", "49.2.4.3, 49.2.4.6 a)", "the sync header of a block is 01 (data) or 10 (control); 00 and 11 are invalid"),
        BlockType => ("ETH-P2", "49.2.4.3 Figure 49-7, 49.2.4.6 b)", "the block type field of a control block is one of 0x1E, 0x2D, 0x33, 0x4B, 0x55, 0x66, 0x78, 0x87, 0x99, 0xAA, 0xB4, 0xCC, 0xD2, 0xE1, 0xFF; all other values are reserved"),
        ControlCode => ("ETH-P3", "49.2.4.4 Table 49-1, 49.2.4.6 c)", "every 7-bit control code of a control block is one of Table 49-1 (idle 0x00, error 0x1E and the reserved codes; /E/ is not sent inside a block of valid control characters; LPI 0x06 needs EEE, not supported here: defined here)"),
        OrderedSet => ("ETH-P4", "49.2.4.5, Table 49-1, 49.2.4.6 d)", "the O code of an ordered set is 0x0 (Sequence); 0xF (signal ordered set) is invalid on an Ethernet PHY"),
        BlockSequence => ("ETH-P5", "49.2.13.3 Figures 49-16 and 49-17, 49.2.4.9", "blocks follow the transmit state diagram: a Start block opens a frame, only data blocks follow until the Terminate block, which is followed by a control block; no data or Terminate block outside a frame, no control or Start block inside one"),
        Reserved => ("ETH-P6", "49.2.4.3", "the single-bit and blank fields of a control block (the 4 bits after the control codes of 0x33 and 0x66, the bits of the Terminate position) are sent as zero"),
        Scrambler => ("ETH-P7", "49.2.6 Figure 49-8 (a run of 8 undecodable blocks as the symptom: defined here)", "the payload is scrambled with 1 + x^39 + x^58: eight consecutive blocks that do not decode after descrambling are one scrambler violation, not eight bad blocks"),
        BlockLock => ("ETH-P8", "49.2.13.3 Figure 49-14, 49.2.9", "block_lock and the SLIP requests follow the lock state diagram: lock after 64 valid sync headers without an invalid one, no lock while invalid headers hunt, loss of lock at 16 invalid headers of 64 (judged against the state diagram model on the same headers)"),
        HiBer => ("ETH-P9", "49.2.13.3 Figure 49-15, 49.2.13.2.5", "hi_ber is set when 16 invalid sync headers are counted within a 125 us window and cleared at the end of the first window with fewer (judged against the state diagram model on the same headers, window length checker parameter)"),
        TestPattern => ("ETH-P10", "49.2.12, 49.2.8", "in pseudo-random test pattern mode the test-pattern error counter counts blocks that differ from the data pattern or its inverse, except the first of each 128-block window"),
    }
}

rule_enum! {
    /// An IEEE 1588 message and timestamp rule (IDs `ETH-T`) for PTP over Ethernet, the delay request-response mechanism, one-step and two-step clocks.
    pub enum PtpRule {
        Transport => ("ETH-T1", "1588-2019 Annex E.2, E.3 Table E.1", "a PTP message has EtherType 0x88F7 and goes to 01-1B-19-00-00-00 (peer delay messages to 01-80-C2-00-00-0E)"),
        Version => ("ETH-T2", "1588-2019 13.3.2.4, 13.3.2.5", "versionPTP is 2 and minorVersionPTP is 0 or 1"),
        Length => ("ETH-T3", "1588-2019 13.3.2.6, 13.6, 13.7, 13.8 (TLVs: defined here, none are generated)", "messageLength is the fixed length of the message (Sync, Delay_Req, Follow_Up 44 octets, Delay_Resp 54) and does not exceed the client data of the frame"),
        Fields => ("ETH-T4", "1588-2019 13.3.2.8 Table 37, 13.3.2.10, 13.3.2.13, 13.3.2.14 Table 42", "twoStepFlag only in Sync (and Pdelay_Resp), the reserved flagField bits and the Announce flags zero, messageTypeSpecific and controlField zero, logMessageInterval 0x7F in Delay_Req, Pdelay_Resp and Pdelay_Resp_Follow_Up"),
        TimestampRange => ("ETH-T5", "1588-2019 5.3.3", "the nanosecondsField of a Timestamp is below 10^9"),
        OriginTimestamp => ("ETH-T6", "1588-2019 7.3.4.1, 7.3.4.2, 9.5.9, 11.2.2 (one-step)", "a one-step Sync carries originTimestamp + correctionField equal to the time its message timestamp point (the first symbol after the SFD) passed the observation plane, within the tolerance (defined here: 1 ps, the rounding of the correctionField)"),
        TwoStep => ("ETH-T7", "1588-2019 13.3.2.8 Table 37, 13.7, 9.5.10 (window defined here)", "a Sync with twoStepFlag is followed by a Follow_Up of the same sequenceId whose preciseOriginTimestamp is the time the Sync passed its timestamp point; a Follow_Up belongs to such a Sync"),
        DelayResp => ("ETH-T8", "1588-2019 13.8, 11.3.2 (window defined here)", "a Delay_Resp echoes the sequenceId and sourcePortIdentity of an open Delay_Req and its receiveTimestamp is the time that Delay_Req passed the timestamp point at the responder"),
    }
}
