// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the ODT rules (JESD79-4C §5, §3.4.1, §4.7): ODTH, ODT(MRS), ODT(low), ODT(power-down).

use crate::common::feat::*;
use crate::common::*;
use ddr4::{Bits, Density, Rule, Width};

fn odt_h(buffer_off: bool) -> Harness {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.mrs_set(1, |op| set(op, 1, "RTT_NOM", 2));
    h.mrs_set(5, |op| set(op, 5, "RTT_PARK", 3) | (buffer_off as u32) << 5);
    h.assert_clean();
    h
}

fn dodtl(h: &Harness) -> u64 {
    (h.dev.latency().wl() - 2) as u64
}

/// ODT high at cycle `at` for `n` clocks, low again after.
fn odt_pulse(h: &mut Harness, at: u64, n: u64) {
    h.at_cycle_x(at, Cmd::Des, Ex::odt(true));
    h.until_x(at + n);
    h.tick_ex(Cmd::Des, Ex::odt(false));
}

pub fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // ODT high for at least ODTH4 = 4 clocks (1 tCK preamble).
    case!(Rule::odth, &[], |bad| {
        let mut h = odt_h(false);
        let c = h.dev.cycle() + 1;
        odt_pulse(&mut h, c, 4 - bad as u64);
        h.des_x(30);
        h
    });
    // MRS changing RTT_NOM: ODT low for DODTLoff + 1 clocks before it.
    case!(Rule::odt_mrs, &[], |bad| {
        let mut h = odt_h(false);
        let c0 = h.dev.cycle() + 1;
        odt_pulse(&mut h, c0, 4);
        let last_high = c0 + 3;
        let m = last_high + dodtl(&h) + 2 - bad as u64;
        let op = set(h.dev.mode_registers().op[1], 1, "RTT_NOM", 3);
        h.at_cycle_x(m, Cmd::Mrs { mr: 1, op }, Ex::default());
        h.des_x(40);
        h
    });
    // ODT may be asserted tMOD after the write-leveling entry MRS.
    case!(Rule::odt_low, &[], |bad| {
        let mut h = odt_h(false);
        let op = h.dev.mode_registers().op[1] | 1 << 7;
        let e = h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
        let need = h.dev.timings().t("tMOD").nck as u64;
        odt_pulse(&mut h, e + need - bad as u64, 5);
        h.des_x(30);
        h
    });
    // ODT must keep driven for tCPDED after power-down entry in buffer-disabled mode.
    case!(Rule::odt_pd, &[], |bad| {
        let mut h = odt_h(true);
        h.cke = false;
        let p = h.tick_ex(Cmd::Des, Ex::default());
        let n = h.dev.timings().t("tCPDED").nck as u64;
        h.until_x(p + n + 1 - bad as u64);
        h.tick_ex(
            Cmd::Des,
            Ex {
                odt: Some(Bits::x(1)),
                ..Ex::default()
            },
        );
        h.des_x(3);
        h
    });
    v
}

/// The other ODT(low) situations and the pre-entry window of ODT(power-down).
pub fn extended_cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    case!(Rule::odt_low, &[], |bad| {
        // tXSDLL after self-refresh exit.
        let mut h = odt_h(false);
        h.cke = false;
        let e = h.tick_ex(Cmd::Ref { bg0: false }, Ex::default());
        h.until_x(e + 14);
        h.cke = true;
        let x = h.tick_ex(Cmd::Des, Ex::default());
        let need = h.dev.timings().t("tXSDLL").nck as u64;
        odt_pulse(&mut h, x + need - bad as u64, 5);
        h.des_x(10);
        h
    });
    case!(Rule::odt_low, &[], |bad| {
        // ZQ calibration (Fig 27 note: ODT held low).
        let mut h = odt_h(false);
        let z = h.tick_ex(Cmd::Zqcs, Ex::default());
        let need = h.dev.timings().t("tZQCS").nck as u64;
        odt_pulse(&mut h, z + need - bad as u64, 5);
        h.des_x(10);
        h
    });
    case!(Rule::odt_low, &[], |bad| {
        // Held low until tXP after power-down exit in buffer-disabled mode.
        let mut h = odt_h(true);
        h.cke = false;
        h.tick_ex(Cmd::Des, Ex::default());
        h.des_x(10);
        h.cke = true;
        let x = h.tick_ex(Cmd::Des, Ex::default());
        let need = h.dev.timings().t("tXP").nck as u64;
        odt_pulse(&mut h, x + need - bad as u64, 5);
        h.des_x(10);
        h
    });
    // ODT must be driven (not floating) from tANPD = WL - 1 before PDE (a float before PDE is also X on ODT).
    case!(Rule::odt_pd, &[Rule::x_cmd], |bad| {
        let mut h = odt_h(true);
        let anpd = (h.dev.latency().wl() - 1) as u64;
        let p = h.dev.cycle() + anpd + 4;
        if bad {
            h.at_cycle_x(
                p - anpd,
                Cmd::Des,
                Ex {
                    odt: Some(Bits::x(1)),
                    ..Ex::default()
                },
            );
            h.tick_ex(Cmd::Des, Ex::odt(false));
        }
        h.until_x(p);
        h.cke = false;
        h.tick_ex(Cmd::Des, Ex::default());
        h.des_x(3);
        h
    });
    v
}
