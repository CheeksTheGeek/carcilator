// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Edge tests at limits the clock grid of the CHK suite cannot reach (one picosecond, a slower clock, the minimum side of a window, the
//! second REF-free refresh window, ODTH8, the asynchronous ODT delays): each pins a limit from both sides and kills the mutation of it.

mod common;
use common::*;
use ddr3::{Bits, Config, Density, Options, Rule, Width};
use std::collections::BTreeSet;

fn ready() -> Harness {
    let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
    h.init(&MrSetup::default());
    h.assert_clean();
    h
}

fn set(rules: &[Rule]) -> BTreeSet<Rule> {
    rules.iter().copied().collect()
}

fn wr0() -> Cmd {
    Cmd::Wr {
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    }
}

fn opened(s: &MrSetup) -> Harness {
    let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
    h.init(s);
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let t = h.dev.timings().t("tRCD").nck as u64;
    h.until(a + t);
    h
}

/// tCK(avg) 1250 ps with one clock period lengthened by `extra` ps: the edge after `n_before` ticks lands `extra` ps late.
fn tick_late(h: &mut Harness, extra: u64) {
    h.shape_override = Some((h.tck + extra, h.tck / 2));
    h.tick(Cmd::Des);
}

#[test]
fn init_clock_cycles_bind_at_a_slow_clock() {
    // DDR3-800D at 2500 ps: 5 tCK (12.5 ns) is the larger of {5 tCK, 10 ns}
    for (n, bad) in [(5u64, false), (4, true)] {
        let mut h = Harness::fast_at(Width::X8, Density::Gb2, "DDR3-800D", 2500);
        h.init_with(
            &MrSetup::default(),
            &InitKnobs {
                stable_periods: Some(n),
                ..InitKnobs::default()
            },
        );
        h.des(2);
        assert_eq!(
            h.rules(),
            if bad {
                set(&[Rule::init_clock])
            } else {
                set(&[])
            },
            "{n} periods: {}",
            h.fmt_viol()
        );
    }
}

#[test]
fn init_clock_time_limit_is_to_the_picosecond() {
    for (shave, bad) in [(0u64, false), (1, true)] {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        h.init_with(
            &MrSetup::default(),
            &InitKnobs {
                stable_periods: Some(8),
                stable_shave_ps: shave,
                ..InitKnobs::default()
            },
        );
        h.des(2);
        assert_eq!(
            h.rules(),
            if bad {
                set(&[Rule::init_clock])
            } else {
                set(&[])
            },
            "shave {shave}: {}",
            h.fmt_viol()
        );
    }
}

#[test]
fn reset_pulse_after_power_up_is_exact() {
    let pulse = fast_options().reset_pulse_ps;
    for (short, bad) in [(0u64, false), (1, true)] {
        let mut h = ready();
        h.cke = false;
        h.des(10);
        let t0 = h.next_rise + 100;
        h.sched_reset(t0, false);
        h.sched_reset(t0 + pulse - short, true);
        h.des(pulse / h.tck + 4);
        assert_eq!(
            h.rules(),
            if bad {
                set(&[Rule::init_reset_pulse])
            } else {
                set(&[])
            },
            "short {short}: {}",
            h.fmt_viol()
        );
    }
}

