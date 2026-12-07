// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the CA-parity rules (JESD79-4C §4.17): tPAR_ALERT_RSP, tCKESR_PAR, tCKSRE_PAR, and the PL-extended
//! forms of tMRD, tMOD and tXP (tMRD_PAR, tMOD_PAR, tXP_PAR), which are reported under the core rule names.

use crate::common::feat::*;
use crate::common::*;
use ddr4::{Density, Rule, Width};

fn par_h(bin: &str) -> Harness {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, bin);
    h.init(&MrSetup::default());
    let code = if Config::bin_tck_ps(bin).unwrap() >= 937 {
        1
    } else {
        2
    };
    h.mrs_set(5, |op| set(op, 5, "C/A Parity Latency", code));
    h.assert_clean();
    h
}

use ddr4::Config;

fn pl(h: &Harness) -> u64 {
    h.dev.latency().pl as u64
}

fn sr_entry(h: &mut Harness) -> u64 {
    h.cke = false;
    h.tick_ex(Cmd::Ref { bg0: false }, Ex::default())
}

pub fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    case!(Rule::ca_parity_error, &[], |bad| {
        let mut h = par_h("DDR4-2400R");
        let ex = if bad { Ex::bad_par() } else { Ex::default() };
        h.tick_ex(
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 9,
            },
            ex,
        );
        h.des_x(300);
        h
    });
    // Persistent mode: the controller must send DES within tPAR_ALERT_RSP of ALERT_n going low (commands in the window
    // are ignored; the errant frame itself is the expected parity error and is cleared).
    case!(Rule::tPAR_ALERT_RSP, &[], |bad| {
        let mut h = par_h("DDR4-2400R");
        h.mrs_set(5, |op| op | 1 << 9);
        let e = h.dev.cycle() + 1;
        h.tick_ex(
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 9,
            },
            Ex::bad_par(),
        );
        h.clear();
        let rsp = ddr4::features::max_time(h.dev.timings(), "tPAR_ALERT_RSP")
            .unwrap()
            .ps as u64;
        // ALERT_n goes low PL clocks after the error.
        let start = e + pl(&h);
        let k = rsp / h.tck + bad as u64;
        h.at_cycle_x(
            start + k,
            Cmd::Act {
                bg: 1,
                ba: 0,
                row: 2,
            },
            Ex::default(),
        );
        h.des_x(300);
        h
    });
    case!(Rule::tCKESR_PAR, &[], |bad| {
        let mut h = par_h("DDR4-2400R");
        let e = sr_entry(&mut h);
        let need = h.dev.timings().t_lat("tCKESR_PAR", h.dev.latency()).nck as u64;
        h.until_x(e + need - bad as u64);
        h.cke = true;
        h.tick_ex(Cmd::Des, Ex::default());
        h.des_x(20);
        h
    });
    case!(Rule::tCKSRE_PAR, &[], |bad| {
        let mut h = par_h("DDR4-2400R");
        let e = sr_entry(&mut h);
        let n = h.dev.timings().t_lat("tCKSRE_PAR", h.dev.latency()).nck as u64;
        // A bad clock period at edge e + n (inside) or e + n + 1 (outside).
        h.until_x(e + n + 1 - bad as u64);
        h.stop_clock(3 * h.tck);
        h.tick_ex(Cmd::Des, Ex::default());
        h.des_x(3);
        h
    });
    v
}

/// PL-extended recovery times, reported under tMRD / tMOD / tXP.
pub fn extended_cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    fn enable(h: &mut Harness) -> u64 {
        let op = set(h.dev.mode_registers().op[5], 5, "C/A Parity Latency", 2);
        h.tick_ex(Cmd::Mrs { mr: 5, op }, Ex::default())
    }
    case!(Rule::tMRD, &[], |bad| {
        let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
        h.init(&MrSetup::default());
        let m = enable(&mut h);
        let need = h.dev.timings().t("tMOD").nck as u64 + pl(&h);
        let op = h.dev.mode_registers().op[1];
        h.at_cycle_x(m + need - bad as u64, Cmd::Mrs { mr: 1, op }, Ex::default());
        h.des_x(40);
        h
    });
    case!(Rule::tMOD, &[], |bad| {
        let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
        h.init(&MrSetup::default());
        let m = enable(&mut h);
        let need = h.dev.timings().t("tMOD").nck as u64 + pl(&h);
        h.at_cycle_x(
            m + need - bad as u64,
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
            Ex::default(),
        );
        h.des_x(5);
        h
    });
    case!(Rule::tXP, &[], |bad| {
        let mut h = par_h("DDR4-2400R");
        h.cke = false;
        h.tick_ex(Cmd::Des, Ex::default());
        h.des_x(10);
        h.cke = true;
        let x = h.tick_ex(Cmd::Des, Ex::default());
        let need = h.dev.timings().t("tXP").nck as u64 + pl(&h);
        h.at_cycle_x(
            x + need - bad as u64,
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
            Ex::default(),
        );
        h.des_x(5);
        h
    });
    v
}
