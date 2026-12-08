// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue of the Agilex 5 (UG-817467) and Agilex 7 M-Series (UG-772538) EMIF user ports. One enum, two families: a rule's id is
//! `AGX5-<suffix>` or `AGX7M-<suffix>`, its clause is the family's own, and `applies` says which family has it. Kind `D` = the shell (DUT) must behave
//! so, kind `M` = an obligation on the AXI master (the guides state these as limits; what the shell does when one is broken is "defined here").
//! "defined here" marks a limit the guide does not give (it then follows AMBA AXI4, IHI0022).
//!
//! Version history: Agilex 5 UG-817467 and M-Series UG-772538 are the only revisions on disk (M-Series 2024.04.01); no earlier revision exists to date
//! the clauses against, so every rule is dated by that revision.

use crate::Family;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    D,
    M,
}

pub struct Info {
    pub id: String,
    pub kind: Kind,
    pub clause: &'static str,
    pub limit: &'static str,
    pub text: &'static str,
}

/// (variant, suffix, kind, A5 clause or "", M clause or "", limit, text)
macro_rules! rules {
    ($($v:ident, $sfx:literal, $k:ident, $c5:literal, $c7:literal, $limit:literal, $text:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($v),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$v),*];
            fn row(self) -> (&'static str, Kind, &'static str, &'static str, &'static str, &'static str) {
                match self { $(Rule::$v => ($sfx, Kind::$k, $c5, $c7, $limit, $text)),* }
            }
        }
    };
}