#[test]
fn tpd_max_and_trefi_limits_to_the_picosecond() {
    // power down for 9 x tREFI + extra ps
    for (extra, bad) in [(0u64, false), (1, true)] {
        let mut h = ready();
        let trefi = h.dev.timings().trefi.ps as u64;
        let trfc = h.dev.timings().t("tRFC(min)").nck as u64;
        for _ in 0..8 {
            let r = h.tick(Cmd::Ref);
            h.until(r + trfc);
        }
        h.cke = false;
        let e = h.tick(Cmd::Des);
        let lim = h.rise_time(e) + 9 * trefi;
        while h.next_rise + h.tck < lim {
            h.tick(Cmd::Des);
        }
        tick_late(&mut h, extra);
        assert_eq!(h.next_rise, lim + extra);
        h.cke = true;
        h.tick(Cmd::Des);
        h.des(10);
        assert_eq!(
            h.rules(),
            if bad { set(&[Rule::tPD_max]) } else { set(&[]) },
            "extra {extra}: {}",
            h.fmt_viol()
        );
    }
    // no REF for 9 x tREFI + extra ps
    for (extra, bad) in [(0u64, false), (1, true)] {
        let mut h = ready();
        let lim = 9 * h.dev.timings().trefi.ps;
        // the tick at debt = lim - 2 tCK is lengthened: the next rising edge lands at debt = lim + extra
        while h.dev.refresh_debt_ps() + 2 * (h.tck as i64) < lim {
            h.tick(Cmd::Des);
        }
        assert_eq!(h.dev.refresh_debt_ps() + 2 * h.tck as i64, lim);
        tick_late(&mut h, extra);
        h.tick(Cmd::Des);
        assert_eq!(h.dev.refresh_debt_ps(), lim + extra as i64);
        assert_eq!(
            h.rules(),
            if bad {
                set(&[Rule::tREFI_postpone])
            } else {
                set(&[])
            },
            "extra {extra}: {}",
            h.fmt_viol()
        );
    }
}

#[test]
fn pull_in_is_limited_to_eight() {
    // ten back-to-back REF: the debt is clamped at -8 x tREFI, so 17 x tREFI later (not 18, not 16) a 9th refresh interval is missed
    let mut h = ready();
    let trfc = h.dev.timings().t("tRFC(min)").nck as u64;
    let mut last = 0;
    for _ in 0..10 {
        last = h.tick(Cmd::Ref);
        h.until(last + trfc);
    }
    h.assert_clean();
    let trefi = h.dev.timings().trefi.ps as u64;
    let mut n = 0u64;
    while h.rules().is_empty() && n < 20 * trefi / h.tck {
        h.tick(Cmd::Des);
        n += 1;
    }
    assert_eq!(h.rules(), set(&[Rule::tREFI_postpone]));
    let cycles = h.dev.cycle() - last;
    assert_eq!(
        cycles,
        17 * trefi / h.tck + 1,
        "first violation 17 x tREFI + 1 clock after the last REF"
    );
}

#[test]
fn odth8_after_a_bl8_write_registered_with_odt_high() {
    for (bad, rules) in [(false, set(&[])), (true, set(&[Rule::odth]))] {
        let mut h = opened(&MrSetup {
            rtt_nom: 1,
            ..MrSetup::default()
        });
        h.odt = true;
        let w = h.write(wr0(), &[1, 2, 3, 4, 5, 6, 7, 8], &WriteOpts::default());
        let t = h.dev.timings().t("ODTH8").nck as u64;
        h.until(w + t - bad as u64);
        h.odt = false;
        h.tick(Cmd::Des);
        h.des(40);
        assert_eq!(h.rules(), rules, "{}", h.fmt_viol());
    }
}

#[test]
fn asynchronous_odt_delays_are_the_pd_windows_rounded_up() {
    // slow-exit precharge power down: RTT turns on / off tAONPD / tAOFPD (2 ns) after ODT, rounded up to clocks
    for (bin, tck, want) in [("DDR3-1066E", 2000u32, 1u64), ("DDR3-1066E", 1999, 2)] {
        let cfg = Config::new(Width::X8, Density::Gb2, bin, tck)
            .unwrap()
            .with_options(fast_options());
        let mut h = Harness::new(cfg);
        h.init(&MrSetup {
            rtt_nom: 1,
            ppd_fast: false,
            ..MrSetup::default()
        });
        h.cke = false;
        h.tick(Cmd::Des);
        h.des(3);
        h.odt = true;
        let c = h.tick(Cmd::Des);
        h.until(c + 4);
        h.odt = false;
        let low = h.tick(Cmd::Des);
        h.des(6);
        let on = h.rtt_log.iter().find(|x| x.1 == 60).expect("RTT on").0;
        let off = h.rtt_log.iter().rfind(|x| x.1 == 0).expect("RTT off").0;
        // the log time is the time of the CK edge at which the output changed (turn-on at the rising edge, turn-off mid-clock)
        assert_eq!(on, h.rise_time(c + want), "on, {tck} ps");
        assert_eq!(
            off,
            h.rise_time(low) + want * h.tck + h.tck / 2,
            "off, {tck} ps"
        );
        h.assert_clean();
    }
}

