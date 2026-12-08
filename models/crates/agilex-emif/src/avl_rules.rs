// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue of the Agilex 7 F-Series / I-Series EMIF IP user port, DDR4 (UG-683216, Tables 21 and 28-29, "Hard Memory Controller Features" Table 9) and the shell /
//! master fault knobs. Ids are `AGX7FI-<suffix>`. Kind `D` = the shell (DUT) must behave so, kind `M` = an obligation on the Avalon-MM master (what the shell does when one is
//! broken is "defined here", see `avl_front.rs`). "AVL" = the Avalon Interface Specifications (MNL-AVABUSREF-683091, 2025.09.03), which the guide names as the protocol
//! ("Uses the Avalon memory-mapped interface protocol"; "For more information, refer to the Avalon Interface Specification").
//!
//! Version history: UG-683216 revision 2025.01.30 is the only revision on disk. Its revision history dates the change of the `amm_ready` description to 2024.11.28
//! ("modified the description of the amm_ready port in the ctrl_amm for DDR4 and ctrl_amm for QDR-IV topics"); no older text exists to compare, so every rule is dated by
//! the revision it was read from, and the two `amm_ready` rules carry the 2024.11.28 date.
//!
//! Not rules (the guide gives limits, but they are notes or pass-throughs, and are recorded here so nobody adds them as checks): burstcount above 64 is allowed by the guide
//! ("burst lengths of 1-127 ... For applications that must strictly adhere to the Avalon memory-mapped interface specification, the maximum burst length is 64", Table 9);
//! `ctrl_auto_precharge_req` / `ctrl_user_priority_hi` are accepted and have no effect in the model; "the local side must be ready to service that transaction as soon as it is
//! accepted without any pause" (section 11.5, local interface issues) is inherent (the port has no read-data back-pressure).

pub use crate::rules::Kind;

pub struct Info {
    pub id: String,
    pub kind: Kind,
    pub clause: &'static str,
    pub since: &'static str,
    pub limit: &'static str,
    pub text: &'static str,
}

