// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! EXACT-DDR5: picosecond-exact boundary scenarios of the limits added with the refresh management, MPSM, PPR and DFE features (the technique of
//! crates/lpddr4/tests/exact.rs). Two command edges on a fixed-grid clock are a whole number of clocks apart, so a limit in ps that is not a
//! multiple of tCK (the hPPR programming time, tPGMPST, the nCK limits at one ps) is never separated exactly. Here the clock periods between
//! the two events are shortened by 1 ps each (`Bench::shift_clock`, at most a few hundred picoseconds in total) so the separation is exactly
//! the limit L (legal: no violation) or L - 1 ps (the rule, and only the rule, is reported). The configured tCK is 2 ps above the grade
//! minimum so that tCK(avg) stays inside its bounds. A checker limit of L + 1 ps reports the legal variant; one of L - 1 ps misses the bad one.
mod common;
use common::*;
use ddr5::bench::Bench;
use ddr5::command as c;
use ddr5::{Config, Options, Rule, Width};
use std::collections::BTreeSet;

fn cfg_at(w: Width) -> Config {
    let base = Config::new(w, 16, 4800, 'B').unwrap();
    base.with_tck(base.tck_ps + 2).unwrap()
}

fn start(w: Width) -> Bench {
    ready_opt(cfg_at(w), ppr_opts())
}

/// Idle from the current cycle to cycle `c0 + n`, shortening the first `-delta` periods by 1 ps (`delta` <= 0), so that an event issued there is
/// `n` clocks + `delta` ps after the event at `c0`.
fn gap_exact(b: &mut Bench, c0: i64, n: i64, delta: i64) {
    let mut rem = -delta;
    assert!(rem <= n - 2 || rem == 0, "not enough periods to spread {rem} ps over {n} clocks");
    // the clock is generated lazily: let the edge of the last issued cycle happen before the grid is shifted
    let last = b.rise(b.cyc - 1);
    b.run_until(last + 1);
    while b.cyc < c0 + n {
        if rem > 0 {
            b.shift_clock(-1);
            rem -= 1;
        }
        b.cycle(false, None);
    }
}

/// delta for a limit of `l` ps measured in `n = ceil(l / tck)` clocks
fn ps_delta(b: &Bench, l: i64) -> (i64, i64) {
    let n = (l + b.tck - 1) / b.tck;
    (n, l - n * b.tck)
}

struct Ex {
    label: &'static str,
    rule: Rule,
    f: Box<dyn Fn(i64) -> Vec<ddr5::Violation>>,
}

