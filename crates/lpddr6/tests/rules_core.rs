// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR6 (bank / column / refresh timing): for every rule a negative run (the probe one command slot short of the limit: the rule must be
//! reported) and an at-limit positive run (no violation at all), at three data rates. Limits come from the pristine `Tm` and `config` tables.
mod common;
use common::*;
use lpddr6::config;
use lpddr6::Rule;

/// `limit(tb)` = the rule's limit in nCK between the reference and the probe; `build(tb, base, gap)` schedules both with the probe `gap` cycles
/// (R2 to R2) after the reference and returns the last cycle used.
fn check(rule: Rule, limit: impl Fn(&mut Tb) -> i64, build: impl Fn(&mut Tb, u64, u64) -> u64) {
    check_min(rule, 2, limit, build)
}

/// As `check`, but the negative run is skipped at rates where the smallest legal command spacing `min_gap` already meets the limit (the rule cannot be violated there).
fn check_min(rule: Rule, min_gap: u64, limit: impl Fn(&mut Tb) -> i64, build: impl Fn(&mut Tb, u64, u64) -> u64) {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let lim = limit(&mut t);
            let (lo, hi) = lo_hi(lim);
            let gap = if neg { lo } else { hi };
            if neg && lo < min_gap {
                continue;
            }
            let base = (t.cur + 4) & !1;
            let end = build(&mut t, base, gap);
            t.run_to(end + 160);
            if neg {
                assert!(t.rules().contains(&rule), "{rule:?} at {tck} ps: gap {gap} < limit {lim} not reported: {:?}", t.viol);
            } else {
                assert!(t.viol.is_empty(), "{rule:?} at {tck} ps: gap {gap} = limit {lim} flagged: {:?}", t.viol);
            }
        }
    }
}

fn tm(t: &mut Tb) -> lpddr6::exec::Tm {
    t.dev.tm(0).unwrap()
}
fn bl(t: &Tb, long: bool) -> (i64, i64, i64, i64) {
    config::bl_n(t.band as usize, long)
}

