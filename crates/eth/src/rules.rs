// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Named, cited rules of the Ethernet checkers. Section numbers are those of IEEE Std 802.3-2022 (with Cor 1-2024) unless a standard is named (802.1Q-2022,
//! 1588-2019); "defined here" marks a limit or reading that is this library's choice (docs/ref/eth/README.md). `docs/ref/eth/rules.md` is generated from these
//! enums and gated by `tests/catalogue.rs`.

use crate::mutation::enabled;
use periph::Violation;
use periph::rule_enum;
use periph::rules::HasId;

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
