// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The expectations of the `spec_rev` sweeps, written by hand from the clauses of the revisions and not generated: the first revision at
//! which a checker applies each rule that `spec_rev` switches. The sweeps of the checker crates compare a checker's output at every revision with
//! [`applies`] (not with the generated table [`crate::applies`]), and `the_oracle_agrees_with_the_history` compares the two, so that a change of
//! the history data is a failing test of the checkers and of the oracle, and a change of both together is a deliberate edit of two places.
//!
//! Rules of the PIPE interface specification and of the interface guides (Xilinx PG213, Intel Avalon-ST) are never switched by `spec_rev`: they
//! apply at every revision (first revision 1.0 here).

use crate::SpecRev::{self, *};

/// The first revision at which the checkers apply `id` (`V1_0` for a rule that is never switched, or that exists in every revision).
pub fn first_rev(id: &str) -> SpecRev {
    let num = |p: &str| id.strip_prefix(p).and_then(|r| r.get(..2)?.parse::<u32>().ok());
    // ---- lane checker: 128b/130b framing and equalization 3.0, Control SKP / Retimer / 16 GT/s 4.0, precoding / Enhanced Link Behavior 5.0
    if id.starts_with("PHY6-") {
        return V6_0;
    }
    if ["PHY-SYNC-", "PHY-BLK-", "PHY-EDS-", "PHY-TOK-", "PHY-OS-"].iter().any(|p| id.starts_with(p)) {
        return V3_0;
    }
    if id.starts_with("PHY-RT-") || id.starts_with("PHY-RTX-") {
        return V4_0;
    }
    if id.starts_with("PHY-RTF-") {
        return if id == "PHY-RTF-08" { V5_0 } else { V4_0 };
    }
    match id {
        "PHY-SDS-01" | "PHY-SKP-01" | "PHY-SKP-02" | "PHY-SKP-03" | "PHY-SKP-04" | "PHY-TS-01" | "PHY-TS-02" | "PHY-TS-03" | "PHY-EQ-01" | "PHY-CMP-01"
        | "PHY-CMP-02" | "PHY-CMP-03" | "PHY-CMP-04" | "PHY-CMP-05" => return V3_0,
        "PHY-SDS-02" | "PHY-SKP-05" | "PHY-TS-05" | "PHY-CMP-06" => return V4_0,
        "PHY-TS-04" | "PHY-LBK-05" | "PHY-LBK-06" | "PHY-LBK-07" | "PHY-LBK-08" => return V5_0,
        "PHY-LBK-02" | "PHY-LBK-03" | "PHY-LBK-04" | "PHY-CMP-08" => return V2_0,
        "PHY-LBK-01" | "PHY-SKP-06" | "PHY-SKP-07" | "PHY-SKP-08" | "PHY-EI-01" | "PHY-WID-01" | "PHY-CMP-07" => return V1_0,
        _ => {}
    }
    // ---- Flit Mode checker: Flit Mode is 6.0; the byte enable, ECRC and INTx rules have the text of the non-Flit TLP; the Data Link Feature
    // exchange rules (NG-01, 03, 04) are 4.0
    for p in ["TL-", "PL-", "DL-", "FC-", "LP-", "NG-"] {
        if let Some(k) = num(p) {
            return match (p, k) {
                ("TL-", 8..=10 | 26 | 27) => V1_0,
                // the contiguous Byte Enables rule is first written in Base 2.0
                ("TL-", 11) => V2_0,
                ("NG-", 2) => V6_0,
                ("NG-", _) => V4_0,
                _ => V6_0,
            };
        }
    }
    // ---- PIPE: never switched, except the Detect.Quiet timeout, a Base LTSSM rule observed at the pins (1.0: 64 ms)
    if id.starts_with("PIPE-") {
        // PIPE-POL-01 (Polling.Active timeout): Base 1.0 has no such timeout
        return if id == "PIPE-POL-01" { V2_0 } else { V1_0 };
    }
    // ---- CHK-TL (PG213): only the rules that quote the Base Specification are switched
    if let Some(r) = id.strip_prefix("CHK-TL:") {
        return match r {
            "IoCfgLength" | "IoCfgTcAttr" => V2_0,
            // the Completion header of Base 1.0 has no Byte Count and no Lower Address field (Figure 2-17): they are first written in 2.0
            "SplitByteCount" | "SplitLowerAddr" | "CplFirstByteCount" | "CplFirstLowerAddr" | "CplNoDataFields" => V2_0,
            // the contiguous Byte Enables rule is first written in 2.0
            "BeNotContiguous" => V2_0,
            "AtomicLength" | "AtomicAlign" => V3_0,
            _ => V1_0,
        };
    }
    // ---- Avalon-ST checkers
    if id.starts_with("PT-") || id.starts_with("RT-") || id.starts_with("FT-") || id.starts_with("GT-") {
        return match id {
            "PT-TL-03" | "RT-TL-03" | "PT-FL-01" | "RT-FL-01" | "FT-TL-03" | "FT-FL-01" | "GT-TL-03" | "GT-FL-03" => V2_0,
            // AtomicOp and TLP Prefix are 3.0; SR-IOV is a companion specification applied from 3.0 (the Base text of 4.0)
            "PT-TL-04" | "RT-TL-04" | "PT-FR-08" | "RT-FR-05" | "PT-FL-06" | "RT-FL-06" | "PT-VF-01" | "PT-VF-02" | "PT-VF-03" | "PT-VF-04" | "RT-VF-01"
            | "RT-VF-02" | "RT-VF-03" | "RT-VF-04" | "FT-TL-04" | "FT-FR-08" | "FT-FL-06" | "FT-VF-01" | "FT-VF-02" | "FT-VF-03" | "FT-VF-04" | "GT-TL-04" => V3_0,
            "PT-ID-05" | "PT-ID-06" | "PT-MP-01" | "RT-ID-04" | "RT-ID-05" | "RT-PT-01" | "FT-ID-05" | "FT-ID-06" | "FT-MP-01" => V4_0,
            // PTM (the PTM Extended Capability, its Control register's PTM Enable, the Master Time equation) is first in Base 4.0
            "RT-PT-02" | "RT-PT-04" => V4_0,
            _ => V1_0,
        };
    }
    // ---- configuration space
    match id {
        "CS-PM-01" | "CS-MSIX-01" | "CS-PCIE-07" | "CS-PCIE-08" | "CS-FLR-01" => V2_0,
        "CS-PCIE-05" | "CS-EXT-03" | "CS-SRIOV-01" | "CS-SRIOV-02" | "CS-SRIOV-03" => V3_0,
        _ => V1_0,
    }
}

/// Does the checker apply `id` at `rev`?
pub fn applies(id: &str, rev: SpecRev) -> bool {
    rev >= first_rev(id)
}