/// (variant, suffix, kind, clause, since, limit, text)
macro_rules! rules {
    ($($v:ident, $sfx:literal, $k:ident, $c:literal, $since:literal, $limit:literal, $text:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum AvlRule { $($v),* }
        impl AvlRule {
            pub const ALL: &'static [AvlRule] = &[$(AvlRule::$v),*];
            fn row(self) -> (&'static str, Kind, &'static str, &'static str, &'static str, &'static str) {
                match self { $(AvlRule::$v => ($sfx, Kind::$k, $c, $since, $limit, $text)),* }
            }
        }
    };
}

rules! {
    Cal, "CAL-1", D, "Table 28 (amm_ready: \"asserted when the controller can accept commands\"), Table 21 (local_cal_success), section 3.5 'User-requested Reset' (\"user logic must check ... local_cal_success, local_cal_fail, and amm_ready\"); defined here: not ready before calibration", "2024.11.28", "local_cal_success low", "amm_ready is low while local_cal_success is low";
    CalExcl, "CAL-2", D, "Table 21 (local_cal_success: calibration was successful; local_cal_fail: calibration failed); defined here: the two are exclusive", "2025.01.30", "success and fail", "local_cal_success and local_cal_fail are never both high";
    Early, "EARLY-1", D, "Table 29 (amm_early_ready: \"1-cycle early version of Wait-request\"); polarity follows the port name (a ready, not a wait-request: guide inconsistency), defined here", "2025.01.30", "one cycle", "amm_early_ready in cycle t equals amm_ready in cycle t+1";
    Rval, "RVAL-1", D, "Table 28 (amm_readdatavalid); AVL 3.2 and 3.5.5.2 (a read burst of burstcount n gets readdatavalid n times, at least one cycle after acceptance)", "2025.01.30", "n pulses, latency >= 1", "readdatavalid is high exactly burstcount times per accepted read, never in the cycle the read is accepted nor before one is accepted, and every accepted read is answered";
    Ord, "ORD-1", D, "AVL 3.5.4.1 (the agent must return readdata in the order the read commands are accepted); Table 'Enable Reordering' (CTRL_DDR4_REORDER_EN) (the controller reorders internally: the user port does not show it)", "2025.01.30", "accept order", "read data comes back in the order the read commands were accepted";
    Be, "BE-1", D, "Table 28 (amm_byteenable: byte-enable for write data); AVL 3.2 (byteenable: bytes not enabled are not written)", "2025.01.30", "byteenable 0", "a byte lane whose byteenable is 0 leaves the memory byte unchanged; a write with byteenable 0 changes nothing (AVL 3.5.5.1)";
    Data, "DATA-1", D, "Table 28 (amm_readdata, amm_writedata)", "2025.01.30", "none", "read data is what the last write left at the (word) address";
    Hold, "HOLD-1", M, "AVL 3.2 (waitrequest: while it is asserted the host's control signals stay constant except beginbursttransfer), 3.5.1; amm_ready = not waitrequest (Table 28)", "2024.11.28", "ready low", "while a read / write is presented and amm_ready is low, read, write, address, burstcount, byteenable and (for a write) writedata are unchanged in the next cycle";
    Bcnt, "BCNT-1", M, "Table 9 (3.4.1.1) 'Burst adapter' (burst lengths of 1-127 on the local interface); AVL 3.2 and 3.5.5 (the minimum burstcount is 1)", "2025.01.30", "burstcount 1..127", "the burstcount of a command is at least 1 (the 7-bit port cannot show more than 127)";
    Rw, "RW-1", M, "Table 28 (amm_read: read request, amm_write: write request); defined here: one command per cycle", "2025.01.30", "one of the two", "amm_read and amm_write are not both high when a command is accepted";
    Wrb, "WRB-1", M, "AVL 3.5.5.1 (arbitration stays locked to the host until the write burst completes); defined here: no read command inside a write burst", "2025.01.30", "burst in progress", "no read is accepted between the first and the last beat of a write burst";
    Align, "ALIGN-1", M, "Section 11.9.5.2.3 'Address Generator Effective Width' (wordAddrDivBy: \"the smallest value by which the address on the ctrl_amm interface is divisible ... For a half rate (HR) EMIF IP instance without data masking enabled, wordAddrDivBy is 2. In all other cases it is 1\")", "2025.01.30", "address multiple of 2", "without data masking the word address of a command is even";
    Dm, "DM-1", M, "Section 11.9.5.2.3 'Address Generator Effective Width' (data masking enabled or not); Table 28 (amm_byteenable); defined here: without data masking every write lane is enabled", "2025.01.30", "byteenable all ones", "without data masking every accepted write beat has all byteenable bits set";
    BeAdj, "BEADJ-1", M, "AVL 3.2 (byteenable: \"When more than one bit of the byteenable signal is asserted, all asserted lanes are adjacent\"); checked on writes (defined here)", "2025.01.30", "contiguous lanes", "the enabled lanes of an accepted write beat are contiguous";
    Bbt, "BBT-1", M, "Table 28 (amm_beginbursttransfer: indicates when a burst is starting); AVL 3.2 (asserted for the first cycle of a burst, deasserted after one cycle regardless of waitrequest)", "2025.01.30", "first cycle", "amm_beginbursttransfer is only high in the first cycle in which a new burst command is presented";
}

impl AvlRule {
    pub fn kind(self) -> Kind {
        self.row().1
    }
    pub fn id(self) -> String {
        format!("AGX7FI-{}", self.row().0)
    }
    pub fn info(self) -> Info {
        let (sfx, kind, clause, since, limit, text) = self.row();
        let _ = sfx;
        Info { id: self.id(), kind, clause, since, limit, text }
    }
}

/// Shell faults: each breaks exactly one `D` rule (`rule()`); the numbering of `+AGX_FAULT=<n>` is the 1-based index in `AvlFault::ALL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvlFault {
    None,
    /// amm_ready (and the early ready) high before calibration completes.
    CalEarly,
    /// local_cal_fail high together with local_cal_success.
    CalBoth,
    /// amm_early_ready is the current amm_ready (not one cycle early).
    EarlyLate,
    /// One spurious readdatavalid pulse whenever the port has been idle for a few cycles.
    ExtraValid,
    /// Two read bursts of equal length are answered in swapped order.
    OrdSwap,
    /// byteenable ignored: the whole word is written.
    BeIgnored,
    /// One bit of every returned word flipped.
    DataFlip,
    /// The words of a write burst are stored at the address of the cycle they were accepted in instead of the captured burst address + beat.
    AddrRelatch,
}