fn all() -> Vec<Ex> {
    let mut v: Vec<Ex> = vec![];
    // hPPR programming time in ps: 1 us (x4/x8) and 2 us (x16) after the division by PPR_DIV
    for (label, rule, w, name) in [("tPGMa", Rule::tPGMa, Width::X8, "tPGMa"), ("tPGMb", Rule::tPGMb, Width::X16, "tPGMb")] {
        v.push(Ex {
            label,
            rule,
            f: Box::new(move |bad| {
                let mut b = start(w);
                ppr_enter(&mut b, 1);
                let wc = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
                let l = b.dev.tm.min(name).ps / PPR_DIV;
                let (n, d) = ps_delta(&b, l);
                gap_exact(&mut b, wc, n, d - bad);
                b.pre(bank(0, 0));
                finish(b)
            }),
        });
    }
    // hPPR exit to the next valid command: 50 us
    v.push(Ex {
        label: "tPGMPST",
        rule: Rule::tPGMPST,
        f: Box::new(|bad| {
            let mut b = start(Width::X8);
            ppr_enter(&mut b, 1);
            let wc = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
            let n = ck_ps(&b, b.dev.tm.min("tPGMa").ps / PPR_DIV);
            gap(&mut b, wc, n);
            let p = b.cyc;
            b.pre(bank(0, 0));
            let k = b.dev.nck("tRP");
            gap(&mut b, p, k);
            let x = b.cyc;
            b.mrw(23, 0);
            let (n, d) = ps_delta(&b, 50_000_000);
            gap_exact(&mut b, x, n, d - bad);
            b.act(bank(0, 0), 7);
            finish(b)
        }),
    });
    // limits that are a whole number of clocks (13.2 rounding of a ns value): L = nCK x tCK, bad = one picosecond less
    v.push(Ex {
        label: "tMPSMX",
        rule: Rule::tMPSMX,
        f: Box::new(|bad| {
            let mut b = start(Width::X8);
            b.mrw(2, 0x1c);
            b.idle(80);
            let c0 = b.cyc;
            b.mrw(2, 0x14);
            let k = b.dev.nck("tMRD");
            gap_exact(&mut b, c0, k, -bad);
            b.act(bank(0, 0), 5);
            finish(b)
        }),
    });
    v.push(Ex {
        label: "tPGM_Exit",
        rule: Rule::tPGM_Exit,
        f: Box::new(|bad| {
            let mut b = start(Width::X8);
            ppr_enter(&mut b, 2);
            let wc = ppr_write(&mut b, bank(0, 0), 0x55, false, true);
            let n = b.dev.wl() + 8 + b.dev.nck("tWR");
            gap(&mut b, wc, n);
            let p = b.cyc;
            b.pre(bank(0, 0));
            let k = b.dev.nck("tRP");
            gap_exact(&mut b, p, k, -bad);
            b.mrw(23, 0);
            finish(b)
        }),
    });
    v.push(Ex {
        label: "tPGM_sPPR",
        rule: Rule::tPGM_sPPR,
        f: Box::new(|bad| {
            let mut b = start(Width::X8);
            ppr_enter(&mut b, 2);
            let wc = ppr_write(&mut b, bank(0, 0), 0x55, false, true);
            let n = b.dev.wl() + 8 + b.dev.nck("tWR");
            gap_exact(&mut b, wc, n, -bad);
            b.pre(bank(0, 0));
            finish(b)
        }),
    });
    v.push(Ex {
        label: "tDFE",
        rule: Rule::tDFE,
        f: Box::new(|bad| {
            let mut b = start(Width::X8);
            let c0 = b.cyc;
            b.mrw(0x81, 0x85);
            b.idle(b.dev.nck("tMRD") + 1);
            b.act(bank(0, 0), 5);
            let k = b.dev.nck("tDFE");
            gap_exact(&mut b, c0, k, -bad);
            b.rd(bank(0, 0), 0, false, false);
            finish(b)
        }),
    });
    v.push(Ex {
        label: "tRFM",
        rule: Rule::tRFM,
        f: Box::new(|bad| {
            let mut b = start(Width::X8);
            let c0 = b.cyc;
            b.cmd1(c::enc_rfmab());
            let k = b.dev.nck("tRFC1");
            gap_exact(&mut b, c0, k, -bad);
            b.act(bank(0, 0), 5);
            finish(b)
        }),
    });
    v.push(Ex {
        label: "tPGMPST_sPPR",
        rule: Rule::tPGMPST_sPPR,
        f: Box::new(|bad| {
            let mut b = start(Width::X8);
            ppr_enter(&mut b, 2);
            let wc = ppr_write(&mut b, bank(0, 0), 0x55, false, true);
            let n = b.dev.wl() + 8 + b.dev.nck("tWR");
            gap(&mut b, wc, n);
            let p = b.cyc;
            b.pre(bank(0, 0));
            let k = b.dev.nck("tRP");
            gap(&mut b, p, k);
            let x = b.cyc;
            b.mrw(23, 0);
            let k = b.dev.nck("tMRD");
            gap_exact(&mut b, x, k, -bad);
            b.act(bank(0, 0), 7);
            finish(b)
        }),
    });
    v
}

#[test]
fn picosecond_exact_boundaries() {
    let mut fails = vec![];
    let cases = all();
    for e in &cases {
        let pos = (e.f)(0);
        if !pos.is_empty() {
            fails.push(format!("{}: legal variant (exactly L ps) not clean:\n{}", e.label, dump(&pos)));
        }
        let neg = (e.f)(1);
        let got: BTreeSet<_> = neg.iter().map(|x| x.rule).collect();
        let want: BTreeSet<_> = [e.rule].into_iter().collect();
        if got != want {
            fails.push(format!("{}: L - 1 ps reported {:?}, wanted {:?}\n{}", e.label, got, want, dump(&neg)));
        }
    }
    assert!(fails.is_empty(), "{} of {} cases failed:\n{}", fails.len(), cases.len(), fails.join("\n"));
    let _ = Options::default();
}