#[test]
fn dll_off_needs_the_8ns_clock_to_the_picosecond() {
    for (tck, bad) in [(8000u32, false), (7999, true)] {
        let cfg = Config::new_dll_off(Width::X8, Density::Gb2, "DDR3-1600K", tck)
            .unwrap()
            .with_options(Options {
                reset_to_cke_ps: 200_000,
                ..fast_options()
            });
        let mut h = Harness::new(cfg);
        h.init_with(
            &MrSetup {
                dll_enable: false,
                ..MrSetup::default()
            },
            &InitKnobs::default(),
        );
        h.des(2);
        assert_eq!(
            h.rules(),
            if bad { set(&[Rule::dll_off]) } else { set(&[]) },
            "tCK {tck}: {}",
            h.fmt_viol()
        );
    }
}

#[test]
fn cpded_covers_the_first_edge_only() {
    let mut h = ready();
    h.cke = false;
    h.tick(Cmd::Des);
    h.tick(Cmd::Des);
    h.tick(Cmd::Act { ba: 0, row: 1 });
    h.des(2);
    assert!(h.rules().is_empty(), "{}", h.fmt_viol());
}

/// The minimum side of the windows the CHK suite pins on their maximum side.
#[test]
fn minimum_sides_of_strobe_and_clock_windows() {
    let d8 = [1u32, 2, 3, 4, 5, 6, 7, 8];
    let frac_floor = |micro: i64, tck: i64| (micro * tck).div_euclid(1_000_000);
    // tDQSS min: the DQS rising edge may lead CK by 0.27 tCK
    for (extra, bad) in [(0i64, false), (1, true)] {
        let mut h = opened(&MrSetup::default());
        let m = h.dev.timings().frac("tDQSS").0.unwrap();
        let lim = -frac_floor(-m, h.tck as i64);
        h.write(
            wr0(),
            &d8,
            &WriteOpts {
                shift_all: lim - extra,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        assert_eq!(
            h.rules(),
            if bad { set(&[Rule::tDQSS]) } else { set(&[]) },
            "tDQSS min +{extra}: {}",
            h.fmt_viol()
        );
    }
    // tDQSH / tDQSL min: 0.45 tCK = 562.5 ps -> 563 ps is the shortest legal pulse
    for beat in [1usize, 2] {
        for (extra, bad) in [(0i64, false), (1, true)] {
            let mut h = opened(&MrSetup::default());
            let tck = h.tck as i64;
            let m = h
                .dev
                .timings()
                .frac(if beat == 1 { "tDQSH" } else { "tDQSL" })
                .0
                .unwrap();
            let short = (m * tck + 999_999) / 1_000_000; // ceil
            let by = short - tck / 2 - extra;
            h.write(
                wr0(),
                &d8,
                &WriteOpts {
                    shift_from: Some((beat, by)),
                    ..WriteOpts::default()
                },
            );
            h.des(30);
            let rule = if beat == 1 { Rule::tDQSH } else { Rule::tDQSL };
            assert_eq!(
                h.rules(),
                if bad { set(&[rule]) } else { set(&[]) },
                "{rule:?} min +{extra}: {}",
                h.fmt_viol()
            );
        }
    }
    // tCK(abs) min side: tCK(avg) + tJIT(per) min
    for (extra, bad) in [(0i64, false), (1, true)] {
        let mut h = ready();
        let (jmin, _) = h.dev.timings().jit;
        h.shape_override = Some(((h.tck as i64 + jmin - extra) as u64, h.tck / 2));
        h.tick(Cmd::Des);
        h.des(2);
        assert_eq!(
            h.rules(),
            if bad { set(&[Rule::tCK_abs]) } else { set(&[]) },
            "tCK(abs) min -{extra}: {}",
            h.fmt_viol()
        );
    }
    let _ = Bits::x(1);
}