impl AvlFault {
    pub const ALL: &'static [AvlFault] = &[
        AvlFault::CalEarly,
        AvlFault::CalBoth,
        AvlFault::EarlyLate,
        AvlFault::ExtraValid,
        AvlFault::OrdSwap,
        AvlFault::BeIgnored,
        AvlFault::DataFlip,
        AvlFault::AddrRelatch,
    ];
    pub fn from_index(n: usize) -> AvlFault {
        if n == 0 { AvlFault::None } else { AvlFault::ALL[n - 1] }
    }
    pub fn index(self) -> usize {
        AvlFault::ALL.iter().position(|f| *f == self).map_or(0, |i| i + 1)
    }
    pub fn rule(self) -> Option<AvlRule> {
        Some(match self {
            AvlFault::None => return None,
            AvlFault::CalEarly => AvlRule::Cal,
            AvlFault::CalBoth => AvlRule::CalExcl,
            AvlFault::EarlyLate => AvlRule::Early,
            AvlFault::ExtraValid => AvlRule::Rval,
            AvlFault::OrdSwap => AvlRule::Ord,
            AvlFault::BeIgnored => AvlRule::Be,
            AvlFault::DataFlip | AvlFault::AddrRelatch => AvlRule::Data,
        })
    }
}

/// Master faults: the bench / testbench breaks exactly one `M` rule; the numbering of `+MFAULT=<n>` is the 1-based index in `AvlMFault::ALL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvlMFault {
    None,
    /// The first command is withdrawn while amm_ready is low.
    HoldDrop,
    /// A command with burstcount 0.
    BcntZero,
    /// amm_read and amm_write high together.
    BothRw,
    /// A read command in the middle of a write burst.
    ReadInWrite,
    /// An odd word address (only without data masking).
    OddAddr,
    /// A write with a partial byteenable (only without data masking).
    PartialNoDm,
    /// A write with the byteenable 0x0f0f_0f0f (lanes not contiguous).
    BeGap,
    /// amm_beginbursttransfer high for two cycles.
    BbtLong,
}

impl AvlMFault {
    pub const ALL: &'static [AvlMFault] = &[
        AvlMFault::HoldDrop,
        AvlMFault::BcntZero,
        AvlMFault::BothRw,
        AvlMFault::ReadInWrite,
        AvlMFault::OddAddr,
        AvlMFault::PartialNoDm,
        AvlMFault::BeGap,
        AvlMFault::BbtLong,
    ];
    pub fn from_index(n: usize) -> AvlMFault {
        if n == 0 { AvlMFault::None } else { AvlMFault::ALL[n - 1] }
    }
    pub fn rule(self) -> Option<AvlRule> {
        Some(match self {
            AvlMFault::None => return None,
            AvlMFault::HoldDrop => AvlRule::Hold,
            AvlMFault::BcntZero => AvlRule::Bcnt,
            AvlMFault::BothRw => AvlRule::Rw,
            AvlMFault::ReadInWrite => AvlRule::Wrb,
            AvlMFault::OddAddr => AvlRule::Align,
            AvlMFault::PartialNoDm => AvlRule::Dm,
            AvlMFault::BeGap => AvlRule::BeAdj,
            AvlMFault::BbtLong => AvlRule::Bbt,
        })
    }
    /// The master faults that only exist on a configuration without data masking.
    pub fn needs_no_dm(self) -> bool {
        matches!(self, AvlMFault::OddAddr | AvlMFault::PartialNoDm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_unique_and_cited() {
        let mut ids: Vec<_> = AvlRule::ALL.iter().map(|r| r.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), AvlRule::ALL.len());
        for r in AvlRule::ALL {
            let i = r.info();
            assert!(!i.clause.is_empty() && !i.since.is_empty() && !i.limit.is_empty());
        }
    }
}
