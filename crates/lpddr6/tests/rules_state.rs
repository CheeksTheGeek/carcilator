// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR6 (mode registers, power states, CK / WCK sync, initialization, training, PRAC): a negative and an at-limit / legal positive run per rule.
mod common;
use common::*;
use lpddr6::{Bits, Cmd, Options, Rule};

/// Run `bad` (the rule must be reported) and `good` (no violation at all) at three rates after a boot.
fn state(rule: Rule, aon: bool, bad: impl Fn(&mut Tb, u64) -> u64, good: impl Fn(&mut Tb, u64) -> u64) {
    state_opt(rule, aon, Tb::opt(), bad, good)
}
fn state_opt(rule: Rule, aon: bool, opt: Options, bad: impl Fn(&mut Tb, u64) -> u64, good: impl Fn(&mut Tb, u64) -> u64) {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot_mode(tck, band, 16, opt.clone(), aon);
            let b = (t.cur + 4) & !1;
            let end = if neg { bad(&mut t, b) } else { good(&mut t, b) };
            t.run_to(end + 200);
            if neg {
                assert!(t.rules().contains(&rule), "{rule:?} at {tck} ps: not reported: {:?}", t.viol);
            } else {
                assert!(t.viol.is_empty(), "{rule:?} at {tck} ps: legal run flagged: {:?}", t.viol);
            }
        }
    }
}

fn ns(t: &Tb, x: f64) -> i64 {
    t.dev.config().ns_to_nck(x)
}

// ------------------------------------------------------------------------------------------------ mode registers
#[test]
fn t_mrd() {
    check(Rule::tMRD, |t| ns(t, 14.0).max(4), |t, b, g| {
        t.mrw(b, 32, 0x11);
        t.mrw(b + 2 + g, 32, 0x22);
        b + g + 4
    });
}
#[test]
fn t_mrw() {
    check(Rule::tMRW, |t| ns(t, 10.0).max(4), |t, b, g| {
        t.mrw(b, 32, 0x11);
        t.act(b + 2 + g, 0, 1);
        b + g + 6
    });
}
#[test]
fn t_mrr() {
    check_min(Rule::tMRR, 2, |_| 12, |t, b, g| {
        t.mrr(b, 2);
        t.act(b + g, 0, 1);
        b + g + 4
    });
}
#[test]
fn mr_reserved() {
    state(Rule::mr_reserved, true, |t, b| { t.mrw(b, 0, 1); b }, |t, b| { t.mrw(b, 32, 1); b });
}
#[test]
fn mr_band() {
    state(Rule::mr_band, true, |t, b| { let v = t.band + 1; t.mrw(b, 1, v); b }, |t, b| { let v = t.band; t.mrw(b, 1, v); b });
}
#[test]
fn mr_tbd_band() {
    state(Rule::mr_tbd_band, true, |t, b| { t.mrw(b, 1, 14); b }, |t, b| { let v = t.band; t.mrw(b, 1, v); b });
}
#[test]
fn mr_combination() {
    state(Rule::mr_combination, true, |t, b| { t.mrw(b, 3, 0x01); t.mrw(b + 40, 23, 0x04); b + 40 }, |t, b| { t.mrw(b, 3, 0x01); b });
}
#[test]
fn t_vrcg() {
    check_min(Rule::tVRCG, 4, |t| ns(t, 150.0), |t, b, g| {
        t.mrw(b, 13, 0x08);
        t.act(b + 2 + g, 0, 1);
        b + g + 6
    });
}
#[test]
fn t_fc() {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let lim = ns(&t, 250.0);
            let (lo, hi) = lo_hi(lim);
            let b = (t.cur + 4) & !1;
            t.mrw(b, 13, 0x40);
            t.cmd(b + 4, Cmd::Nop);
            let g = if neg { lo } else { hi };
            t.act(b + 2 + g, 0, 1);
            t.run_to(b + g + 200);
            if neg {
                assert!(t.rules().contains(&Rule::tFC), "tFC at {tck}: {:?}", t.viol);
            } else {
                assert!(t.viol.is_empty(), "tFC at {tck}: {:?}", t.viol);
            }
        }
    }
}
#[test]
fn t_zqlat() {
    check_min(Rule::tZQLAT, 2, |t| ns(t, 30.0).max(4), |t, b, g| {
        t.cmd(b, Cmd::Mpc { op: 0x86 });
        t.act(b + g, 0, 1);
        b + g + 4
    });
}
#[test]
fn t_zqpd() {
    check(Rule::tZQPD, |_| 4, |t, b, g| {
        t.cmd(b, Cmd::Mpc { op: 0x86 });
        t.cmd(b + g, Cmd::Pde);
        b + g
    });
}
#[test]
fn t_mrwpd() {
    check(Rule::tMRWPD, |t| ns(t, 14.0).max(6), |t, b, g| {
        t.mrw(b, 32, 1);
        t.cmd(b + 2 + g, Cmd::Pde);
        b + g + 2
    });
}
#[test]
fn t_cmdpd() {
    check(Rule::tCMDPD, |t| ns(t, 1.75).max(4), |t, b, g| {
        t.cmd(b, Cmd::Mpc { op: 0x81 });
        t.cmd(b + g, Cmd::Pde);
        b + g
    });
}
#[test]
fn pde_pre() {
    check(Rule::PDE_pre, |t| { let n = t.tm().lat.nacu; n + ns(t, 1.75).max(4) }, |t, b, g| {
        t.pre(b, 1, false);
        t.cmd(b + g, Cmd::Pde);
        b + g
    });
}
#[test]
fn pde_read() {
    check(Rule::PDE_read, |t| {
        let m = t.tm();
        let (_, _, _, mx) = lpddr6::config::bl_n(t.band as usize, false);
        let c = t.dev.config().clone();
        m.lat.rl + c.ps_to_nck(1900) + mx + c.ps_to_nck(5 * c.tck_ps as i64 / 4)
    }, |t, b, g| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, false, false);
        t.cmd(r + g, Cmd::Pde);
        r + g
    });
}
#[test]
fn pde_write() {
    check(Rule::PDE_write, |t| {
        let m = t.tm();
        let (_, _, _, mx) = lpddr6::config::bl_n(t.band as usize, false);
        let c = t.dev.config().clone();
        m.lat.wl + c.ps_to_nck(900) + mx + m.lat.nwtp + m.lat.nacu
    }, |t, b, g| {
        let r = t.open_banks(b, &[0]);
        t.wr(r, 0, 0, false, false);
        t.cmd(r + g, Cmd::Pde);
        r + g
    });
}