rules! {
    Cal, "CAL-1", D, "Table 40 (s0_axi4_reset_n), 4.1.3", "usr_rst_n (Table 30)", "reset_n low", "no channel ready (awready, wready, arready) while the reset output says calibration is incomplete; the controllers are \"ready for use\" only when it is high (defined here: the guide names no ready behaviour)";
    Burst, "BURST-1", D, "Table 42 (awburst, arburst) + AXI4 A3.4.1 (defined here)", "Table 31 (awburst, arburst: 'b00 Reserved (FIXED is not supported), 'b11 Reserved)", "reserved burst types", "a burst with a reserved burst type is not executed (no memory access) and is answered SLVERR on every read beat / the write response (defined here: the guide says only \"Reserved\")";
    Fixed, "FIXED-1", D, "Table 42 (awburst; the guide is silent, AXI4 A3.4.1 FIXED)", "", "FIXED", "a FIXED read burst returns the data of one address on every beat (defined here: the Agilex 5 guide does not restrict the burst types)";
    Wrap, "WRAP-1", D, "Table 42 (awburst; AXI4 A3.4.1 WRAP, defined here)", "Table 31 ('b10 = WRAP)", "WRAP", "a WRAP read burst walks the addresses of its wrap container, from the start address round to the container's lowest address";
    Id, "ID-1", D, "Table 42 (bid, rid); Table 12 (ARID/AWID up to 7 bits)", "Table 31 (bid, rid)", "bid / rid of a request", "bid carries the awid of a write burst and rid the arid of a read burst: a response ID that no outstanding burst has is a violation";
    Last, "LAST-1", D, "Table 42 (rlast)", "Table 31 (rlast: the last transfer in a read burst)", "beat awlen+1", "rlast is high on the last beat of a read burst (the arlen+1'th) and only there";
    Wresp, "WRESP-1", D, "Table 42 (bvalid, bresp); AXI4 A3.3.1", "Table 31 (bresp: \"A response is sent for the entire burst\")", "one B per burst", "exactly one write response per write burst, never before the burst's last W beat and its address have both been accepted";
    Ord, "ORD-1", D, "Table 42; AXI4 A5.3.1 (same-ID ordering; the guide says the controller reorders commands)", "Table 31; AXI4 A5.3.1", "same ID", "read bursts with the same ARID are answered in the order their addresses were accepted (the controller may reorder internally)";
    Hold, "HOLD-1", D, "AXI4 A3.2.1 (handshake)", "AXI4 A3.2.1 (handshake)", "valid held until ready", "bvalid / rvalid, once asserted, stay asserted with stable payload until bready / rready (defined here: the guide gives no handshake text)";
    Strb, "STRB-1", D, "Table 42 (wstrb)", "Table 31 (wstrb)", "strobe 0", "a byte lane whose strobe is 0 leaves the memory byte unchanged";
    Data, "DATA-1", D, "Table 42 (rdata, wdata)", "Table 31 (rdata, wdata)", "none", "read data is what the last write left at the address";
    Resp, "RESP-1", D, "Table 42 (bresp, rresp; AXI4 A3.4.4, defined here)", "Table 31 (bresp, rresp: OKAY = successfully processed)", "OKAY", "every write response and read beat of a burst that is neither reserved nor exclusive is OKAY (defined here: the shell has no SLVERR / DECERR source apart from the reserved bursts)";
    Excl1, "EXCL-1", D, "", "Table 31 (awlock, arlock, bresp, rresp: EXOKAY)", "exclusive pair", "an exclusive read is answered EXOKAY; an exclusive write is answered EXOKAY if the exclusive monitor of its ID still covers its address (nothing wrote the range since) and OKAY otherwise (AXI4 A7.2, defined here)";
    Excl2, "EXCL-2", D, "", "Table 31 (bresp OKAY: \"exclusive write command was not processed as exclusive\"); AXI4 A7.2.4", "failed exclusive", "an exclusive write that fails (OKAY) does not update memory (the guide does not say; AXI4 A7.2.4: \"the write must not update memory\"; defined here)";
    Align, "ALIGN-1", M, "Table 13 (AWADDR/ARADDR for aligned access: 32n on a 256-bit port); text below Table 13", "", "address multiple of 32", "ARADDR / AWADDR is a multiple of the data bus width in bytes (32); an unaligned access \"might result in a data error\" (the shell executes it with AXI4 lane semantics, defined here)";
    Narrow, "NARROW-1", M, "Table 12 (narrow read transfer); text at 'Narrow Read Transfer Support'", "", "arsize 5", "on a configuration without narrow read transfer support (lockstep, and the two listed OPNs) a read is full width: arsize = 5 on a 256-bit port";
    Btype, "BTYPE-1", M, "Table 42 (awburst; AXI4 A3.4.1: 'b11 reserved, defined here)", "Table 31 (awburst, arburst: 'b00 Reserved (FIXED is not supported), 'b11 Reserved)", "reserved burst types", "the master does not drive a reserved burst type (Agilex 5: 'b11; M-Series: 'b00 and 'b11)";
    Wlast, "WLAST-1", M, "Table 42 (wlast); AXI4 A3.4.1", "Table 31 (wlast: the last transfer in a write burst)", "beat awlen+1", "wlast is high on the last W beat of a burst (the awlen+1'th) and only there";
    Cross4k, "4K-1", M, "Table 42 (awaddr, awlen, awsize); AXI4 A3.4.1 (defined here)", "Table 31 (awaddr, awlen, awsize); AXI4 A3.4.1 (defined here)", "4 KB", "an INCR burst does not cross a 4 KB boundary";
    Wraplen, "WRAPLEN-1", M, "Table 42 (awburst); AXI4 A3.4.1 (defined here)", "Table 31 (awburst, awlen); AXI4 A3.4.1 (defined here)", "2, 4, 8, 16 beats", "a WRAP burst has 2, 4, 8 or 16 beats and a start address aligned to the transfer size";
    Size, "SIZE-1", M, "Table 42 (awsize; AXI4 A3.4.1: not wider than the 256-bit data bus, defined here)", "Table 31 (awsize, arsize: 5 (32 bytes) on a 256-bit port)", "arsize / awsize", "Agilex 5: a transfer size of at most 5 (32 bytes); M-Series: exactly 5 on a 256-bit AXI port";
    Qos, "QOS-1", M, "", "Table 31 (awqos, arqos: priority values 0 to 3)", "0..3", "the QoS value is 0 to 3";
    User, "USER-1", M, "", "Table 31 (awuser [13:2], aruser [13:1]: \"Drive 0\")", "unused user bits", "the unused address user bits are driven 0 (awuser[13:2], aruser[13:1]; awuser[0] auto-precharge and awuser[1] ALLSTRB are hints, aruser[0] auto-precharge)";
    Hsk, "HSK-1", M, "AXI4 A3.2.1 (handshake)", "AXI4 A3.2.1 (handshake)", "valid held until ready", "once awvalid / wvalid / arvalid is asserted it stays asserted with stable payload until its ready (defined here: the guides give no handshake text)";
}

impl Rule {
    pub fn applies(self, f: Family) -> bool {
        let (_, _, c5, c7, _, _) = self.row();
        match f {
            Family::Agx5 => !c5.is_empty(),
            Family::Agx7M => !c7.is_empty(),
        }
    }
    pub fn kind(self) -> Kind {
        self.row().1
    }
    pub fn id(self, f: Family) -> String {
        format!("{}-{}", if f == Family::Agx5 { "AGX5" } else { "AGX7M" }, self.row().0)
    }
    pub fn info(self, f: Family) -> Info {
        let (sfx, kind, c5, c7, limit, text) = self.row();
        let _ = sfx;
        Info { id: self.id(f), kind, clause: if f == Family::Agx5 { c5 } else { c7 }, limit, text }
    }
    /// The rules of one family.
    pub fn of(f: Family) -> Vec<Rule> {
        Rule::ALL.iter().copied().filter(|r| r.applies(f)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_unique_and_cited() {
        for f in [Family::Agx5, Family::Agx7M] {
            let v = Rule::of(f);
            let mut ids: Vec<_> = v.iter().map(|r| r.id(f)).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), v.len());
            for r in v {
                assert!(!r.info(f).clause.is_empty());
            }
        }
    }
}
