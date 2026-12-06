// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault catalogue: every injected fault names the ONE rule that must catch it (and the cascade rules the written argument in
//! `docs/ref/xspi/README.md` allows). `tests/isolation.rs` builds each fault as a waveform and asserts exactly that set.

use crate::rules::Rule;

#[derive(Clone, Copy, Debug)]
pub struct FaultCase {
    pub name: &'static str,
    pub rule: Rule,
    /// Rules that may fire together with `rule` (written argument in the README), empty when the fault is isolated.
    pub cascade: &'static [Rule],
}

pub const FAULTS: &[FaultCase] = &[
    FaultCase { name: "period", rule: Rule::Period, cascade: &[] },
    FaultCase { name: "ck_high_last", rule: Rule::CkHigh, cascade: &[] },
    FaultCase { name: "ck_low", rule: Rule::CkLow, cascade: &[Rule::Dcd] },
    FaultCase { name: "dcd", rule: Rule::Dcd, cascade: &[] },
    FaultCase { name: "cs_edge_ck_high", rule: Rule::CsEdgeCkHigh, cascade: &[Rule::CkLCsH] },
    FaultCase { name: "ckl_csl", rule: Rule::CkLCsL, cascade: &[] },
    FaultCase { name: "csl_ckh", rule: Rule::CsLCkH, cascade: &[] },
    FaultCase { name: "ckl_csh", rule: Rule::CkLCsH, cascade: &[] },
    FaultCase { name: "csh_ckh", rule: Rule::CsHCkH, cascade: &[] },
    FaultCase { name: "dsl_csh", rule: Rule::DsLCsH, cascade: &[] },
    FaultCase { name: "csh_dst", rule: Rule::CsHDsT, cascade: &[] },
    FaultCase { name: "ds_drive_cs_high", rule: Rule::DsDrvCsHigh, cascade: &[] },
    FaultCase { name: "dst_csl", rule: Rule::DsTCsL, cascade: &[] },
    FaultCase { name: "setup", rule: Rule::Setup, cascade: &[] },
    FaultCase { name: "hold", rule: Rule::Hold, cascade: &[] },
    FaultCase { name: "io_contention", rule: Rule::IoContention, cascade: &[] },
    FaultCase { name: "ds_contention", rule: Rule::DsContention, cascade: &[] },
    FaultCase { name: "rq", rule: Rule::Rq, cascade: &[] },
    FaultCase { name: "rqh", rule: Rule::Rqh, cascade: &[] },
    FaultCase { name: "ds_high_last", rule: Rule::DsHigh, cascade: &[] },
    FaultCase { name: "ds_low", rule: Rule::DsLow, cascade: &[Rule::DsDcd] },
    FaultCase { name: "ds_dcd", rule: Rule::DsDcd, cascade: &[] },
    FaultCase { name: "ext_mismatch", rule: Rule::ExtMismatch, cascade: &[] },
    FaultCase { name: "no_data", rule: Rule::NoData, cascade: &[] },
    FaultCase { name: "addr_lsb", rule: Rule::AddrLsb, cascade: &[] },
    FaultCase { name: "no_wren", rule: Rule::NoWren, cascade: &[] },
    FaultCase { name: "p2_ext_bits", rule: Rule::P2ExtBits, cascade: &[] },
    FaultCase { name: "p2_reserved", rule: Rule::P2Reserved, cascade: &[] },
    FaultCase { name: "sfdp_align", rule: Rule::SfdpAlign, cascade: &[] },
    FaultCase { name: "trunc_cmd", rule: Rule::TruncCmd, cascade: &[] },
];
