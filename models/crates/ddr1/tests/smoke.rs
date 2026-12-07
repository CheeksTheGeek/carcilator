// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Smoke: initialization, one write and one read back.
mod common;
use common::*;
use ddr1::{Density, Width};

fn setup() -> MrSetup {
    MrSetup { cl_x2: 6, ..MrSetup::default() }
}

#[test]
fn init_is_clean_and_completes() {
    let h = Harness::ready(&setup(), Width::X8, Density::Gb1, "DDR400B", 7500);
    assert!(h.dev.init_complete());
    h.assert_clean();
}

#[test]
fn write_then_read_bl4() {
    let mut h = Harness::ready(&setup(), Width::X8, Density::Gb1, "DDR400B", 7500);
    let a = h.next_cycle() + 2;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 5 });
    let w = a + h.nck("tRCD");
    h.write(w, 0, 8, false, &[0x11, 0x22, 0x33, 0x44], &WriteOpts::new(7500));
    h.assert_clean();
    let r = w + 1 + 2 + h.nck("tWTR") + 2;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 8, ap: false });
    h.take_reads();
    h.des(20);
    let rd: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    h.assert_clean();
    assert!(rd.windows(4).any(|w| w == [0x11, 0x22, 0x33, 0x44]), "{rd:?}");
}
