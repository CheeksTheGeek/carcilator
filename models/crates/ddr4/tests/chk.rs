// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-DDR4: for every core rule a negative test one nCK (or one ps step for ps rules) inside the limit that reports
//! exactly that rule, and a positive test at the limit that reports nothing. Rules that cannot be violated alone are
//! listed with the rules that necessarily fire with them (see README "Shadowed rules").

mod common;
use common::*;
use ddr4::{Bits, Config, Density, EyeCfg, Options, Owner, Rule, Width};
use std::collections::BTreeSet;

type Case = (Rule, &'static [Rule], Box<dyn Fn(bool) -> Harness>);

fn ready(s: &MrSetup) -> Harness {
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(s);
    h.assert_clean();
    h
}

fn d() -> MrSetup {
    MrSetup::default()
}

fn nck(h: &Harness, name: &str) -> u64 {
    h.dev.timings().t(name).nck as u64
}

/// `limit - bad` clocks after `from`.
fn gap(from: u64, limit: u64, bad: bool) -> u64 {
    from + limit - bad as u64
}

/// The largest ps value <= micro/1e6 x tCK (exact).
fn frac_floor(micro: i64, tck: i64) -> i64 {
    (micro * tck).div_euclid(1_000_000)
}

/// The smallest ps value >= micro/1e6 x tCK.
fn frac_ceil(micro: i64, tck: i64) -> i64 {
    -((-micro * tck).div_euclid(1_000_000))
}

fn act(h: &mut Harness, bg: u32, ba: u32) -> u64 {
    h.tick(Cmd::Act { bg, ba, row: 1 })
}

fn rd(bg: u32, ba: u32) -> Cmd {
    Cmd::Rd {
        bg,
        ba,
        col: 0,
        ap: false,
        bc4: Some(false),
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

const D8: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

/// Activate bank (bg, ba) and wait tRCD.
fn opened(s: &MrSetup, bg: u32, ba: u32) -> (Harness, u64) {
    let mut h = ready(s);
    let a = act(&mut h, bg, ba);
    let t = h.dev.timings().core.trcd.nck as u64;
    h.until(a + t);
    (h, a)
}

/// Self refresh entered and exited with a running clock; returns (harness, SRX cycle).
fn after_srx(s: &MrSetup) -> (Harness, u64) {
    let mut h = ready(s);
    h.cke = false;
    let e = h.tick(Cmd::Ref { bg0: false });
    h.until(e + nck(&h, "tCKESR") + 2);
    h.cke = true;
    let x = h.tick(Cmd::Des);
    (h, x)
}

fn in_pd(s: &MrSetup) -> (Harness, u64) {
    let mut h = ready(s);
    h.cke = false;
    let e = h.tick(Cmd::Des);
    (h, e)
}

fn pdx(h: &mut Harness, at: u64) -> u64 {
    h.until(at);
    h.cke = true;
    h.tick(Cmd::Des)
}

fn pde(h: &mut Harness, at: u64) -> u64 {
    h.until(at);
    h.cke = false;
    let e = h.tick(Cmd::Des);
    h.des(4);
    e
}

fn mrs_same(h: &Harness, mr: u32) -> Cmd {
    Cmd::Mrs {
        mr,
        op: h.dev.mode_registers().op[mr as usize],
    }
}

fn cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // ------------------------------------------------------------ bank timing
    case!(Rule::tRCD, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0, 0);
        let t = h.dev.timings().core.trcd.nck as u64;
        h.at_cycle(gap(a, t, bad), rd(0, 0));
        h.des(40);
        h
    });
    case!(Rule::tRP, &[], |bad| {
        let mut h = ready(&d());
        let core = h.dev.timings().core;
        let a = act(&mut h, 0, 0);
        let p = h.at_cycle(a + core.tras.nck as u64 + 5, Cmd::Pre { bg: 0, ba: 0 });
        h.at_cycle(
            gap(p, core.trp.nck as u64, bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 2,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tRAS, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0, 0);
        let t = h.dev.timings().core.tras.nck as u64;
        h.at_cycle(gap(a, t, bad), Cmd::Pre { bg: 0, ba: 0 });
        h.des(4);
        h
    });
    case!(Rule::tRC, &[], |bad| {
        // DDR4-3200W at tCK 780 ps: nRC 58 > nRAS 41 + nRP 16, so tRC binds alone.
        let mut h = Harness::fast_at(Width::X8, Density::Gb8, "DDR4-3200W", 780);
        h.init(&d());
        let core = h.dev.timings().core;
        assert!(core.trc.nck > core.tras.nck + core.trp.nck);
        let a = act(&mut h, 0, 0);
        let p = h.at_cycle(a + core.tras.nck as u64, Cmd::Pre { bg: 0, ba: 0 });
        let _ = p;
        h.at_cycle(
            gap(a, core.trc.nck as u64, bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 2,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tRAS_max, &[], |bad| {
        let mut h = ready(&d());
        let trfc = nck(&h, "tRFC1(min)");
        for _ in 0..8 {
            let r = h.tick(Cmd::Ref { bg0: false });
            h.until(r + trfc);
        }
        let max = h.dev.timings().core.tras_max.nck as u64;
        let a = act(&mut h, 0, 0);
        h.at_cycle(a + max + bad as u64, Cmd::Pre { bg: 0, ba: 0 });
        h.des(4);
        h
    });
    case!(Rule::tRRD_S, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0, 0);
        let t = nck(&h, "tRRD_S");
        h.at_cycle(
            gap(a, t, bad),
            Cmd::Act {
                bg: 1,
                ba: 0,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tRRD_L, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0, 0);
        let t = nck(&h, "tRRD_L");
        h.at_cycle(
            gap(a, t, bad),
            Cmd::Act {
                bg: 0,
                ba: 1,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tFAW, &[], |bad| {
        let mut h = ready(&d());
        let s = nck(&h, "tRRD_S");
        let a = act(&mut h, 0, 0);
        for bg in 1..4 {
            h.at_cycle(a + s * bg as u64, Cmd::Act { bg, ba: 0, row: 1 });
        }
        let t = nck(&h, "tFAW");
        h.at_cycle(
            gap(a, t, bad),
            Cmd::Act {
                bg: 0,
                ba: 1,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tCCD_S, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let a = act(&mut h, 1, 0);
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let r = h.tick(rd(0, 0));
        let t = nck(&h, "tCCD_S");
        h.at_cycle(gap(r, t, bad), rd(1, 0));
        h.des(40);
        h
    });
    case!(Rule::tCCD_L, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let r = h.tick(rd(0, 0));
        let t = nck(&h, "tCCD_L");
        h.at_cycle(
            gap(r, t, bad),
            Cmd::Rd {
                bg: 0,
                ba: 0,
                col: 8,
                ap: false,
                bc4: Some(false),
            },
        );
        h.des(40);
        h
    });
    case!(Rule::tCCD_pre2, &[], |bad| {
        // 2 tCK read preamble: tCCD 5 is not allowed, 6 is.
        let s = MrSetup { rpre2: true, ..d() };
        let (mut h, _) = opened(&s, 0, 0);
        let a = act(&mut h, 1, 0);
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let r = h.tick(rd(0, 0));
        h.at_cycle(r + 6 - bad as u64, rd(1, 0));
        h.des(40);
        h
    });
    case!(Rule::tWTR_S, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let a = act(&mut h, 1, 0);
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let w = h.write(wr(0, 0), &D8, &WriteOpts::default());
        let lim = h.cwl as u64 + 4 + nck(&h, "tWTR_S");
        h.at_cycle(gap(w, lim, bad), rd(1, 0));
        h.des(40);
        h
    });
    case!(Rule::tWTR_L, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let a = act(&mut h, 0, 1);
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let w = h.write(wr(0, 0), &D8, &WriteOpts::default());
        let lim = h.cwl as u64 + 4 + nck(&h, "tWTR_L");
        h.at_cycle(gap(w, lim, bad), rd(0, 1));
        h.des(40);
        h
    });
    case!(Rule::tRTW, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let a = act(&mut h, 1, 0);
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let r = h.tick(rd(0, 0));
        let lat = *h.dev.latency();
        let lim = (lat.rl() + 4 - lat.wl() + 2) as u64;
        h.until(gap(r, lim, bad));
        h.write(wr(1, 0), &D8, &WriteOpts::default());
        h.des(40);
        h
    });
    case!(Rule::tRTP, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0, 0);
        let r = h.at_cycle(a + h.dev.timings().core.tras.nck as u64, rd(0, 0));
        let t = nck(&h, "tRTP");
        h.at_cycle(gap(r, t, bad), Cmd::Pre { bg: 0, ba: 0 });
        h.des(40);
        h
    });
    case!(Rule::tWR, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let w = h.write(wr(0, 0), &D8, &WriteOpts::default());
        let lim = h.dev.latency().wl() as u64 + 4 + nck(&h, "tWR");
        h.at_cycle(gap(w, lim, bad), Cmd::Pre { bg: 0, ba: 0 });
        h.des(20);
        h
    });
    case!(Rule::tDAL, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let w = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: true,
                bc4: Some(false),
            },
            &D8,
            &WriteOpts::default(),
        );
        let lat = *h.dev.latency();
        let lim = lat.wl() as u64 + 4 + h.dev.timings().t_lat("tDAL(min)", &lat).nck as u64;
        h.at_cycle(
            gap(w, lim, bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 3,
            },
        );
        h.des(4);
        h
    });
    // ------------------------------------------------------------ MRS
    case!(Rule::tMRD, &[], |bad| {
        let mut h = ready(&d());
        let m = {
            let c = mrs_same(&h, 5);
            h.tick(c)
        };
        let t = nck(&h, "tMRD");
        let c = mrs_same(&h, 5);
        h.at_cycle(gap(m, t, bad), c);
        h.des(30);
        h
    });
    case!(Rule::tMOD, &[], |bad| {
        let mut h = ready(&d());
        let m = {
            let c = mrs_same(&h, 5);
            h.tick(c)
        };
        let t = nck(&h, "tMOD");
        h.at_cycle(
            gap(m, t, bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    // ------------------------------------------------------------ refresh
    case!(Rule::tRFC, &[], |bad| {
        let mut h = ready(&d());
        let r = h.tick(Cmd::Ref { bg0: false });
        let t = nck(&h, "tRFC1(min)");
        h.at_cycle(
            gap(r, t, bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tREFI_postpone, &[], |bad| {
        let mut h = ready(&d());
        let lim = 9 * h.dev.timings().t("tREFI1").ps;
        let tck = h.tck as i64;
        while h.dev.refresh_debt_ps() + 2 * tck <= lim {
            h.tick(Cmd::Des);
        }
        if bad {
            h.tick(Cmd::Des);
        }
        h.tick(Cmd::Ref { bg0: false });
        h.des(4);
        h
    });
    case!(Rule::tREFI_burst, &[], |bad| {
        let mut h = ready(&d());
        let trfc = nck(&h, "tRFC1(min)");
        let win = (2 * h.dev.timings().t("tREFI1").ps as u64).div_ceil(h.tck);
        let first = h.tick(Cmd::Ref { bg0: false });
        let mut c = first;
        for _ in 0..15 {
            c += trfc;
            h.at_cycle(c, Cmd::Ref { bg0: false });
        }
        // 17th REF: allowed once the first leaves the 2 x tREFI window.
        h.at_cycle(first + win - bad as u64, Cmd::Ref { bg0: false });
        h.des(4);
        h
    });
    case!(Rule::fgr_rate_change, &[], |bad| {
        let mut h = ready(&MrSetup { fgr: 5, ..d() });
        let trfc2 = nck(&h, "tRFC2(min)");
        let r = h.tick(Cmd::Ref { bg0: true });
        let mut c = r + trfc2;
        if !bad {
            h.at_cycle(c, Cmd::Ref { bg0: true });
            c += trfc2;
        }
        h.at_cycle(c, Cmd::Ref { bg0: false });
        h.des(4);
        h
    });
    case!(Rule::srx_extra_ref, &[], |bad| {
        let (mut h, x) = after_srx(&d());
        let mut c = x + nck(&h, "tXSDLL");
        if !bad {
            h.at_cycle(x + nck(&h, "tXS"), Cmd::Ref { bg0: false });
            c = c.max(x + nck(&h, "tXS") + nck(&h, "tRFC1(min)"));
        }
        h.until(c);
        h.cke = false;
        h.tick(Cmd::Ref { bg0: false });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ self refresh
    case!(Rule::tXS, &[], |bad| {
        let (mut h, x) = after_srx(&d());
        let t = nck(&h, "tXS");
        h.at_cycle(
            gap(x, t, bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tXS_FAST, &[], |bad| {
        let (mut h, x) = after_srx(&d());
        let t = nck(&h, "tXS_FAST(min)");
        h.at_cycle(gap(x, t, bad), Cmd::Zqcs);
        h.des(4);
        h
    });
    case!(Rule::tXS_ABORT, &[], |bad| {
        let (mut h, x) = after_srx(&MrSetup {
            sr_abort: true,
            ..d()
        });
        let t = nck(&h, "tXS_ABORT(min)");
        h.at_cycle(
            gap(x, t, bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tXSDLL, &[], |bad| {
        let (mut h, x) = after_srx(&d());
        let a = h.at_cycle(
            x + nck(&h, "tXS"),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        let _ = a;
        let t = nck(&h, "tXSDLL");
        h.at_cycle(gap(x, t, bad), rd(0, 0));
        h.des(40);
        h
    });
    case!(Rule::tCKESR, &[], |bad| {
        let mut h = ready(&d());
        h.cke = false;
        let e = h.tick(Cmd::Ref { bg0: false });
        h.until(gap(e, nck(&h, "tCKESR"), bad));
        h.cke = true;
        h.tick(Cmd::Des);
        h.des(4);
        h
    });
    case!(Rule::tCKSRE, &[], |bad| {
        let mut h = ready(&d());
        h.cke = false;
        h.tick(Cmd::Ref { bg0: false });
        h.des(nck(&h, "tCKSRE") - bad as u64);
        h.stop_clock(1_000_000);
        h.des(nck(&h, "tCKSRX") + 2);
        h.cke = true;
        h.tick(Cmd::Des);
        h.des(4);
        h
    });
    case!(Rule::tCKSRX, &[], |bad| {
        let mut h = ready(&d());
        h.cke = false;
        h.tick(Cmd::Ref { bg0: false });
        h.des(nck(&h, "tCKSRE"));
        h.stop_clock(1_000_000);
        h.des(nck(&h, "tCKSRX") - bad as u64);
        h.cke = true;
        h.tick(Cmd::Des);
        h.des(4);
        h
    });
    // ------------------------------------------------------------ power down
    case!(Rule::tCKE, &[], |bad| {
        let (mut h, e) = in_pd(&d());
        let x = pdx(&mut h, e + 20);
        let n = nck(&h, "tCKE");
        pde(&mut h, gap(x, n, bad));
        h
    });
    case!(Rule::tPD, &[], |bad| {
        let (mut h, e) = in_pd(&d());
        let n = nck(&h, "tPD");
        pdx(&mut h, gap(e, n, bad));
        h.des(10);
        h
    });
    case!(Rule::tPD_max, &[], |bad| {
        let mut h = ready(&d());
        let trfc = nck(&h, "tRFC1(min)");
        let mut c = h.dev.cycle() + 1;
        for _ in 0..8 {
            h.at_cycle(c, Cmd::Ref { bg0: false });
            c += trfc;
        }
        h.until(c);
        let (_, _) = (0, 0);
        h.cke = false;
        let e = h.tick(Cmd::Des);
        let n = (9 * h.dev.timings().t("tREFI1").ps as u64) / h.tck;
        pdx(&mut h, e + n + bad as u64);
        h.des(10);
        h
    });
    case!(Rule::tXP, &[], |bad| {
        let (mut h, e) = in_pd(&d());
        let x = pdx(&mut h, e + 10);
        h.at_cycle(
            gap(x, nck(&h, "tXP"), bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tCPDED, &[], |bad| {
        let (mut h, e) = in_pd(&d());
        // A non-DES (CS_n low) edge at tCPDED after CKE low is inside the window; one later is not.
        h.at_cycle(e + nck(&h, "tCPDED") + !bad as u64, Cmd::Nop);
        h.des(10);
        pdx(&mut h, e + 20);
        h.des(10);
        h
    });
    case!(Rule::tACTPDEN, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0, 0);
        let n = nck(&h, "tACTPDEN");
        pde(&mut h, gap(a, n, bad));
        h
    });
    case!(Rule::tPRPDEN, &[], |bad| {
        let mut h = ready(&d());
        let p = h.tick(Cmd::Pre { bg: 0, ba: 0 });
        let n = nck(&h, "tPRPDEN");
        pde(&mut h, gap(p, n, bad));
        h
    });
    case!(Rule::tREFPDEN, &[], |bad| {
        let mut h = ready(&d());
        let r = h.tick(Cmd::Ref { bg0: false });
        let n = nck(&h, "tREFPDEN");
        pde(&mut h, gap(r, n, bad));
        h
    });
    case!(Rule::tMRSPDEN, &[], |bad| {
        let mut h = ready(&d());
        let m = {
            let c = mrs_same(&h, 5);
            h.tick(c)
        };
        let n = nck(&h, "tMOD");
        pde(&mut h, gap(m, n, bad));
        h
    });
    case!(Rule::tRDPDEN, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let r = h.tick(rd(0, 0));
        let lim = h.dev.latency().rl() as u64 + 5;
        pde(&mut h, gap(r, lim, bad));
        h
    });
    case!(Rule::tWRPDEN, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let w = h.write(wr(0, 0), &D8, &WriteOpts::default());
        let lim = h.dev.latency().wl() as u64 + 4 + nck(&h, "tWR");
        pde(&mut h, gap(w, lim, bad));
        h
    });
    case!(Rule::tWRAPDEN, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let w = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: true,
                bc4: Some(false),
            },
            &D8,
            &WriteOpts::default(),
        );
        let lim = h.dev.latency().wl() as u64 + 4 + h.wr as u64 + 1;
        pde(&mut h, gap(w, lim, bad));
        h
    });
    case!(Rule::tWRPBC4DEN, &[], |bad| {
        let (mut h, _) = opened(&MrSetup { bl: 2, ..d() }, 0, 0);
        let w = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: false,
                bc4: None,
            },
            &D8[..4],
            &WriteOpts::default(),
        );
        let lim = h.dev.latency().wl() as u64 + 2 + nck(&h, "tWR");
        pde(&mut h, gap(w, lim, bad));
        h
    });
    case!(Rule::tWRAPBC4DEN, &[], |bad| {
        let (mut h, _) = opened(&MrSetup { bl: 2, ..d() }, 0, 0);
        let w = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: true,
                bc4: None,
            },
            &D8[..4],
            &WriteOpts::default(),
        );
        let lim = h.dev.latency().wl() as u64 + 2 + h.wr as u64 + 1;
        pde(&mut h, gap(w, lim, bad));
        h
    });
    // ------------------------------------------------------------ ZQ, DLL
    case!(Rule::tZQinit, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
        let z = h.init_with(
            &d(),
            &InitKnobs {
                stop_at_zqcl: true,
                ..InitKnobs::default()
            },
        );
        let t = nck(&h, "tZQinit");
        let c = mrs_same(&h, 5);
        h.at_cycle(gap(z, t, bad), c);
        h.des(30);
        h
    });
    case!(Rule::tZQoper, &[], |bad| {
        let mut h = ready(&d());
        let z = h.tick(Cmd::Zqcl);
        h.at_cycle(
            gap(z, nck(&h, "tZQoper"), bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tZQCS, &[], |bad| {
        let mut h = ready(&d());
        let z = h.tick(Cmd::Zqcs);
        h.at_cycle(
            gap(z, nck(&h, "tZQCS"), bad),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::tDLLK, &[], |bad| {
        let mut h = ready(&d());
        let m = {
            let c = mrs_same(&h, 0);
            h.tick(c)
        }; // MR0 with DLL reset (A8 = 1)
        let a = h.at_cycle(
            m + nck(&h, "tMOD"),
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
        );
        let _ = a;
        h.at_cycle(gap(m, nck(&h, "tDLLK"), bad), rd(0, 0));
        h.des(40);
        h
    });
    // ------------------------------------------------------------ initialization
    case!(Rule::init_no_reset, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
        if bad {
            h.init_with(
                &d(),
                &InitKnobs {
                    no_reset: true,
                    ..InitKnobs::default()
                },
            );
        } else {
            h.init(&d());
        }
        h
    });
    case!(Rule::init_reset_pulse, &[], |bad| {
        // RESET_n released in a CK-low phase (23 tCK + 500 ps) so the release time is exact.
        let need = 23 * 833 + 500;
        let opts = Options {
            reset_power_up_ps: need,
            ..Options::fast_init(need, 20_000)
        };
        let mut h = Harness::new(
            Config::with_options(Width::X8, Density::Gb8, "DDR4-2400R", 833, opts).unwrap(),
        );
        h.init_with(
            &d(),
            &InitKnobs {
                reset_low_ps: Some(need - bad as u64),
                ..InitKnobs::default()
            },
        );
        h
    });
    case!(Rule::init_cke_before_reset, &[], |bad| {
        // Release at 23 tCK + 500 ps and CKE low 10 ns before: both in CK-low phases.
        let rel = 23 * 833 + 500;
        let opts = Options::fast_init(rel, 20_000);
        let mut h = Harness::new(
            Config::with_options(Width::X8, Density::Gb8, "DDR4-2400R", 833, opts).unwrap(),
        );
        let need = h.cfg.options.cke_low_before_reset_ps;
        h.init_with(
            &d(),
            &InitKnobs {
                cke_low_before_reset: Some(need - bad as u64),
                ..InitKnobs::default()
            },
        );
        h
    });
    case!(Rule::init_reset_to_cke, &[], |bad| {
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
                reset_to_cke_short: bad,
                ..InitKnobs::default()
            },
        );
        h
    });
    case!(Rule::init_clock, &[], |bad| {
        // 5 tCK and 10 ns of stable clock: 13 periods at 833 ps.
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
        h.init_with(
            &d(),
            &InitKnobs {
                stable_periods: Some(13 - bad as u64),
                ..InitKnobs::default()
            },
        );
        h
    });
    case!(Rule::tXPR, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
        h.init_with(
            &d(),
            &InitKnobs {
                txpr_delta: -(bad as i64),
                ..InitKnobs::default()
            },
        );
        h
    });
    case!(Rule::init_mrs_order, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
        let order = if bad {
            [6, 3, 5, 4, 2, 1, 0]
        } else {
            [3, 6, 5, 4, 2, 1, 0]
        };
        h.init_with(
            &d(),
            &InitKnobs {
                order: Some(order),
                ..InitKnobs::default()
            },
        );
        h
    });
    case!(Rule::init_incomplete, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
        let c = if bad {
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            }
        } else {
            Cmd::Des
        };
        h.init_with(
            &d(),
            &InitKnobs {
                before_zqcl: Some(c),
                ..InitKnobs::default()
            },
        );
        h
    });
    case!(Rule::init_cke, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
        h.init_with(
            &d(),
            &InitKnobs {
                stop_after_cke: true,
                ..InitKnobs::default()
            },
        );
        h.des(5);
        h.cke = !bad;
        h.des(3);
        h
    });
    // ------------------------------------------------------------ protocol
    case!(Rule::state, &[], |bad| {
        let mut h = ready(&d());
        if !bad {
            let a = act(&mut h, 0, 0);
            h.until(a + h.dev.timings().core.trcd.nck as u64);
        }
        h.tick(rd(0, 0));
        h.des(40);
        h
    });
    case!(Rule::cmd_illegal, &[], |bad| {
        let mut h = ready(&d());
        h.cke = false;
        h.tick(if bad {
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            }
        } else {
            Cmd::Des
        });
        h.des(10);
        h.cke = true;
        h.des(10);
        h
    });
    case!(Rule::nop_use, &[], |bad| {
        // NOP outside Gear Down / MPSM exit is reported; DES is the idle command.
        let mut h = ready(&d());
        h.tick(if bad { Cmd::Nop } else { Cmd::Des });
        h.des(4);
        h
    });
    case!(Rule::cmd_rfu, &[], |bad| {
        let mut h = ready(&d());
        // RAS_n/CAS_n/WE_n = L,H,H.
        h.tick_raw(if bad { Cmd::Nop } else { Cmd::Des }, |p| {
            if bad {
                p.a.val &= !(1 << 16);
            }
        });
        h.des(4);
        h
    });
    case!(Rule::x_cmd, &[], |bad| {
        let mut h = ready(&d());
        h.tick_raw(Cmd::Des, |p| {
            if bad {
                p.cs_n = Bits::x(1);
            }
        });
        h.des(4);
        h
    });
    case!(Rule::x_clock, &[], |bad| {
        let mut h = ready(&d());
        h.des(2);
        let t = h.t + 10;
        h.at(t, |p| {
            if bad {
                p.ck_t = Bits::x(1);
            }
        });
        let t = h.t + 10;
        h.at(t, |p| p.ck_t = Bits::known(0));
        h.des(4);
        h
    });
    case!(Rule::x_data, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                x_beat: if bad { Some(5) } else { None },
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::mr_reserved, &[], |bad| {
        let mut h = ready(&d());
        let op = h.dev.mode_registers().op[0] | if bad { 3 } else { 0 };
        h.tick(Cmd::Mrs { mr: 0, op });
        h.des(30);
        h
    });
    case!(Rule::mr_cl, &[], |bad| {
        let mut h = ready(&d());
        let cl = if bad { 15 } else { 16 };
        let code = code_for(0, "CAS Latency", |m| m == format!("CL {cl}"));
        let op = set(h.dev.mode_registers().op[0], 0, "CAS Latency", code);
        h.tick(Cmd::Mrs { mr: 0, op });
        h.des(30);
        h
    });
    case!(Rule::mr_cwl, &[], |bad| {
        let mut h = ready(&d());
        let cwl = if bad { 11 } else { 12 };
        let code = code_for(2, "CAS Write Latency", |m| {
            m.starts_with(&format!("CWL {cwl}:"))
        });
        let op = set(h.dev.mode_registers().op[2], 2, "CAS Write Latency", code);
        h.tick(Cmd::Mrs { mr: 2, op });
        h.des(30);
        h
    });
    case!(Rule::mr_wr, &[], |bad| {
        let mut h = ready(&d());
        // tWR = 18 nCK at 2400: WR=16 (code 0011) is one setting below.
        let want = if bad { "WR=16," } else { "WR=18," };
        let code = code_for(0, "WR and RTP", |m| m.starts_with(want));
        let op = set(h.dev.mode_registers().op[0], 0, "WR and RTP", code);
        h.tick(Cmd::Mrs { mr: 0, op });
        h.des(30);
        // The RTP of WR=16 (8) is below tRTP 9 too: the same MR(WR) rule.
        h
    });
    case!(Rule::mr_tccd_l, &[], |bad| {
        let mut h = ready(&d());
        let c = if bad { 5 } else { 6 };
        let code = code_for(6, "tCCD_L", |m| m.starts_with(&format!("tCCD_L min {c} ")));
        let op = set(h.dev.mode_registers().op[6], 6, "tCCD_L", code);
        h.tick(Cmd::Mrs { mr: 6, op });
        h.des(30);
        h
    });
    case!(Rule::mr_combination, &[], |bad| {
        let mut h = ready(&MrSetup { dm: true, ..d() });
        let op = set(h.dev.mode_registers().op[5], 5, "Write DBI", bad as u32);
        h.tick(Cmd::Mrs { mr: 5, op });
        h.des(30);
        h
    });
    // ------------------------------------------------------------ clock
    case!(Rule::tCK_abs, &[], |bad| {
        let mut h = ready(&d());
        let jmax = h
            .dev
            .timings()
            .param("tJIT(per)_tot")
            .unwrap()
            .max
            .time()
            .unwrap()
            .ps as u64;
        h.shape_override = Some((h.tck + jmax + bad as u64, h.tck / 2));
        h.des(4);
        h
    });
    case!(Rule::tCH_abs, &[], |bad| {
        let mut h = ready(&d());
        let m = h.dev.timings().frac("tCH(abs)").0.unwrap();
        let high = frac_ceil(m, h.tck as i64) as u64 - bad as u64;
        h.shape_override = Some((h.tck, high));
        h.des(4);
        h
    });
    case!(Rule::tCL_abs, &[], |bad| {
        let mut h = ready(&d());
        let m = h.dev.timings().frac("tCL(abs)").0.unwrap();
        let low = frac_ceil(m, h.tck as i64) as u64 - bad as u64;
        h.shape_override = Some((h.tck, h.tck - low));
        h.des(4);
        h
    });
    case!(Rule::tIS, &[], |bad| {
        let mut h = ready(&d());
        let tis = h.dev.timings().t("tIS(Vref)").ps as u64;
        h.setup_override = Some(tis - bad as u64);
        h.tick(Cmd::Prea);
        h.des(4);
        h
    });
    case!(Rule::tIH, &[], |bad| {
        let mut h = ready(&d());
        let tih = h.dev.timings().t("tIH(Vref)").ps as u64;
        h.hold_override = Some(tih - bad as u64);
        h.tick(Cmd::Prea);
        h.des(4);
        h
    });
    case!(Rule::tIPW, &[], |bad| {
        let mut h = ready(&d());
        let tipw = h.dev.timings().t("tIPW").ps as u64;
        let tis = h.dev.timings().t("tIS(Vref)").ps as u64;
        let setup = tis + 20;
        h.setup_override = Some(setup);
        h.hold_override = Some(tipw - setup - bad as u64);
        h.tick(Cmd::Prea);
        h.des(4);
        h
    });
    // ------------------------------------------------------------ write strobe / data
    case!(Rule::tDQSS, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let m = h.dev.timings().frac("tDQSS").1.unwrap();
        let s = frac_floor(m, h.tck as i64) + bad as i64;
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                shift_all: s,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDSS, &[Rule::tDQSS], |bad| {
        // Shadowed: tDSS 0.18 > 1 - (tDQSS 0.27 + tDQSH 0.54) cannot fail while tDQSS and tDQSH hold.
        let (mut h, _) = opened(&d(), 0, 0);
        let tck = h.tck as i64;
        let m = h.dev.timings().frac("tDSS").0.unwrap();
        let s = if bad {
            tck / 2 - frac_ceil(m, tck) + 1 + (tck - 2 * (tck / 2))
        } else {
            0
        };
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                shift_all: s,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDSH, &[Rule::tDQSS], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let tck = h.tck as i64;
        let m = h.dev.timings().frac("tDSH").0.unwrap();
        let s = if bad {
            -(tck / 2 - frac_ceil(m, tck) + 1)
        } else {
            0
        };
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                shift_all: s,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDQSH, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let tck = h.tck as i64;
        let m = h.dev.timings().frac("tDQSH").1.unwrap();
        let s = frac_floor(m, tck) - tck / 2 + bad as i64;
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                shift_from: Some((1, s)),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDQSL, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let tck = h.tck as i64;
        let m = h.dev.timings().frac("tDQSL").1.unwrap();
        let s = frac_floor(m, tck) - (tck - tck / 2) + bad as i64;
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                shift_from: Some((2, s)),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tWPRE, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let m = h.dev.timings().frac("tWPRE").0.unwrap();
        let p = frac_ceil(m, h.tck as i64) - bad as i64;
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                preamble_ps: Some(p),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tWPST, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let m = h.dev.timings().frac("tWPST").0.unwrap();
        let p = frac_ceil(m, h.tck as i64) - bad as i64;
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                postamble_ps: Some(p),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::wr_strobe, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                no_dqs: bad,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    // The DQ Rx mask (JESD79-4C 13.6 Table 171; crate::eye): bit 0's transition after the DQS edge of beat 0 (hold side) and before the DQS
    // edge of beat 1 (setup side), at the first ps outside the mask (positive) / the last ps inside (negative), at three slews (the fraction
    // of a ps of the boundary differs: a +-1 ps error of the mask width is seen by one of them) and with the default slew of the grade.
    case!(Rule::TdIVW, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let tck = h.tck as i64;
        for slew in [0u32, 1300, 1700] {
            for (rising, hold) in [(true, true), (false, true), (true, false), (false, false)] {
                let e = EyeCfg { vcent_pct_x100: h.dev.effective_vref_pct_x100(), slew_mv_per_ns: slew, ..EyeCfg::default() };
                h.dev.set_eye(e).unwrap();
                let (lo, hi) = h.dev.rx(true).unwrap().bad_k_fs(0, rising);
                let skew = if hold {
                    let k = -((-hi).div_euclid(1000)) - bad as i64;
                    k - (tck / 2 - tck / 4)
                } else {
                    let k = lo.div_euclid(1000) + bad as i64;
                    k + tck / 4
                };
                let data: [u32; 8] = if rising { [0, 1, 1, 1, 1, 1, 1, 1] } else { [1, 0, 0, 0, 0, 0, 0, 0] };
                h.write(wr(0, 0), &data, &WriteOpts { bit_skew: vec![(0, skew)], bit_skew_from: 1, ..WriteOpts::default() });
                h.des(30);
            }
        }
        h
    });
    // TdIPW: bit 0 high for the minimum pulse width (clean) / one ps less (reported).
    case!(Rule::TdIPW, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        let e = EyeCfg { vcent_pct_x100: h.dev.effective_vref_pct_x100(), ..EyeCfg::default() };
        h.dev.set_eye(e).unwrap();
        let w = -((-h.dev.rx(true).unwrap().min_pulse_fs).div_euclid(1000)) - bad as i64;
        let mut t = h.t + 20_000;
        for (dt, v) in [(0u64, 1u32), (w as u64, 0)] {
            t += dt;
            let mut p = h.pins;
            p.dq = Bits::new(v, 0);
            h.dev.eval(t, &p);
            h.pins = p;
        }
        h
    });
    case!(Rule::dq_setup_hold, &[], |bad| {
        let (mut h, _) = opened(&d(), 0, 0);
        h.write(
            wr(0, 0),
            &D8,
            &WriteOpts {
                dq_at_edge: if bad { Some(3) } else { None },
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    v
}

#[test]
fn chk_every_core_rule() {
    run_chk();
}

/// The CHK suite again under the stressed `eval` contract (split CK legs, repeated calls, output loopback).
#[test]
fn chk_every_core_rule_under_eval_stress() {
    set_stress(true);
    run_chk();
    set_stress(false);
}

fn run_chk() {
    let cases = cases();
    let mut failures = Vec::new();
    for (rule, shadow, f) in &cases {
        let pos = f(false);
        if !pos.rules().is_empty() {
            failures.push(format!(
                "{} positive (at the limit) reported:\n{}",
                rule.name(),
                pos.fmt_viol()
            ));
        }
        let neg = f(true);
        let mut want: BTreeSet<Rule> = BTreeSet::from([*rule]);
        want.extend(shadow.iter().copied());
        if neg.rules() != want {
            failures.push(format!(
                "{} negative (one step inside) reported {:?}, want {:?}:\n{}",
                rule.name(),
                neg.rules(),
                want,
                neg.fmt_viol()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} CHK failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!(
        "CHK: {} rules, {} positive + {} negative tests",
        cases.len(),
        cases.len(),
        cases.len()
    );
}

/// Every core rule of the registry has a CHK case, and the case list names no rule twice.
#[test]
fn chk_covers_every_core_rule() {
    let covered: Vec<Rule> = cases().iter().map(|c| c.0).collect();
    let set: BTreeSet<Rule> = covered.iter().copied().collect();
    assert_eq!(set.len(), covered.len(), "duplicate CHK case");
    let core: BTreeSet<Rule> = Rule::ALL
        .iter()
        .copied()
        .filter(|r| r.owner() == Owner::Core)
        .collect();
    let missing: Vec<&str> = core.difference(&set).map(|r| r.name()).collect();
    assert!(
        missing.is_empty(),
        "core rules without a CHK case: {missing:?}"
    );
    assert!(!core.is_empty());
    eprintln!(
        "{} core rules, {} feature-owned rules",
        core.len(),
        Rule::ALL.len() - core.len()
    );
}

/// Every timing.toml parameter is classified (core rule, feature rule, latency, device output, clock statistic).
#[test]
fn every_timing_param_is_classified() {
    let mut names: Vec<&str> = ddr4::generated::TIMING_ROWS
        .iter()
        .map(|r| r.name)
        .collect();
    names.sort();
    names.dedup();
    let unknown: Vec<&&str> = names
        .iter()
        .filter(|n| ddr4::rules::classify_param(n).is_none())
        .collect();
    assert!(
        unknown.is_empty(),
        "unclassified timing.toml parameters: {unknown:?}"
    );
    eprintln!("{} distinct timing.toml parameters classified", names.len());
}
