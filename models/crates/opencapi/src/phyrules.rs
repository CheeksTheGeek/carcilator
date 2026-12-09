// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PHY-facing DL rules (`OC-DL-35` ..): sync headers, per-lane parity, scrambler, lane multiplexing, lane skew. Source cited as "DL 2.0 <section>" (the Data Link Layer
//! specification 2.0, which covers DL 3.0, 3.1 and 4.0), "PHY25 / PHY32" (OpenCAPI 25G / 32G PHY Signaling Specification 1.0) or "defined here". `docs/ref/opencapi/rules.md`
//! is generated from this enum by `tests/catalogue.rs`.

use periph::rule_enum;

rule_enum! {
    /// An OpenCAPI lane layer rule.
    pub enum PhyRule {
        SyncHdr => ("OC-DL-35", "DL 2.0 10.1", "a 64/66 block starts with a 2-bit sync header: '10' for a control block (training sets, deskew marker), '01' for a data block (with error detection per lane enabled '00' and '11' are also legal, see OC-DL-36); never anything else"),
        LaneParity => ("OC-DL-36", "DL 2.0 10.2", "with error detection per lane enabled the sync header of a data block is '01' when the previous 64 bits of the lane (before scrambling) had an even number of ones, otherwise '00' and '11' alternate; the first data header after training is '01'"),
        Scrambler => ("OC-DL-37", "DL 2.0 2.3, 10.3, Figure 10-1", "after PHY training every 64/66 payload is scrambled with the PRBS23 stream of Figure 10-1 (headers are not): a lane's stream locks on a TS1 block, runs on without a reset through retraining and the blocks descramble to what the DL sent"),
        LaneMux => ("OC-DL-38", "DL 2.0 2.8, 2.9, Tables 2-12, 2-13, 2-14, 2-21", "flit bytes travel on the lanes as the table of the lane width in use says (x8: Table 2-12; half width outside / inside lanes: Tables 2-13 / 2-14), lane l on physical lane 7 - l when the lanes are reversed (Table 2-21)"),
        LaneSkew => ("OC-DL-39", "PHY25 Table 4-1, PHY32 Table 4-1, defined here (limits per direction)", "the lane to lane skew of a transmitter is at most 10 UI for the host (25G; 12.5 UI at 32G) and 64 UI for an endpoint (the endpoint transmit skew allowance of the host receive budget of 132 UI)"),
        RxSkew => ("OC-DL-40", "PHY25 Table 4-1 (TCH_SKEW_Host_RX), PHY32 Table 4-1", "the skew between the lanes at the receiver input, channel included, is at most 132 UI, which is what the receiver's deskew must handle"),
    }
}

impl PhyRule {
    pub fn since(self) -> &'static str {
        "DL 3.0"
    }
    pub fn changed(self) -> &'static str {
        match self {
            PhyRule::LaneMux => "DL 3.0: tables for x8 full width (2-12) and half width outside / inside lanes (2-13, 2-14); versions 0 .. 2 use Tables 2-9 .. 2-11 (not modelled, DL 3.0 and later only)",
            PhyRule::LaneSkew | PhyRule::RxSkew => "PHY signaling 25G: 10 UI at the host transmitter; 32G: 12.5 UI; 132 UI at the host receiver in both",
            _ => "",
        }
    }
}