// ------------------------------------------------------------------------------------------------ power down exit
/// PDE at `b`; CS rises `k` cycles later minus one UI (so it is high at the CK edge of the NOP), stays high `width_ps`; optional CK stop; then the
/// first command at `cmd_at` (cycles after the NOP). Returns (NOP cycle, CS rise time).
fn pd_exit(t: &mut Tb, b: u64, k: u64, width_ps: u64, ck_stop_to: Option<u64>) -> (u64, u64) {
    t.cmd(b, Cmd::Pde);
    let n = b + 1 + k;
    let rise = n * t.tck - t.ui;
    if let Some(rs) = ck_stop_to {
        t.stop_ck((b + 6) * t.tck, rs);
    }
    t.force_cs(rise, rise + width_ps, true);
    t.cmd(n, Cmd::Nop);
    (n, rise)
}
fn cycles_for(t: &Tb, ps: u64) -> u64 {
    ps.div_ceil(t.tck)
}
#[test]
fn t_cspd() {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            let lim_ps = 10_000 + tck as u64;
            let k = cycles_for(&t, lim_ps + t.ui) + if neg { 0 } else { 1 };
            let k = if neg { k - 2 } else { k };
            let (_, rise) = pd_exit(&mut t, b, k, 6000, None);
            let since = rise - (b + 1) * t.tck;
            assert_eq!(since < lim_ps, neg, "test geometry {since} vs {lim_ps}");
            t.run_to(b + k + 60);
            if neg {
                assert!(t.rules().contains(&Rule::tCSPD), "{tck}: {:?}", t.viol);
            } else {
                assert!(t.viol.is_empty(), "{tck}: {:?}", t.viol);
            }
        }
    }
}
#[test]
fn t_csl() {
    // CS rises 2 ns after the PDE command: CS has been low for less than tCSL (and tCSPD is violated too)
    for (tck, band) in RATES {
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let b = (t.cur + 4) & !1;
        pd_exit(&mut t, b, 1, 6000, None);
        t.run_to(b + 60);
        assert!(t.rules().contains(&Rule::tCSL), "{tck}: {:?}", t.viol);
    }
}
#[test]
fn t_csh() {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            let k = cycles_for(&t, 12_000 + t.ui) + 2;
            let w = if neg { 2 * t.ui } else { 3_000 + t.ui };
            pd_exit(&mut t, b, k, w, None);
            t.run_to(b + k + 60);
            if neg {
                assert!(t.rules().contains(&Rule::tCSH), "{tck}: {:?}", t.viol);
            } else {
                assert!(t.viol.is_empty(), "{tck}: {:?}", t.viol);
            }
        }
    }
}
#[test]
fn t_ckcsh() {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            let need = (1750u64).max(4 * tck as u64);
            let sncpre = 7000u64.max(4 * tck as u64);
            let rs = (b + 30) * t.tck;
            // the pulse starts `lead` after the CK restart; the NOP is the first CK edge after it (the first edge that samples CS high)
            let lead = if neg { need - 2 * t.ui } else { sncpre + t.ui };
            let rise = rs + lead;
            let n = rise / t.tck + 1;
            t.cmd(b, Cmd::Pde);
            t.stop_ck((b + 6) * t.tck, rs);
            t.force_cs(rise, (n * t.tck + t.ui).max(rise + 3_100), true);
            t.cmd(n, Cmd::Nop);
            t.run_to(n + 60);
            let got = t.rules().contains(&Rule::tCKCSH);
            assert_eq!(got, neg, "{tck}: {:?}", t.viol);
            if !neg {
                assert!(t.viol.is_empty(), "{tck}: {:?}", t.viol);
            }
        }
    }
}
#[test]
fn t_xp() {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            let k = cycles_for(&t, 12_000 + t.ui) + 2;
            let (n, rise) = pd_exit(&mut t, b, k, 3_500, None);
            let lim = (7000u64).max(4 * tck as u64);
            let tcksnc = 1 + ((cycles_for(&t, 3000) + 1) & !1);
            let mmin = n + ((tcksnc + 3) & !1);
            let m = if neg { mmin } else { mmin + (lim / tck as u64).div_ceil(2) * 2 };
            let el = m * t.tck - rise;
            if neg && el >= lim {
                continue; // at this rate the smallest legal spacing already exceeds tXP
            }
            t.act(m, 0, 1);
            t.run_to(m + 80);
            if neg {
                assert!(t.rules().contains(&Rule::tXP), "{tck}: {:?}", t.viol);
            } else {
                assert!(t.viol.is_empty(), "{tck}: {:?}", t.viol);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ self refresh
#[test]
fn t_sr() {
    check(Rule::tSR, |t| ns(t, 15.0).max(4), |t, b, g| {
        t.cmd(b, Cmd::Sre { pd: false });
        t.cmd(b + g, Cmd::Srx);
        b + g
    });
}
#[test]
fn t_xsr() {
    check(Rule::tXSR, |t| ns(t, t.dev.config().trfc_ab_ns().unwrap() as f64) + ns(t, 7.5).max(4), |t, b, g| {
        t.cmd(b, Cmd::Sre { pd: false });
        let x = b + ((ns(t, 15.0).max(4) as u64 + 5) & !1);
        t.cmd(x, Cmd::Srx);
        t.act(x + g, 0, 1);
        x + g + 4
    });
}
#[test]
fn t_srx_mr() {
    // MRW-2 is illegal until tXSR after SRX; MRR / MRW-1 are allowed after tSRX_MR (2 nCK = the next command slot)
    check_min(Rule::tSRX_MR, 4, |t| ns(t, t.dev.config().trfc_ab_ns().unwrap() as f64) + ns(t, 7.5).max(4), |t, b, g| {
        t.cmd(b, Cmd::Sre { pd: false });
        let x = b + ((ns(t, 15.0).max(4) as u64 + 5) & !1);
        t.cmd(x, Cmd::Srx);
        t.cmd(x + 2, Cmd::Mrw1 { ma: 32, bc: false });
        t.cmd(x + 2 + g - 2, Cmd::Mrw2 { op: 1 });
        x + g + 4
    });
}
#[test]
fn sr_cmd() {
    state(Rule::sr_cmd, true, |t, b| { t.cmd(b, Cmd::Sre { pd: false }); t.act(b + 6, 0, 1); b + 6 }, |t, b| {
        t.cmd(b, Cmd::Sre { pd: false });
        t.cmd(b + 6, Cmd::Mrr { ws: true, ma: 2, sc: 0 });
        let d = b + 7 + t.tm().lat.rl as u64;
        t.wck_window(d - 2, d + 8);
        b + 6
    });
}
#[test]
fn srx_extra_ref() {
    let go = |t: &mut Tb, b: u64, with_ref: bool| {
        let gap = (ns(t, 15.0).max(4) as u64 + 4) & !1;
        let tx = (ns(t, t.dev.config().trfc_ab_ns().unwrap() as f64) + ns(t, 7.5).max(4)) as u64 + 4;
        t.cmd(b, Cmd::Sre { pd: false });
        t.cmd(b + gap, Cmd::Srx);
        let mut at = (b + gap + tx + 2) & !1;
        if with_ref {
            t.refab(at);
            at += (ns(t, t.dev.config().trfc_ab_ns().unwrap() as f64) as u64 + 8) & !1;
        }
        t.cmd(at, Cmd::Sre { pd: false });
        at
    };
    state(Rule::srx_extra_ref, true, move |t, b| go(t, b, false), move |t, b| go(t, b, true));
}

// ------------------------------------------------------------------------------------------------ refresh bookkeeping
#[test]
fn ref_bank_busy() {
    state(Rule::ref_bank_busy, true, |t, b| { t.act(b, 0, 1); t.refab(b + 40); b + 40 }, |t, b| { t.refab(b + 40); b + 40 });
}
#[test]
fn ref_order() {
    let go = |t: &mut Tb, b: u64, second: (u8, u8)| {
        t.refdb(b, 0, 4);
        let at = b + 2 * (ns(t, 100.0) as u64 / 2 + 2) + 20;
        t.refdb(at, second.0, second.1);
        at
    };
    state(Rule::ref_order, true, move |t, b| go(t, b, (0, 4)), move |t, b| go(t, b, (1, 5)));
}
#[test]
fn t_refi_postpone() {
    let go = |t: &mut Tb, b: u64, late: bool| {
        let trefi_cyc = (9.0 * 3_906_000.0 / t.tck as f64) as u64;
        t.refab(b);
        let at = (b + trefi_cyc + if late { 8 } else { 0 } - if late { 0 } else { 4 }) & !1;
        t.refab(at);
        at
    };
    state(Rule::tREFI_postpone, true, move |t, b| go(t, b, true), move |t, b| go(t, b, false));
}
#[test]
fn t_refi_burst() {
    let go = |t: &mut Tb, b: u64, n: u64| {
        let step = (ns(t, t.dev.config().trfc_ab_ns().unwrap() as f64) as u64 + 8) & !1;
        for i in 0..n {
            t.refab(b + i * step);
        }
        b + n * step
    };
    state(Rule::tREFI_burst, true, move |t, b| go(t, b, 17), move |t, b| go(t, b, 16));
}

// ------------------------------------------------------------------------------------------------ CK sync and WCK
#[test]
fn ck_sync() {
    for (tck, _) in RATES {
        for neg in [true, false] {
            let mut t = Tb::raw(tck, 16, Tb::opt());
            let c0 = (60_000 / t.tck + 2) & !1;
            if neg {
                t.act(c0, 0, 1);
            } else {
                t.cmd(c0, Cmd::Nop);
            }
            t.run_to(c0 + 40);
            assert_eq!(t.rules().contains(&Rule::ck_sync), neg, "{tck}: {:?}", t.viol);
            if !neg {
                assert!(t.viol.is_empty(), "{:?}", t.viol);
            }
        }
    }
}
#[test]
fn cmd_gap() {
    // a command starting on an odd CK edge
    state(Rule::cmd_gap, true, |t, b| { t.cmd(b + 1, Cmd::Mpc { op: 0x81 }); b + 4 }, |t, b| { t.cmd(b, Cmd::Mpc { op: 0x81 }); b + 4 });
}
#[test]
fn t_cksnc() {
    for (tck, _) in RATES {
        for neg in [true, false] {
            let mut t = Tb::raw(tck, 16, Tb::opt());
            let c0 = (60_000 / t.tck + 2) & !1;
            t.cmd(c0, Cmd::Nop);
            let ev = (ns(&t, 3.0) + 1) & !1;
            let lim = 1 + ev + 1;
            let (lo, hi) = lo_hi(lim);
            let g = if neg { lo } else { hi };
            t.cmd(c0 + g, Cmd::Mpc { op: 0x81 });
            t.run_to(c0 + g + 20);
            assert_eq!(t.rules().contains(&Rule::tCKSNC), neg, "{tck}: {:?}", t.viol);
            if !neg {
                assert!(t.viol.is_empty(), "{tck}: {:?}", t.viol);
            }
        }
    }
}
#[test]
fn t_cksncpre() {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            t.cmd(b, Cmd::Mpc { op: 0x90 });
            let rs = (b + 30) * t.tck;
            t.stop_ck((b + 6) * t.tck, rs);
            let pre = 7000u64.max(4 * tck as u64);
            let n = ((rs + pre) / tck as u64 + 1) & !1;
            let n = if neg { n - 2 } else { n + 2 };
            let el = n * t.tck - rs;
            assert_eq!(el < pre, neg, "geometry {el} {pre}");
            t.cmd(n, Cmd::Nop);
            t.run_to(n + 20);
            assert_eq!(t.rules().contains(&Rule::tCKSNCPRE), neg, "{tck}: {:?}", t.viol);
            if !neg {
                assert!(t.viol.is_empty(), "{tck}: {:?}", t.viol);
            }
        }
    }
}
#[test]
fn t_cksnoff() {
    check(Rule::tCKSNOFF, |_| 4, |t, b, g| {
        t.cmd(b, Cmd::Mpc { op: 0x90 });
        t.cmd(b + g, Cmd::Nop);
        b + g
    });
}
#[test]
fn mpc_cksync() {
    state(Rule::mpc_cksync, true, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, false, false);
        t.cmd(r + 4, Cmd::Mpc { op: 0x90 });
        r + 4
    }, |t, b| { t.cmd(b, Cmd::Mpc { op: 0x90 }); b });
}
#[test]
fn ws_dup_and_missing() {
    state(Rule::ws_dup, false, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, true, false);
        t.rd(r + 6, 0, 1, true, false);
        r + 6
    }, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, true, false);
        t.rd(r + 6, 0, 1, false, false);
        r + 6
    });
    state(Rule::ws_missing, false, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, false, false);
        r
    }, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, true, false);
        r
    });
}
#[test]
fn t_casoff2ws() {
    check(Rule::tCASOFF2WS, |_| 4, |t, b, g| {
        t.cmd(b, Cmd::Cas { ws: false, ws_off: true });
        t.cmd(b + g, Cmd::Cas { ws: true, ws_off: false });
        b + g
    });
}
#[test]
fn cas_cmd() {
    state(Rule::cas_cmd, true, |t, b| { t.cmd(b, Cmd::Cas { ws: true, ws_off: true }); b }, |t, b| { t.cmd(b, Cmd::Cas { ws: false, ws_off: true }); b });
}
#[test]
fn wck_toggle() {
    state(Rule::wck_toggle, true, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.cmd(r, Cmd::Rd { long: false, ws: false, ap: false, col: 0, bank: 0, sc: 0 });
        r
    }, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, false, false);
        r
    });
}

