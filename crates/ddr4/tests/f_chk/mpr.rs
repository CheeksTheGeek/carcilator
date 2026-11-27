// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the MPR rules (JESD79-4C §4.10): tMPRR, tWR_MPR, MPR(usage) and tCCD_L between reads of pages 1-3.

use crate::common::feat::*;
use crate::common::*;
use ddr4::{Density, Rule, Width};

fn mpr_h() -> Harness {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup {
        bl: 0,
        ..MrSetup::default()
    });
    h
}

fn enter(h: &mut Harness, page: u32) {
    h.mrs_set(3, |op| set(op, 3, "MPR Page", page) | 1 << 2);
}

fn mrd(bg: u32, loc: u32, col: u32) -> Cmd {
    Cmd::Rd {
        bg,
        ba: loc,
        col,
        ap: false,
        bc4: None,
    }
}

pub fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // The MRS leaving MPR mode must come tMPRR (1 nCK) after the end of the read burst; one clock earlier the burst is
    // still on the bus, which the core reports as STATE as well.
    case!(Rule::tMPRR, &[Rule::state], |bad| {
        let mut h = mpr_h();
        enter(&mut h, 0);
        let c = h.tick_ex(mrd(0, 0, 0), Ex::default());
        let end = c + h.dev.latency().rl() as u64 + 4;
        let need = h.dev.timings().t("tMPRR").nck as u64;
        let op = h.dev.mode_registers().op[3] & !(1 << 2);
        h.at_cycle_x(
            end + need - bad as u64,
            Cmd::Mrs { mr: 3, op },
            Ex::default(),
        );
        h.des_x(40);
        h
    });
    case!(Rule::tWR_MPR, &[], |bad| {
        let mut h = mpr_h();
        enter(&mut h, 0);
        let c = h.tick_ex(
            Cmd::Wr {
                bg: 0,
                ba: 1,
                col: 0x5a,
                ap: false,
                bc4: None,
            },
            Ex::default(),
        );
        let need = h.dev.timings().t_lat("tWR_MPR", h.dev.latency()).nck as u64;
        h.at_cycle_x(c + need - bad as u64, mrd(0, 1, 0), Ex::default());
        h.des_x(40);
        h
    });
    case!(Rule::mpr_usage, &[], |bad| {
        let mut h = mpr_h();
        enter(&mut h, 0);
        h.tick_ex(mrd(0, 0, bad as u32), Ex::default());
        h.des_x(40);
        h
    });
    v
}

/// tCCD_L (not tCCD_S) between reads of pages 1-3; page 0 may use tCCD_S.
pub fn extended_cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    case!(Rule::tCCD_L, &[], |bad| {
        let mut h = mpr_h();
        enter(&mut h, 1);
        let c = h.tick_ex(mrd(0, 0, 0), Ex::default());
        let need = h.dev.timings().t("tCCD_L").nck as u64;
        h.at_cycle_x(c + need - bad as u64, mrd(1, 0, 0), Ex::default());
        h.des_x(40);
        h
    });
    v
}

/// Page 0 reads at tCCD_S across bank groups are legal.
pub fn page0_tccd_s_is_clean() -> Harness {
    let mut h = mpr_h();
    enter(&mut h, 0);
    let c = h.tick_ex(mrd(0, 0, 0), Ex::default());
    let s = h.dev.timings().t("tCCD_S").nck as u64;
    h.at_cycle_x(c + s, mrd(1, 1, 0), Ex::default());
    h.des_x(40);
    h
}
