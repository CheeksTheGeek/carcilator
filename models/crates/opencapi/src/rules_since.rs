// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Revision history of the DL rules. The DL specification on disk is one document, version 2.0 (9 July 2020), that covers the categories DL 3.0, DL 3.1 and DL 4.0:
//! "DL 3.0" means present in all categories, "DL 3.1" means introduced with the DL 3.1 category. The document's own revision log lists two changes against the initial
//! version 2.0 release: section 2.6 (endpoint link speed discovery) and section 5.1 (DL idle flit) were revised on 9 July 2020.

use crate::rules::Rule;

impl Rule {
    /// The first DL category that has the rule.
    pub fn since(self) -> &'static str {
        match self {
            Rule::ShortFlit | Rule::ShortPrefix | Rule::PmCode | Rule::PmSeq | Rule::Recal | Rule::PmDead | Rule::PmInit | Rule::PmEcho | Rule::RecalSeq | Rule::RecalLane | Rule::PmRecalExcl => "DL 3.1",
            _ => "DL 3.0",
        }
    }

    /// What differs between categories (empty when nothing is recorded).
    pub fn changed(self) -> &'static str {
        match self {
            Rule::AckSeq => "DL 3.0 / 4.0: 16-bit sequence numbers, acknowledge sequence number = last sequence number received (5.2.13); DL 3.1: 12-bit, = next sequence number required (5.2.17)",
            Rule::ReplayLast | Rule::ReplayStartSeq => "DL 3.0 / 4.0 text (5.2.12) is garbled; DL 3.1 text (5.2.15): penultimate and last replay flit carry the same starting sequence number; widths 16 / 12 bit",
            Rule::Stall | Rule::RunLen => "DL 3.1: idle and replay flits gain Recal Info (22:21) and the power management message; DL 2.0 revision 9 July 2020 revised the idle flit text (5.1)",
            Rule::DeskewFields => "DL 3.0 / 4.0 (Table 2-5): x8 capable, half width degraded capable, TX lane ordering; DL 3.1 (Table 2-6): adds x4 OL capable and power management capable, drops lane ordering",
            Rule::GoodLane => "DL 3.0 (Table 2-3): bits 3:0 = odd / even lanes trained, lane 1, lane 0; DL 3.1 / 4.0 (Table 2-4): bit 4 x4 OL capable, bits 3:2 inside / outside lanes trained",
            Rule::Version => "Table 8-2: versions 0 .. 6 (DL 3.0 / 4.0), 8 .. 10 (DL 3.1)",
            Rule::PatTime => "DL 2.0 revision 9 July 2020 revised section 2.6 (endpoint link speed discovery); DL 3.1 adds the alternative training step (2.5, not modelled)",
            Rule::ShortFlit | Rule::ShortPrefix => "DL 3.1: 16-byte short idle flits (4.7.1); versions 6, 8, 9 of Table 8-1",
            Rule::Recal | Rule::PmCode | Rule::PmSeq => "DL 3.1: dynamic lane power down and recalibration (7)",
            Rule::PmDead | Rule::PmInit | Rule::PmEcho | Rule::RecalSeq | Rule::RecalLane | Rule::PmRecalExcl => "DL 3.1: the procedures of 7.1 .. 7.3 (revision 1 only; the other categories have no power management)",
            Rule::Ts1Exit => "DL 3.1 after a wake (7.1 step 12): two matching deskew markers are enough; otherwise eight",
            _ => "",
        }
    }
}