// ------------------------------------------------------------------------------------------------ initialization
fn init_tb(tck: u32) -> Tb {
    Tb::raw(tck, 16, Tb::opt())
}
#[test]
fn init_rules() {
    for (tck, band) in RATES {
        let c0 = |t: &Tb| (60_000 / t.tck + 2) & !1;
        // tINIT1: RESET_n low 5 ns (< 10 ns defined-here minimum)
        let mut t = init_tb(tck);
        t.clear_reset();
        t.reset_at(0, false);
        t.reset_at(5_000, true);
        t.run_to(40_000 / tck as u64 + 10);
        assert!(t.rules().contains(&Rule::tINIT1), "{:?}", t.viol);
        // tINIT2: CS high before RESET_n high
        let mut t = init_tb(tck);
        t.force_cs(5_000, 30_000, true);
        t.run_to(40_000 / tck as u64 + 10);
        assert!(t.rules().contains(&Rule::tINIT2), "{:?}", t.viol);
        // tINIT3: first CS 5 ns after RESET_n high (< 10 ns)
        let mut t = init_tb(tck);
        let c = (25_000 / t.tck + 2) & !1;
        t.cmd(c, Cmd::Nop);
        t.run_to(c + 20);
        assert!(t.rules().contains(&Rule::tINIT3), "{:?}", t.viol);
        // tINIT4: first CS within 5 tCK of the CK start
        let mut t = init_tb(tck);
        t.clear_reset();
        t.reset_at(0, false);
        t.reset_at(1_000, true);
        t.cmd(2, Cmd::Nop);
        t.run_to(40_000 / tck as u64 + 10);
        assert!(t.rules().contains(&Rule::tINIT4), "{:?}", t.viol);
        // tINIT5: MRW 1 us after the first command (< 2 us)
        let mut t = init_tb(tck);
        let c = c0(&t);
        t.cmd(c, Cmd::Nop);
        t.mrw(c + 8, 1, 1);
        t.run_to(c + 40);
        assert!(t.rules().contains(&Rule::tINIT5), "{:?}", t.viol);
        // tPW_RESET: a second reset pulse of 50 ns
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let at = (t.cur + 10) * t.tck;
        t.reset_at(at, false);
        t.reset_at(at + 50_000, true);
        t.run_to(t.cur + 100_000 / tck as u64 * 2);
        assert!(t.rules().contains(&Rule::tPW_RESET), "{:?}", t.viol);
        // positive: the boot itself is clean at every rate (asserted inside Tb::boot), and a 120 ns reset pulse is accepted
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let at = (t.cur + 10) * t.tck;
        t.reset_at(at, false);
        t.reset_at(at + 120_000, true);
        t.run_to(t.cur + 100_000 / tck as u64 * 3);
        assert!(!t.rules().contains(&Rule::tPW_RESET), "{:?}", t.viol);
    }
}