#[test]
fn t_rcdr() {
    check(Rule::tRCDr, |t| tm(t).trcdr, |t, b, g| {
        t.act(b, 0, 5);
        t.rd(b + 2 + g, 0, 1, true, false);
        b + 2 + g
    });
}
#[test]
fn t_rcdw() {
    check(Rule::tRCDw, |t| tm(t).trcdw, |t, b, g| {
        t.act(b, 0, 5);
        t.wr(b + 2 + g, 0, 1, true, false);
        b + 2 + g
    });
}
#[test]
fn t_ras() {
    check(Rule::tRAS, |t| tm(t).tras, |t, b, g| {
        t.act(b, 0, 5);
        t.pre(b + 2 + g, 0, false);
        b + 2 + g
    });
}
#[test]
fn t_rc() {
    check(Rule::tRC, |t| tm(t).tras + tm(t).trppb, |t, b, g| {
        let tras = tm(t).tras as u64;
        assert!(tras % 2 == 0);
        t.act(b, 0, 5);
        t.pre(b + 2 + tras, 0, false);
        t.act(b + g, 0, 6);
        b + g + 4
    });
}
#[test]
fn t_rppb() {
    check(Rule::tRPpb, |t| tm(t).trppb, |t, b, g| {
        let tras = tm(t).tras as u64;
        t.act(b, 0, 5);
        let p = b + 2 + tras;
        t.pre(p, 0, false);
        t.act(p - 2 + g, 0, 6);
        p + g + 4
    });
}
#[test]
fn t_rpab() {
    check(Rule::tRPab, |t| tm(t).trpab, |t, b, g| {
        let tras = tm(t).tras as u64;
        t.act(b, 0, 5);
        let p = b + 2 + tras;
        t.pre(p, 0, true);
        t.act(p - 2 + g, 0, 6);
        p + g + 4
    });
}
#[test]
fn t_rrd() {
    check_min(Rule::tRRD, 4, |t| tm(t).trrd, |t, b, g| {
        t.act(b, 0, 5);
        t.act(b + g, 4, 6);
        b + g + 4
    });
}
#[test]
fn t_faw() {
    check_min(Rule::tFAW, 16, |t| tm(t).tfaw, |t, b, g| {
        let e = tm(t).trrd as u64;
        assert!(e % 2 == 0);
        for (k, bk) in [0u8, 4, 8, 12].iter().enumerate() {
            t.act(b + k as u64 * e, *bk, 3);
        }
        t.act(b + g, 1, 3);
        b + g + 4
    });
}
#[test]
fn t_ppd() {
    check(Rule::tPPD, |_| 4, |t, b, g| {
        t.pre(b, 1, false);
        t.pre(b + g, 2, false);
        b + g
    });
}
#[test]
fn t_ccd_same_and_diff_bg() {
    for banks in [[0u8, 1u8], [0, 4]] {
        check(Rule::tCCD, |t| {
            let (s, d, _, _) = bl(t, false);
            if banks[1] >> 2 == 0 { s } else { d }
        }, |t, b, g| {
            let r = t.open_banks(b, &banks);
            t.rd(r, banks[0], 0, true, false);
            t.rd(r + g, banks[1], 1, false, false);
            r + g
        });
    }
}
#[test]
fn t_wtr() {
    for (rule, banks) in [(Rule::tWTR_L, [0u8, 1u8]), (Rule::tWTR_S, [0, 4])] {
        check(rule, |t| {
            let m = tm(t);
            let (_, _, mn, mx) = bl(t, false);
            if rule == Rule::tWTR_L { m.lat.wl + mx + m.twtr_l } else { m.lat.wl + mn + m.twtr_s }
        }, |t, b, g| {
            let r = t.open_banks(b, &banks);
            t.wr(r, banks[0], 0, true, false);
            t.rd(r + g, banks[1], 1, false, false);
            r + g
        });
    }
}
#[test]
fn t_rtw() {
    check(Rule::tRTW, |t| {
        let m = tm(t);
        let (s, _, _, _) = bl(t, false);
        m.lat.rl + s + t.dev.config().ps_to_nck(1900) - m.lat.wl
    }, |t, b, g| {
        let r = t.open_banks(b, &[0, 4]);
        t.rd(r, 0, 0, true, false);
        t.wr(r + g, 4, 1, false, false);
        r + g
    });
}
#[test]
fn n_rtp() {
    check(Rule::nRTP, |t| tm(t).lat.nrtp24, |t, b, g| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, true, false);
        t.pre(r + g, 0, false);
        r + g
    });
}
#[test]
fn n_wtp() {
    check(Rule::nWTP, |t| {
        let m = tm(t);
        let (_, _, _, mx) = bl(t, false);
        m.lat.wl + mx + m.lat.nwtp
    }, |t, b, g| {
        let r = t.open_banks(b, &[0]);
        t.wr(r, 0, 0, true, false);
        t.pre(r + g, 0, false);
        r + g
    });
}
#[test]
fn rda_act() {
    check(Rule::RDA_ACT, |t| tm(t).lat.nrtp24 + tm(t).trppb, |t, b, g| {
        let r = t.open_banks(b, &[0]);
        t.rd(r, 0, 0, true, true);
        t.act(r - 2 + g, 0, 9);
        r + g + 4
    });
}
#[test]
fn wra_act() {
    check(Rule::WRA_ACT, |t| {
        let m = tm(t);
        let (_, _, _, mx) = bl(t, false);
        m.lat.wl + mx + m.lat.nwtp + m.trppb
    }, |t, b, g| {
        let r = t.open_banks(b, &[0]);
        t.wr(r, 0, 0, true, true);
        t.act(r - 2 + g, 0, 9);
        r + g + 4
    });
}
#[test]
fn t_rfcab() {
    check(Rule::tRFCab, |t| t.dev.config().ns_to_nck(t.dev.config().trfc_ab_ns().unwrap() as f64), |t, b, g| {
        t.refab(b);
        t.act(b - 2 + g, 0, 9);
        b + g + 4
    });
}
#[test]
fn t_rfcdb() {
    check(Rule::tRFCdb, |t| t.dev.config().ns_to_nck(t.dev.config().trfc_db_ns().unwrap() as f64), |t, b, g| {
        t.refdb(b, 0, 4);
        t.act(b - 2 + g, 0, 9);
        b + g + 4
    });
}
#[test]
fn t_dbr2act() {
    check_min(Rule::tdbR2act, 4, |t| t.dev.config().ns_to_nck(7.5), |t, b, g| {
        t.refdb(b, 0, 4);
        t.act(b - 2 + g, 1, 9);
        b + g + 4
    });
}
#[test]
fn t_dbr2dbr() {
    for (rule, ns, second) in [(Rule::tdbR2dbR_S, 47.0, (8u8, 12u8)), (Rule::tdbR2dbR_L, 90.0, (1, 5))] {
        check(rule, |t| t.dev.config().ns_to_nck(ns), |t, b, g| {
            t.refdb(b, 0, 4);
            t.refdb(b + g, second.0, second.1);
            b + g + 4
        });
    }
}
