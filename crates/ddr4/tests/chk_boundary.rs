// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundary pairs for core limits that the mutation run (docs/ref/ddr4/mutation-report.md) found unpinned by
//! `chk.rs`: a case is a (positive exactly at the limit, negative one nCK or one ps inside) pair that reports exactly
//! the named rule (the negative) and nothing (the positive).
//!
//! Limits that are checked lazily at CK edges (tPD(max), tREFI postpone, the 2 x tREFI window, the initialization
//! waits) are probed to the picosecond: at tCK = 625 ps their values are whole numbers of clocks, so the positive sits
//! exactly on the limit and the negative moves the last clock edge by one ps through the clock-period override.

mod common;
use common::*;
use ddr4::{Bits, Config, Density, Options, Rule, Width};
use std::collections::BTreeSet;

type Case = (&'static str, Rule, Box<dyn Fn(bool) -> Harness>);

fn d() -> MrSetup {
    MrSetup::default()
}

fn ready_at(s: &MrSetup, bin: &str, tck: u32) -> Harness {
    let mut h = Harness::fast_at(Width::X8, Density::Gb8, bin, tck);
    h.init(s);
    h.assert_clean();
    h
}

fn nck(h: &Harness, name: &str) -> u64 {
    h.dev.timings().t(name).nck as u64
}

fn frac_ceil(micro: i64, tck: i64) -> i64 {
    -((-micro * tck).div_euclid(1_000_000))
}

/// DES until the next clock is cycle `cycle`, with that clock's period shifted by `delta` ps (so the edge of `cycle`
/// is `delta` ps off its lattice point).
fn shift_edge(h: &mut Harness, cycle: u64, delta: i64) {
    h.until(cycle - 1);
    h.shape_override = Some(((h.tck as i64 + delta) as u64, h.tck / 2));
    h.tick(Cmd::Des);
}

fn act0() -> Cmd {
    Cmd::Act {
        bg: 0,
        ba: 0,
        row: 1,
    }
}

fn wr(bg: u32, ba: u32) -> Cmd {
    Cmd::Wr {
        bg,
        ba,
        col: 0,
        ap: false,
        bc4: Some(false),
    }
}

fn cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($label:expr, $rule:expr, $f:expr) => {
            v.push(($label, $rule, Box::new($f)));
        };
    }
    // ---- tRFC2 / tRFC4: fixed FGR 2x and 4x (chk.rs only pins tRFC1).
    for (label, fgr, name) in [
        ("tRFC2 (fixed 2x)", 1u32, "tRFC2(min)"),
        ("tRFC4 (fixed 4x)", 2u32, "tRFC4(min)"),
    ] {
        case!(label, Rule::tRFC, move |bad| {
            let mut h = ready_at(&MrSetup { fgr, ..d() }, "DDR4-2400R", 833);
            let r = h.tick(Cmd::Ref { bg0: false });
            let t = nck(&h, name);
            h.at_cycle(r + t - bad as u64, act0());
            h.des(4);
            h
        });
    }
    // ---- tREFI(burst) counts weights of 1/4 REF: 64 REF4x are allowed within 2 x tREFI, the 65th is not.
    case!("tREFI(burst) with REF4x", Rule::tREFI_burst, |bad| {
        let mut h = ready_at(&MrSetup { fgr: 2, ..d() }, "DDR4-2400R", 833);
        let trfc4 = nck(&h, "tRFC4(min)");
        let mut c = h.tick(Cmd::Ref { bg0: false });
        for _ in 0..(63 + bad as u64) {
            c += trfc4;
            h.at_cycle(c, Cmd::Ref { bg0: false });
        }
        h.des(4);
        h
    });
    // ---- the 2 x tREFI window of tREFI(burst): the 17th REF at exactly 2 x tREFI after the first is outside it.
    case!("tREFI(burst) window to the ps", Rule::tREFI_burst, |bad| {
        let mut h = ready_at(&d(), "DDR4-3200AA", 625);
        let trfc = nck(&h, "tRFC1(min)");
        let win = 2 * h.dev.timings().t("tREFI1").ps as u64;
        assert_eq!(win % h.tck, 0);
        let first = h.tick(Cmd::Ref { bg0: false });
        let mut c = first;
        for _ in 0..15 {
            c += trfc;
            h.at_cycle(c, Cmd::Ref { bg0: false });
        }
        let last = first + win / h.tck;
        if bad {
            shift_edge(&mut h, last, -1);
            h.tick(Cmd::Ref { bg0: false });
        } else {
            h.at_cycle(last, Cmd::Ref { bg0: false });
        }
        h.des(4);
        h
    });
    // ---- tREFI(postpone): the debt is exactly 9 x tREFI (clean) or 1 ps more (violation) at the checked edge.
    case!("tREFI(postpone) to the ps", Rule::tREFI_postpone, |bad| {
        let mut h = ready_at(&d(), "DDR4-3200AA", 625);
        let lim = 9 * h.dev.timings().t("tREFI1").ps;
        let tck = h.tck as i64;
        while h.dev.refresh_debt_ps() + 2 * tck <= lim {
            h.tick(Cmd::Des);
        }
        assert_eq!(
            lim - h.dev.refresh_debt_ps(),
            tck,
            "the debt is on the clock lattice"
        );
        if bad {
            h.shape_override = Some((h.tck + 1, h.tck / 2));
            h.tick(Cmd::Des);
        }
        h.tick(Cmd::Des);
        h
    });
    // ---- the pull-in clamp: after 9 pulled-in REF the credit stays at -8 x tREFI, so 17 x tREFI later the debt is
    // exactly 9 x tREFI.
    case!(
        "refresh pull-in clamp to the ps",
        Rule::tREFI_postpone,
        |bad| {
            let mut h = ready_at(&d(), "DDR4-3200AA", 625);
            let trfc = nck(&h, "tRFC1(min)");
            let trefi = h.dev.timings().t("tREFI1").ps as u64;
            let mut c = h.dev.cycle() + 1;
            let mut last = 0;
            for _ in 0..9 {
                last = h.at_cycle(c, Cmd::Ref { bg0: false });
                c += trfc;
            }
            assert_eq!(h.dev.refresh_debt_ps(), -8 * trefi as i64);
            let end = last + 17 * trefi / h.tck;
            assert_eq!(17 * trefi % h.tck, 0);
            if bad {
                shift_edge(&mut h, end, 1);
                h.tick(Cmd::Des);
            } else {
                h.until(end);
                h.tick(Cmd::Des);
            }
            h
        }
    );
    // ---- tPD(max) to the ps: power-down for exactly 9 x tREFI (clean) or 1 ps more.
    case!("tPD(max) to the ps", Rule::tPD_max, |bad| {
        let mut h = ready_at(&d(), "DDR4-3200AA", 625);
        let trfc = nck(&h, "tRFC1(min)");
        let mut c = h.dev.cycle() + 1;
        for _ in 0..8 {
            h.at_cycle(c, Cmd::Ref { bg0: false });
            c += trfc;
        }
        h.until(c);
        h.cke = false;
        let e = h.tick(Cmd::Des);
        let max = 9 * h.dev.timings().t("tREFI1").ps as u64;
        assert_eq!(max % h.tck, 0);
        let end = e + max / h.tck;
        if bad {
            shift_edge(&mut h, end, 1);
            h.tick(Cmd::Des);
        } else {
            h.until(end);
            h.tick(Cmd::Des);
        }
        h
    });
    // ---- clock period minimum: tCK(abs) = tCK(avg) + tJIT(per)_tot min.
    case!("tCK(abs) min", Rule::tCK_abs, |bad| {
        let mut h = ready_at(&d(), "DDR4-2400R", 833);
        let jmin = h
            .dev
            .timings()
            .param("tJIT(per)_tot")
            .unwrap()
            .min
            .time()
            .unwrap()
            .ps;
        let period = (h.tck as i64 + jmin - bad as i64) as u64;
        h.shape_override = Some((period, period / 2));
        h.des(4);
        h
    });
    // ---- tDQSS min (chk.rs only pins the max): DQS rising edge before CK.
    case!("tDQSS min", Rule::tDQSS, |bad| {
        let mut h = ready_at(&d(), "DDR4-2400R", 833);
        h.tick(Cmd::Act {
            bg: 0,
            ba: 0,
            row: 1,
        });
        let t = h.dev.timings().core.trcd.nck;
        h.des(t as u64);
        let m = h.dev.timings().frac("tDQSS").0.unwrap();
        let s = frac_ceil(m, h.tck as i64) - bad as i64;
        h.write(
            wr(0, 0),
            &[1, 2, 3, 4, 5, 6, 7, 8],
            &WriteOpts {
                shift_all: s,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    // ---- the 2 tCK write preamble: tWPRE2. (tDQSS2 = +-0.5 tCK equals the +-tCK/2 beat-classification window and
    // lies beyond tDSS/tDSH = 0.18 tCK, so no write can violate it alone: see the mutation report.)
    case!("tWPRE2", Rule::tWPRE, |bad| {
        let s = MrSetup { wpre2: true, ..d() };
        let mut h = ready_at(&s, "DDR4-2400R", 833);
        h.tick(Cmd::Act {
            bg: 0,
            ba: 0,
            row: 1,
        });
        let t = h.dev.timings().core.trcd.nck;
        h.des(t as u64);
        let m = h.dev.timings().frac("tWPRE2").0.unwrap();
        let o = WriteOpts {
            preamble_ps: Some(frac_ceil(m, h.tck as i64) - bad as i64),
            ..WriteOpts::default()
        };
        h.write(wr(0, 0), &[1, 2, 3, 4, 5, 6, 7, 8], &o);
        h.des(30);
        h
    });
    // ---- INIT: the RESET_n pulse of a later reset (tPW_RESET), exact to the ps.
    case!(
        "INIT(RESET_n pulse) of a second reset",
        Rule::init_reset_pulse,
        |bad| {
            let mut h = ready_at(&d(), "DDR4-2400R", 833);
            let need = h.cfg.options.reset_pulse_ps;
            // Reset asserted with CKE already low for tCKE-before-reset and released `need` later.
            h.at(h.t + 100_000, |p| p.cke = Bits::known(0));
            let t0 = h.t + 100_000;
            h.at(t0 + 50_000, |p| p.reset_n = Bits::known(0));
            h.at(t0 + 50_000 + need - bad as u64, |p| {
                p.reset_n = Bits::known(1)
            });
            h
        }
    );
    // ---- INIT: RESET_n high to CKE high exactly tINIT3 (reset_to_cke) -- chk.rs gives the positive a full clock of slack.
    case!(
        "INIT(RESET_n to CKE) exact",
        Rule::init_reset_to_cke,
        |bad| {
            let need = 24 * 833 + 200;
            let opts = Options {
                reset_to_cke_ps: need,
                ..Options::fast_init(20_000, need)
            };
            let mut h = Harness::new(
                Config::with_options(Width::X8, Density::Gb8, "DDR4-2400R", 833, opts).unwrap(),
            );
            h.init_with(
                &d(),
                &InitKnobs {
                    reset_to_cke_exact: !bad,
                    reset_to_cke_short: bad,
                    ..InitKnobs::default()
                },
            );
            h
        }
    );
    // ---- INIT: 10 ns of stable clock before CKE high, exact to the ps (16 x 625 ps = 10 ns).
    case!(
        "INIT(clock stable) 10 ns to the ps",
        Rule::init_clock,
        |bad| {
            let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-3200AA");
            h.init_with(
                &d(),
                &InitKnobs {
                    stable_periods: Some(16),
                    stable_last_shave_ps: bad as u64,
                    ..InitKnobs::default()
                },
            );
            h
        }
    );
    v
}

fn run(cases: &[Case]) {
    let mut failures = Vec::new();
    for (label, rule, f) in cases {
        let pos = f(false);
        if !pos.rules().is_empty() {
            failures.push(format!(
                "{label} positive (at the limit) reported:\n{}",
                pos.fmt_viol()
            ));
        }
        let neg = f(true);
        let want: BTreeSet<Rule> = BTreeSet::from([*rule]);
        if neg.rules() != want {
            failures.push(format!(
                "{label} negative reported {:?}, want {:?}:\n{}",
                neg.rules(),
                want,
                neg.fmt_viol()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn core_boundary_pairs() {
    run(&cases());
}

#[test]
fn core_boundary_pairs_under_eval_stress() {
    set_stress(true);
    run(&cases());
    set_stress(false);
}

/// tDSS and tDSH are shadowed by tDQSS (README, Shadowed rules): a whole-burst shift that puts the falling edge exactly
/// on their limit already violates tDQSS (0.32 tCK against 0.27 tCK), so the exact result there is {tDQSS}; one ps
/// further the rule itself joins. This pins both limits from both sides.
#[test]
fn tdss_and_tdsh_limits_under_the_tdqss_shadow() {
    for dss in [true, false] {
        for more in [false, true] {
            let mut h = ready_at(&d(), "DDR4-2400R", 833);
            h.tick(act0());
            let trcd = h.dev.timings().core.trcd.nck;
            h.des(trcd as u64);
            let tck = h.tck as i64;
            let name = if dss { "tDSS" } else { "tDSH" };
            let m = h.dev.timings().frac(name).0.unwrap();
            let base = tck / 2 - frac_ceil(m, tck);
            let s = if dss {
                base + (tck - 2 * (tck / 2)) + more as i64
            } else {
                -base - more as i64
            };
            h.write(
                wr(0, 0),
                &[1, 2, 3, 4, 5, 6, 7, 8],
                &WriteOpts {
                    shift_all: s,
                    ..WriteOpts::default()
                },
            );
            h.des(30);
            let rule = if dss { Rule::tDSS } else { Rule::tDSH };
            let want: BTreeSet<Rule> = if more {
                [Rule::tDQSS, rule].into_iter().collect()
            } else {
                [Rule::tDQSS].into_iter().collect()
            };
            assert_eq!(h.rules(), want, "{name} more {more}: {}", h.fmt_viol());
        }
    }
}

/// The DQS high / low pulse minimums of a write burst (`chk.rs` pins only the maxima of tDQSH / tDQSL; the minima were
/// reached only through write leveling).
#[test]
fn write_dqs_pulse_minimums() {
    for high in [true, false] {
        for bad in [false, true] {
            let mut h = ready_at(&d(), "DDR4-2400R", 833);
            h.tick(act0());
            let trcd = h.dev.timings().core.trcd.nck;
            h.des(trcd as u64);
            let tck = h.tck as i64;
            let name = if high { "tDQSH" } else { "tDQSL" };
            let m = h.dev.timings().frac(name).0.unwrap();
            let width = frac_ceil(m, tck) - bad as i64;
            let (from, nominal) = if high {
                (1, tck / 2)
            } else {
                (2, tck - tck / 2)
            };
            h.write(
                wr(0, 0),
                &[1, 2, 3, 4, 5, 6, 7, 8],
                &WriteOpts {
                    shift_from: Some((from, width - nominal)),
                    ..WriteOpts::default()
                },
            );
            h.des(30);
            let want: BTreeSet<Rule> = if bad {
                [if high { Rule::tDQSH } else { Rule::tDQSL }]
                    .into_iter()
                    .collect()
            } else {
                BTreeSet::new()
            };
            assert_eq!(h.rules(), want, "{name} bad {bad}: {}", h.fmt_viol());
        }
    }
}

/// INIT: the initialization completes exactly tZQinit after the ZQCL: the clock before it the device is still in the
/// initialization state, at the limit it is idle.
#[test]
fn initialization_completes_tzqinit_after_the_zqcl() {
    for bad in [false, true] {
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
        let z = h.init_with(
            &d(),
            &InitKnobs {
                stop_at_zqcl: true,
                ..InitKnobs::default()
            },
        );
        let t = nck(&h, "tZQinit");
        h.until(z + t - bad as u64);
        h.tick(Cmd::Des);
        let idle = h.dev.rank_state() == ddr4::RankState::Idle;
        assert_eq!(idle, !bad, "{:?}", h.dev.rank_state());
    }
}

/// PDE before tXSDLL after SRX is reported as tXSDLL ("CKE high for the whole tXSDLL").
#[test]
fn power_down_entry_waits_txsdll_after_srx() {
    for bad in [false, true] {
        let mut h = ready_at(&d(), "DDR4-2400R", 833);
        h.cke = false;
        let e = h.tick(Cmd::Ref { bg0: false });
        h.until(e + nck(&h, "tCKESR") + 2);
        h.cke = true;
        let x = h.tick(Cmd::Des);
        h.at_cycle(x + nck(&h, "tXS"), Cmd::Ref { bg0: false });
        h.until(x + nck(&h, "tXSDLL") - bad as u64);
        h.cke = false;
        h.tick(Cmd::Des);
        h.des(4);
        assert_eq!(h.rules().contains(&Rule::tXSDLL), bad, "{}", h.fmt_viol());
    }
}