// ------------------------------------------------------------------------------------------------ training and features
#[test]
fn t_wrwtr() {
    check(Rule::tWRWTR, |t| {
        let m = t.tm();
        let (_, _, _, mx) = lpddr6::config::bl_n(t.band as usize, false);
        m.lat.wl + mx + ns(t, 7.5).max(6)
    }, |t, b, g| {
        t.wff(b);
        t.rff(b + g);
        b + g
    });
}
#[test]
fn wfifo_cmd() {
    state(Rule::wfifo_cmd, true, |t, b| { t.wff(b); t.act(b + 4, 0, 1); b + 4 }, |t, b| {
        t.wff(b);
        let m = t.tm();
        let (_, _, _, mx) = lpddr6::config::bl_n(t.band as usize, false);
        let at = (b + 1 + (m.lat.wl + mx) as u64 + ns(t, 7.5).max(6) as u64 + 2) & !1;
        t.rff(at);
        at
    });
}
#[test]
fn t_rtrrd() {
    check(Rule::tRTRRD, |t| {
        let m = t.tm();
        let (_, _, _, mx) = lpddr6::config::bl_n(t.band as usize, false);
        m.lat.rl + mx + ns(t, 7.5).max(6)
    }, |t, b, g| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, false, false);
        t.rdc(r + g);
        r + g
    });
}
#[test]
fn train_mode() {
    state(Rule::train_mode, true, |t, b| { t.mrw(b, 16, 0x10); t.act(b + 40, 0, 1); b + 40 }, |t, b| {
        t.mrw(b, 16, 0x10);
        t.mrw(b + 40, 16, 0x00);
        b + 40
    });
}
#[test]
fn ca_parity() {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            t.mrw(b, 26, 0x04);
            let a = b + 40;
            t.cmd_par(a, Cmd::Act1 { row_hi: 0, bank: 0, sc: 0 }, neg);
            t.cmd_par(a + 2, Cmd::Act2 { row_lo: 3 }, false);
            t.run_to(a + 60);
            assert_eq!(t.rules().contains(&Rule::ca_parity_error), neg, "{tck}: {:?}", t.viol);
            if !neg {
                assert!(t.viol.is_empty(), "{:?}", t.viol);
            }
        }
    }
}
#[test]
fn wr_dbi_ones() {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            t.mrw(b, 3, 0x02);
            let r = t.open_banks(b + 40, &[0]);
            t.wr(r, 0, 0, false, false);
            // the default payload of `wr` has at most 8 ones per two-byte group only by luck: overwrite every beat
            let m = t.tm();
            let d = (r + 1 + m.lat.wl as u64) * t.tck;
            let mut p = [0u8; 32];
            if neg {
                p = [0xff; 32];
            }
            let beats = lpddr6::packet::pack(&p, lpddr6::packet::Side::default());
            for (k, bt) in beats.iter().enumerate() {
                t.dq_beat(d + k as u64 * t.ui, Bits::known(*bt as u32));
            }
            t.run_to(r + 200);
            assert_eq!(t.rules().contains(&Rule::wr_dbi_ones), neg, "{tck}: {:?}", t.viol);
            if !neg {
                assert!(t.viol.is_empty(), "{:?}", t.viol);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ PRAC / RFM
fn prac_opts() -> Options {
    Options { prac_threshold: 3, ..Tb::opt() }
}
/// Hammer row 7 of bank 0 until the alert; returns the cycle after the last PRE.
fn hammer(t: &mut Tb, b: u64, times: u64) -> u64 {
    let m = t.tm();
    let step = (m.tras + m.trppb + 8) as u64 & !1;
    for i in 0..times {
        t.act(b + i * step, 0, 7);
        t.pre(b + i * step + 2 + m.tras as u64, 0, false);
    }
    b + times * step
}
#[test]
fn aci_cmd() {
    state(Rule::aci_cmd, true, |t, b| { t.mrw(b, 85, 0x04); t.act(b + 40, 0, 1); b + 40 }, |t, b| { t.mrw(b, 85, 0x04); t.mrr(b + 40, 85); b + 40 });
}
#[test]
fn prac_alert_and_rfm() {
    for (tck, band) in RATES {
        let mut t = Tb::boot(tck, band, 16, prac_opts());
        let b = (t.cur + 4) & !1;
        let e = hammer(&mut t, b, 3);
        t.run_to(e);
        assert!(t.viol.is_empty(), "{:?}", t.viol);
        assert!(t.alert.values().any(|a| *a), "ALERT never asserted at {tck}");
        assert_ne!(t.dev.mode_registers(0).raw(85, 0) & 0x20, 0);
        // RFMab ends the back-off and clears the flag; it needs idle banks
        t.cmd(e, Cmd::Ref { ab: true, rfm: true, bank: 0, other: 0, sc: 0 });
        t.run_to(e + 400);
        assert_eq!(t.dev.mode_registers(0).raw(85, 0) & 0x20, 0, "{:?}", t.viol);
        assert!(t.viol.is_empty(), "{:?}", t.viol);
    }
}
#[test]
fn t_abo_act() {
    state_opt(Rule::tABO_ACT, true, prac_opts(), |t, b| {
        let e = hammer(t, b, 3);
        let late = (e + (ns(t, 180.0) as u64 + 8)) & !1;
        t.act(late, 1, 3);
        late
    }, |t, b| {
        let e = hammer(t, b, 3);
        t.cmd(e, Cmd::Ref { ab: true, rfm: true, bank: 0, other: 0, sc: 0 });
        e
    });
}
#[test]
fn t_rfmab() {
    state_opt(Rule::tRFMab, true, prac_opts(), |t, b| {
        let e = hammer(t, b, 3);
        t.cmd(e, Cmd::Ref { ab: true, rfm: true, bank: 0, other: 0, sc: 0 });
        t.act(e + 8, 1, 3);
        e + 8
    }, |t, b| {
        let e = hammer(t, b, 3);
        t.cmd(e, Cmd::Ref { ab: true, rfm: true, bank: 0, other: 0, sc: 0 });
        let at = (e + ns(t, 400.0) as u64 + 6) & !1;
        t.act(at, 1, 3);
        at
    });
}
#[test]
fn abo_cmd() {
    // MR86 OP[1:0]=1: two RFMab per alert; between them only REF / PDE / PRE-ab / MRR are allowed
    state_opt(Rule::abo_cmd, true, prac_opts(), |t, b| {
        t.mrw(b, 86, 0x01);
        let e = hammer(t, b + 40, 3);
        t.cmd(e, Cmd::Ref { ab: true, rfm: true, bank: 0, other: 0, sc: 0 });
        let at = (e + ns(t, 400.0) as u64 + 6) & !1;
        t.act(at, 1, 3);
        at
    }, |t, b| {
        t.mrw(b, 86, 0x01);
        let e = hammer(t, b + 40, 3);
        t.cmd(e, Cmd::Ref { ab: true, rfm: true, bank: 0, other: 0, sc: 0 });
        let at = (e + ns(t, 400.0) as u64 + 6) & !1;
        t.cmd(at, Cmd::Ref { ab: true, rfm: true, bank: 0, other: 0, sc: 0 });
        at
    });
}
#[test]
fn t_rfmpb() {
    state_opt(Rule::tRFMpb, true, prac_opts(), |t, b| {
        t.cmd(b, Cmd::Ref { ab: false, rfm: true, bank: 0, other: 4, sc: 0 });
        t.act(b + 8, 0, 3);
        b + 8
    }, |t, b| {
        t.cmd(b, Cmd::Ref { ab: false, rfm: true, bank: 0, other: 4, sc: 0 });
        let at = (b + ns(t, 350.0) as u64 + 6) & !1;
        t.act(at, 0, 3);
        at
    });
}

// ------------------------------------------------------------------------------------------------ X handling, illegal commands
#[test]
fn x_and_illegal() {
    state(Rule::x_cmd, true, |t, b| { t.x_cs(b); b }, |t, b| { t.cmd(b, Cmd::Mpc { op: 0x81 }); b });
    state(Rule::cmd_rfu, true, |t, b| { t.cmd(b, Cmd::Rfu); b }, |t, b| { t.cmd(b, Cmd::Mpc { op: 0x81 }); b });
    state(Rule::cmd_illegal, true, |t, b| { t.cmd(b, Cmd::Mpc { op: 0x55 }); b }, |t, b| { t.cmd(b, Cmd::Mpc { op: 0x86 }); b });
    state(Rule::state, true, |t, b| { t.rd(b, 3, 0, false, false); b }, |t, b| { t.cmd(b, Cmd::Mpc { op: 0x81 }); b });
    state(Rule::x_clock, true, |t, b| { let p = b * t.tck; t.x_ck(p, p + 3 * t.tck); b + 6 }, |t, b| { t.cmd(b, Cmd::Mpc { op: 0x81 }); b });
    state(Rule::x_data, true, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.wr(r, 0, 0, false, false);
        let m = t.tm();
        t.dq_beat((r + 1 + m.lat.wl as u64) * t.tck + 5 * t.ui, Bits::x(12));
        r
    }, |t, b| {
        let r = t.open_banks(b, &[0]);
        t.wr(r, 0, 0, false, false);
        r
    });
}

#[test]
fn act_pair() {
    state(Rule::act_pair, true, |t, b| { t.cmd(b, Cmd::Act2 { row_lo: 3 }); b }, |t, b| { t.act(b, 0, 3); b });
    state(Rule::act_pair, true, |t, b| { t.cmd(b, Cmd::Act1 { row_hi: 0, bank: 0, sc: 0 }); t.cmd(b + 2, Cmd::Act1 { row_hi: 0, bank: 1, sc: 0 }); b + 2 }, |t, b| { t.act(b, 0, 3); b });
}
#[test]
fn t_ras_max() {
    // the longest legal open time is the largest even number of clocks <= tmax (commands sit on even offsets); one slot more is a violation
    let go = |t: &mut Tb, b: u64, late: bool| {
        let m = t.tm();
        let tmax = (t.dev.config().ps_to_nck(9 * 3_906_000) - m.lat.nacu) as u64;
        let g = (tmax & !1) + if late { 2 } else { 0 };
        t.act(b, 0, 3);
        t.pre(b + 2 + g, 0, false);
        b + 2 + g
    };
    state(Rule::tRAS_max, true, move |t, b| go(t, b, true), move |t, b| go(t, b, false));
}
#[test]
fn t_xsr_applies_to_cas_too() {
    check(Rule::tXSR, |t| ns(t, t.dev.config().trfc_ab_ns().unwrap() as f64) + ns(t, 7.5).max(4), |t, b, g| {
        t.cmd(b, Cmd::Sre { pd: false });
        let x = b + ((ns(t, 15.0).max(4) as u64 + 5) & !1);
        t.cmd(x, Cmd::Srx);
        t.cmd(x + g, Cmd::Cas { ws: true, ws_off: false });
        x + g + 4
    });
}

#[test]
fn t_cksnoff_odd_gap() {
    // the sync NOP after MPC CK-sync-off may start on any edge: a gap of 3 nCK is reachable and illegal, 4 is legal
    for (tck, band) in RATES {
        for (g, neg) in [(3u64, true), (4, false)] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            t.cmd(b, Cmd::Mpc { op: 0x90 });
            t.cmd(b + g, Cmd::Nop);
            t.run_to(b + 40);
            assert_eq!(t.rules().contains(&Rule::tCKSNOFF), neg, "{tck} gap {g}: {:?}", t.viol);
        }
    }
}
#[test]
fn t_init5_boundary() {
    for (tck, _) in RATES {
        let n = 2_000_000u64.div_ceil(tck as u64); // limit in nCK; the MRW-1 R2 is m + 1 clocks after the NOP R1, m even
        let m_pos = (n - 1 + 1) & !1;
        for (m, neg) in [(m_pos - 2, true), (m_pos, false)] {
            let mut t = Tb::raw(tck, 16, Tb::opt());
            let c = (60_000 / t.tck + 2) & !1;
            t.cmd(c, Cmd::Nop);
            t.mrw(c + m, 1, 1);
            t.run_to(c + m + 60);
            assert_eq!(t.rules().contains(&Rule::tINIT5), neg, "{tck} m {m}: {:?}", t.viol);
        }
    }
}
#[test]
fn t_refi_burst_refdb_weight() {
    // 16 REFab (weight 8 each) fill the window; one REFdb (weight 1) more is a violation
    let go = |t: &mut Tb, b: u64, extra: bool| {
        let step = (ns(t, t.dev.config().trfc_ab_ns().unwrap() as f64) as u64 + 8) & !1;
        for i in 0..16 {
            t.refab(b + i * step);
        }
        let at = b + 16 * step;
        if extra {
            t.refdb(at, 0, 4);
        }
        at
    };
    state(Rule::tREFI_burst, true, move |t, b| go(t, b, true), move |t, b| go(t, b, false));
}
#[test]
fn t_rfmab_and_rfmpb_boundaries() {
    check_min(Rule::tRFMab, 4, |t| ns(t, 400.0), |t, b, g| {
        t.cmd(b, Cmd::Ref { ab: true, rfm: true, bank: 0, other: 0, sc: 0 });
        t.act(b + g, 1, 3);
        b + g + 4
    });
    check_min(Rule::tRFMpb, 4, |t| ns(t, 350.0), |t, b, g| {
        t.cmd(b, Cmd::Ref { ab: false, rfm: true, bank: 0, other: 4, sc: 0 });
        t.act(b - 2 + g, 0, 3);
        b + g + 4
    });
}
#[test]
fn t_rppb_before_refresh() {
    check(Rule::tRPpb, |t| t.tm().trppb, |t, b, g| {
        let r = t.open_banks(b, &[1]);
        t.pre(r, 1, false);
        t.refab(r + g);
        r + g + 4
    });
}
#[test]
fn t_wtr_l_after_bl48_write() {
    check(Rule::tWTR_L, |t| {
        let m = t.tm();
        let (_, _, _, mx) = lpddr6::config::bl_n(t.band as usize, true);
        m.lat.wl + mx + m.twtr_l
    }, |t, b, g| {
        let r = t.open_banks(b, &[0, 1]);
        t.wr_long(r, 0, 4);
        t.rd(r + g, 1, 1, false, false);
        r + g
    });
}

#[test]
fn t_wtr_with_write_link_protection() {
    // write link ECC changes WL and tWTR (Tables 52-72 / 416-423): the limits are probed in that variant too
    for (rule, banks) in [(Rule::tWTR_L, [0u8, 1u8]), (Rule::tWTR_S, [0, 4])] {
        check_mrs(rule, &[(23, 0x01)], |t| {
            let m = t.tm();
            let (_, _, mn, mx) = lpddr6::config::bl_n(t.band as usize, false);
            if rule == Rule::tWTR_L { m.lat.wl + mx + m.twtr_l } else { m.lat.wl + mn + m.twtr_s }
        }, |t, b, g| {
            let r = t.open_banks(b, &banks);
            t.wr(r, banks[0], 0, false, false);
            t.rd(r + g, banks[1], 1, false, false);
            r + g
        });
    }
}
