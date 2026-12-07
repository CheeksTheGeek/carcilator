// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD79-3F 3.3.1 step 3: "a NOP or Deselect command must be registered (with tIS set up time to clock) before CKE goes high". A controller that idles its command bus
//! with NOP (CS# low, RAS# / CAS# / WE# high) is as legal as one that idles with DES; the check accepted only DES until the open DDR3 controller
//! ultraembedded/core_ddr3_controller (docs/ref/oss-ue-ddr3.md) was run against the model.
mod common;
use common::*;
use ddr3::{Density, Rule, Width};
use std::collections::BTreeSet;

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

#[test]
fn nop_at_the_cke_high_edge_is_legal() {
    for nop in [false, true] {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        h.init_with(&MrSetup::default(), &InitKnobs { nop_at_cke: nop, ..InitKnobs::default() });
        h.des(2);
        assert_eq!(h.rules(), set(&[]), "nop_at_cke = {nop}: {}", h.fmt_viol());
    }
}
