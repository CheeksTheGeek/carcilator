// SPDX-License-Identifier: GPL-3.0-or-later
//! PIPE 7.1 USB-mode rule catalogue (`U3-PIPE-*`). "PIPE n" is the Intel PHY Interface for PCI Express, SATA, USB, DisplayPort and USB4 Architectures,
//! Revision 7.1 (ref. 643108); "defined here" marks a choice the specification leaves open (`docs/ref/usb3/README.md` sections 5, 8).

use std::fmt;

/// Define a rule enum: each variant carries its stable catalogue ID, its source citation and a one-line statement.
macro_rules! rule_enum {
    ($(#[$m:meta])* $vis:vis enum $En:ident { $($v:ident => ($id:literal, $cite:literal, $txt:literal)),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis enum $En { $($v),* }
        impl $En {
            pub const ALL: &'static [$En] = &[$($En::$v),*];
            /// Stable catalogue ID, e.g. `U3-PIPE-1`.
            pub fn id(self) -> &'static str { match self { $($En::$v => $id),* } }
            /// Source and section the rule is taken from, or `defined here`.
            pub fn cite(self) -> &'static str { match self { $($En::$v => $cite),* } }
            /// The rule as a sentence.
            pub fn text(self) -> &'static str { match self { $($En::$v => $txt),* } }
        }
    };
}

/// One rule violation at simulation time `t` (ps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation<R> {
    pub rule: R,
    pub t: u64,
    pub msg: String,
}

impl fmt::Display for Violation<PipeRule> {
    /// `<ID> <Name> t=<ps> ps: <message>`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?} t={} ps: {}", self.rule.id(), self.rule, self.t, self.msg)
    }
}

rule_enum! {
    /// A PIPE USB-mode protocol rule.
    pub enum PipeRule {
        PowerMove => ("U3-PIPE-1", "PIPE 8.3.2 (legal transitions)", "PowerDown moves only P0->P1, P0->P2, P0->P3, P1->P0, P1->P2, P2->P0, P2->P3, P3->P0, P3->P2 (and only to the states P0..P3)"),
        PowerWait => ("U3-PIPE-2", "PIPE 8.3.2, 8.7", "after a PowerDown change or a receiver detect request the MAC changes PowerDown again, requests another detect or drops TxDetectRx only after the PHY's PhyStatus"),
        IdleOnMove => ("U3-PIPE-3", "PIPE 8.3.2, 8.9; defined here (P1 entry)", "TxElecIdle is asserted when PowerDown leaves P0 or P1, and before P1 -> P0 (the MAC asserts TxElecIdle before transitioning to P0); P2 is entered only when the receiver is idle too"),
        NoDataLowPower => ("U3-PIPE-4", "PIPE Table 8-6", "in P2 and P3 TxElecIdle is asserted at all times (transmitting is not allowed)"),
        DetectHandshake => ("U3-PIPE-5", "PIPE 8.7", "receiver detection (TxDetectRx with TxElecIdle) is requested only in P2 or P3 (P0 uses TxDetectRx with TxElecIdle for LFPS), is held until PhyStatus, and TxDetectRx is dropped before the next detect, power change or LFPS"),
        ResetState => ("U3-PIPE-6", "PIPE 8.2 (reset values); defined here (checked pins)", "while Reset# is asserted the MAC drives PowerDown = P2, TxElecIdle = 1, TxDetectRx = 0 and RxTermination as it intends; operation starts after the PHY's PhyStatus"),
        LfpsLatency => ("U3-PIPE-7", "PIPE 8.3.2 (Figure 8-11), 8.9, 8.12", "the PHY reflects LFPS on RxElecIdle within 120 ns (P0..P2; 10 us in P3), starts LFPS on the line within 100 ns of the MAC's request, and finishes a whole LFPS period"),
        BlockStart => ("U3-PIPE-9", "PIPE Tables 6-19 (TxStartBlock), 6-21 (TxSyncHeader); USB3 6.3.2", "at 10 GT/s the MAC asserts TxStartBlock with byte 0 of every block (16 bytes, 24 for a SKP ordered set) and only there, with TxSyncHeader 0011b (data block) or 1100b (control block)"),
        RateChange => ("U3-PIPE-10", "PIPE 8.4.2 (USB mode: P0 or P2, TxElecIdle asserted), Table 6-5 (Rate); Rev 7.1 8.4.2 replaces the PCIe-mode P0 / P1 of 8.4.1 this rule used before", "Rate changes only in P0 or P2 with TxElecIdle asserted, and TxElecIdle stays asserted (no data at the new rate) until the PHY's PhyStatus pulse"),
        RxBlock => ("U3-PIPE-11", "PIPE Tables 6-20 (RxStartBlock, RxDataValid), 6-22 (RxSyncHeader)", "at 10 GT/s the PHY asserts RxStartBlock with byte 0 of every received block and only there, RxSyncHeader is 0011b or 1100b at it, and every delivered byte has RxDataValid"),
        Polarity => ("U3-PIPE-12", "PIPE 8.17 (RxPolarity); USB3 6.4.2, 6.13.7, 7.5.4.7.1; defined here (64 symbols)", "RxPolarity corrects a receive pair that is swapped within 64 delivered symbols of the start of the stream (Gen 1: the D10.2 / D21.5 test of the TSEQ ordered set, Gen 2: the SYNC identifier FFh instead of 00h) and is not asserted on a lane that is not swapped: the PHY delivers no inverted symbol past that"),
        HeaderError => ("U3-PIPE-13", "USB3 6.3.2.4, 7.3.12, 7.3.13, PIPE 8.15; defined here (1024 bytes)", "the PHY passes the raw block header, the MAC handles the error: a header one bit away from 0011b / 1100b is corrected and does not start Recovery (no TS1 ordered set within 1024 transmitted bytes), a header two bits away from both is an error that sends the port to Recovery (a TS1 ordered set within 1024 transmitted bytes, and before the link leaves P0 unless that is within 64 bytes of the header: a corrupted LPMA keeps the port in U0, 7.2.4.2.1); both judged for a MAC that was sending data blocks (U0, Polling.Idle) at the time"),
        DetectResult => ("U3-PIPE-8", "PIPE 8.7, Table 6-8", "a receiver detect is answered by one PhyStatus pulse (held in P3 until TxDetectRx drops) with RxStatus 011b when a receiver termination is present and 000b when not"),
    }
}
