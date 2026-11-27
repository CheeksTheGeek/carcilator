// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundary pairs for feature limits that the mutation run (docs/ref/ddr4/mutation-report.md) found unpinned by
//! `f_chk.rs`: the VrefDQ 150 ns limits to the picosecond (at tCK = 625 ps, 150 ns is 240 clocks exactly, so the
//! positive sits exactly on the limit and the negative moves the last clock edge by one ps), ODTH8 and the tANPD
//! window of ODT(power-down).

mod common;
use common::feat::*;
use common::*;
use ddr4::{Bits, Density, Rule, Width};

const N150: u64 = 240;

fn ready() -> (Harness, u32) {
    let mut h = Harness::with_features_at(Width::X8, Density::Gb8, "DDR4-3200AA", 625);
    h.init(&MrSetup::default());
    assert_eq!(h.tck * N150, 150_000);
    let base = h.dev.mode_registers().op[6] & !0xff;
    (h, base)
}

fn mr6(h: &mut Harness, op: u32) -> u64 {
    h.tick_ex(Cmd::Mrs { mr: 6, op }, Ex::default())
}

/// The next command is at cycle `cycle`, its clock edge `delta` ps off the lattice (`delta` = -1 when `bad`).
fn shift_to(h: &mut Harness, cycle: u64, bad: bool) {
    h.until_x(cycle - 1);
    if bad {
        h.shape_override = Some((h.tck - 1, h.tck / 2));
    }
    h.tick_ex(Cmd::Des, Ex::default());
}

fn odt_h(buffer_off: bool) -> Harness {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.mrs_set(1, |op| set(op, 1, "RTT_NOM", 2));
    h.mrs_set(5, |op| set(op, 5, "RTT_PARK", 3) | (buffer_off as u32) << 5);
    h.assert_clean();
    h
}

fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    case!(Rule::tVREFDQE, &[], |bad| {
        let (mut h, b) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        shift_to(&mut h, c + N150, bad);
        mr6(&mut h, b | 1 << 7 | 5);
        h.des_x(10);
        h
    });
    case!(Rule::tVREFDQX, &[], |bad| {
        let (mut h, b) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        h.until_x(c + N150);
        let c1 = mr6(&mut h, b | 1 << 7 | 5);
        h.until_x(c1 + N150);
        let x = mr6(&mut h, b);
        shift_to(&mut h, x + N150, bad);
        h.tick_ex(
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
    case!(Rule::vref_time, &[], |bad| {
        let (mut h, b) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        h.until_x(c + N150);
        let c1 = mr6(&mut h, b | 1 << 7 | 5);
        shift_to(&mut h, c1 + N150, bad);
        mr6(&mut h, b);
        h.des_x(N150 + 2);
        h
    });
    v
}

#[test]
fn vrefdq_150ns_limits_to_the_ps() {
    run_fchk(&cases());
}

#[test]
fn vrefdq_150ns_limits_to_the_ps_under_eval_stress() {
    set_stress(true);
    run_fchk(&cases());
    set_stress(false);
}

/// ODTH8: with a BL8 write inside the ODT pulse the pulse lasts 6 clocks from the write command (ODTH4 = 4 clocks from
/// the ODT edge is `f_chk`).
#[test]
fn odth8_after_a_bl8_write() {
    for bad in [false, true] {
        let mut h = odt_h(false);
        let a = h.tick_ex(
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
            Ex::default(),
        );
        h.until_x(a + h.dev.timings().core.trcd.nck as u64);
        let c = h.dev.cycle() + 1;
        h.at_cycle_x(c, Cmd::Des, Ex::odt(true));
        let wc = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
            &[1, 2, 3, 4, 5, 6, 7, 8],
            &WriteOpts::default(),
        );
        assert_eq!(wc, c + 1);
        h.until_x(wc + 6 - bad as u64);
        h.tick_ex(Cmd::Des, Ex::odt(false));
        h.des_x(40);
        let want: std::collections::BTreeSet<Rule> = if bad {
            [Rule::odth].into_iter().collect()
        } else {
            Default::default()
        };
        assert_eq!(h.rules(), want, "bad {bad}: {}", h.fmt_viol());
    }
}

/// tANPD = WL - 1: ODT must be driven from WL - 1 clocks before PDE (buffer-disabled power-down). A float one clock
/// earlier is outside the window (reported as ODT X only); the window edge itself is ODT(power-down) as well.
#[test]
fn odt_pd_window_is_wl_minus_1() {
    for bad in [false, true] {
        let mut h = odt_h(true);
        let anpd = (h.dev.latency().wl() - 1) as u64;
        let p = h.dev.cycle() + anpd + 6;
        h.at_cycle_x(
            p - anpd - !bad as u64,
            Cmd::Des,
            Ex {
                odt: Some(Bits::x(1)),
                ..Ex::default()
            },
        );
        h.tick_ex(Cmd::Des, Ex::odt(false));
        h.until_x(p);
        h.cke = false;
        h.tick_ex(Cmd::Des, Ex::default());
        h.des_x(3);
        let want: std::collections::BTreeSet<Rule> = if bad {
            [Rule::x_cmd, Rule::odt_pd].into_iter().collect()
        } else {
            [Rule::x_cmd].into_iter().collect()
        };
        assert_eq!(h.rules(), want, "bad {bad}: {}", h.fmt_viol());
    }
}

/// ODT(low) during ZQ calibration: ODT may be high again tZQinit (first ZQCL, during initialization) / tZQoper (later
/// ZQCL) after the command; `f_chk` pins tZQCS only.
#[test]
fn odt_is_low_during_zqcl_calibration() {
    for first in [true, false] {
        for bad in [false, true] {
            let mut h;
            let (z, name) = if first {
                h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
                let z = h.init_with(
                    &MrSetup::default(),
                    &InitKnobs {
                        stop_at_zqcl: true,
                        ..InitKnobs::default()
                    },
                );
                (z, "tZQinit")
            } else {
                h = odt_h(false);
                (h.tick_ex(Cmd::Zqcl, Ex::default()), "tZQoper")
            };
            let need = h.dev.timings().t(name).nck as u64;
            let at = z + need - bad as u64;
            h.at_cycle_x(at, Cmd::Des, Ex::odt(true));
            h.des_x(5);
            h.tick_ex(Cmd::Des, Ex::odt(false));
            h.des_x(10);
            let odt_low: std::collections::BTreeSet<Rule> = [Rule::odt_low].into_iter().collect();
            let got = h.rules();
            if bad {
                assert!(got.is_superset(&odt_low), "{name}: {}", h.fmt_viol());
            } else {
                assert!(!got.contains(&Rule::odt_low), "{name}: {}", h.fmt_viol());
            }
        }
    }
}

fn par_h() -> Harness {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.mrs_set(5, |op| set(op, 5, "C/A Parity Latency", 2));
    h.assert_clean();
    h
}

/// tCKSRE_PAR: after the core's tCKSRE window the clock must stay inside tCK(abs) for PL more clocks; a period at the
/// tJIT(per)_tot limit is good, one ps outside it is not (the first clock after the core window is probed).
#[test]
fn tcksre_par_uses_the_tck_abs_limits_to_the_ps() {
    for max_side in [true, false] {
        for bad in [false, true] {
            let mut h = par_h();
            h.cke = false;
            let e = h.tick_ex(Cmd::Ref { bg0: false }, Ex::default());
            let core = h.dev.timings().t("tCKSRE").nck as u64;
            let n = h.dev.timings().t_lat("tCKSRE_PAR", h.dev.latency()).nck as u64;
            assert!(n > core);
            let p = h.dev.timings().param("tJIT(per)_tot").unwrap();
            let (jmin, jmax) = (p.min.time().unwrap().ps, p.max.time().unwrap().ps);
            let delta = if max_side {
                jmax + bad as i64
            } else {
                jmin - bad as i64
            };
            let period = (h.tck as i64 + delta) as u64;
            h.until_x(e + core);
            h.shape_override = Some((period, period / 2));
            h.tick_ex(Cmd::Des, Ex::default());
            h.tick_ex(Cmd::Des, Ex::default());
            h.des_x(3);
            let r = h.rules();
            assert_eq!(
                r.contains(&Rule::tCKSRE_PAR),
                bad,
                "max {max_side}: {}",
                h.fmt_viol()
            );
        }
    }
}

/// The PL extensions start where the core rule ends: MRS to MRS at exactly tMRD after the CA-parity-latency MRS, and
/// SRX at exactly tCKESR after SRE, are legal for the core but short of tMRD_PAR / tCKESR_PAR.
#[test]
fn pl_extensions_begin_at_the_core_limits() {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    // The parity-latency MRS also sets the persistent-mode bit (A9), so it is not exempt from the core tMRD / tMOD.
    let op = set(h.dev.mode_registers().op[5], 5, "C/A Parity Latency", 2) | 1 << 9;
    let m = h.tick_ex(Cmd::Mrs { mr: 5, op }, Ex::default());
    let tmrd = h.dev.timings().t("tMRD").nck as u64;
    let op1 = h.dev.mode_registers().op[1];
    h.at_cycle_x(m + tmrd, Cmd::Mrs { mr: 1, op: op1 }, Ex::default());
    h.des_x(40);
    assert_eq!(h.rules(), [Rule::tMRD].into(), "{}", h.fmt_viol());

    let mut h = par_h();
    h.cke = false;
    let e = h.tick_ex(Cmd::Ref { bg0: false }, Ex::default());
    let base = h.dev.timings().t("tCKESR").nck as u64;
    h.until_x(e + base);
    h.cke = true;
    h.tick_ex(Cmd::Des, Ex::default());
    h.des_x(20);
    assert!(h.rules().contains(&Rule::tCKESR_PAR), "{}", h.fmt_viol());
}

/// Write leveling with ODT (Fig 16 note 8): the model counts an ODT level toward the DQS wait only when it is sampled at
/// least tMOD after the entry MRS. At 625 ps tMOD is exactly 24 clocks (15 000 ps): an ODT edge exactly on the limit
/// counts, one 1 ps earlier it does not (the next edge, a clock later, counts instead).
#[test]
fn write_leveling_odt_counts_from_tmod_to_the_ps() {
    for early in [false, true] {
        let mut h = Harness::with_features_at(Width::X8, Density::Gb8, "DDR4-3200AA", 625);
        h.init(&MrSetup::default());
        h.mrs_set(1, |op| set(op, 1, "RTT_NOM", 2));
        let c0 = h.dev.cycle() + 1;
        let op = h.dev.mode_registers().op[1] | 1 << 7;
        h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
        let tmod = h.dev.timings().t("tMOD");
        assert_eq!(tmod.ps, tmod.nck * 625);
        h.until_x(c0 + tmod.nck as u64 - 1);
        if early {
            h.shape_override = Some((h.tck - 1, h.tck / 2));
        }
        h.tick_ex(Cmd::Des, Ex::default());
        let t_odt = h.next_rise;
        h.tick_ex(Cmd::Des, Ex::odt(true));
        h.des_x(4);
        let tck = h.tck;
        let lon = (h.dev.latency().wl() - 2) as u64;
        let tadc = h.dev.timings().frac("tADC").1.unwrap() as u64;
        let ok_at = t_odt + lon * tck + (tadc * tck).div_ceil(1_000_000);
        // ODT stays high, so an ODT edge ignored for being 1 ps before tMOD is replaced by the next one, a clock later:
        // DQS half a clock after the first edge's limit passes only if that first edge counted.
        let t = ok_at + tck / 2;
        h.dqs_script(1, &[(t, Some(false)), (t + 30 * tck, None)]);
        h.des_x(lon + 50);
        let want: std::collections::BTreeSet<Rule> = if early {
            [Rule::tWLDQSEN].into_iter().collect()
        } else {
            Default::default()
        };
        assert_eq!(h.rules(), want, "early {early}: {}", h.fmt_viol());
    }
}

/// ODT may be driven high again tMOD after an MRS that changes RTT_NOM (JESD79-4C §3.4.1); `f_chk` pins the other half
/// of ODT(MRS) (ODT low DODTLoff + 1 before the MRS).
#[test]
fn odt_high_waits_tmod_after_an_rtt_nom_mrs() {
    for bad in [false, true] {
        let mut h = odt_h(false);
        let op = set(h.dev.mode_registers().op[1], 1, "RTT_NOM", 3);
        let m = h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
        let tmod = h.dev.timings().t("tMOD").nck as u64;
        h.at_cycle_x(m + tmod - bad as u64, Cmd::Des, Ex::odt(true));
        h.des_x(6);
        h.tick_ex(Cmd::Des, Ex::odt(false));
        h.des_x(20);
        assert_eq!(h.rules().contains(&Rule::odt_mrs), bad, "{}", h.fmt_viol());
    }
}

/// An MPR write needs tMPRR after the end of an MPR read burst, like the MRS that leaves MPR mode.
#[test]
fn mpr_write_waits_tmprr_after_a_read_burst() {
    for bad in [false, true] {
        let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
        h.init(&MrSetup {
            bl: 0,
            ..MrSetup::default()
        });
        h.mrs_set(3, |op| set(op, 3, "MPR Page", 0) | 1 << 2);
        let c = h.tick_ex(
            Cmd::Rd {
                bg: 0,
                ba: 0,
                col: 0,
                ap: false,
                bc4: None,
            },
            Ex::default(),
        );
        let end = c + h.dev.latency().rl() as u64 + 4;
        let need = h.dev.timings().t("tMPRR").nck as u64;
        h.at_cycle_x(
            end + need - bad as u64,
            Cmd::Wr {
                bg: 0,
                ba: 1,
                col: 0x5a,
                ap: false,
                bc4: None,
            },
            Ex::default(),
        );
        h.des_x(40);
        assert_eq!(h.rules().contains(&Rule::tMPRR), bad, "{}", h.fmt_viol());
    }
}
