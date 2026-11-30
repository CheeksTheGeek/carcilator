// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-DDR3: for every core rule a negative test one nCK (or one ps) inside the limit that reports exactly that rule (plus the rules that
//! necessarily fire with it, listed per case), and a positive test at the limit that reports nothing. Rules whose limit is 1 nCK cannot be
//! violated (the earlier edge is the command itself): they have a positive test and the limit is asserted to be 1 (`POSITIVE_ONLY`).

mod common;
use common::*;
use ddr3::mr;
use ddr3::{Bits, Config, Density, EyeCfg, Owner, Rule, Value, Width};
use std::collections::BTreeSet;

type Case = (Rule, &'static [Rule], Box<dyn Fn(bool) -> Harness>);

fn ready(s: &MrSetup) -> Harness {
    let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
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

/// A limit that is a formula of the mode registers (tRDPDEN, tWRPDEN, ...).
fn nckl(h: &Harness, name: &str) -> u64 {
    let tm = h.dev.timings();
    match tm.param(name).unwrap_or_else(|| panic!("row {name}")).min {
        Value::Expr(f) => tm.eval(f, h.dev.latency()).nck as u64,
        Value::Time(t) => t.nck as u64,
        v => panic!("row {name}: {v:?}"),
    }
}

fn ps(h: &Harness, name: &str) -> i64 {
    h.dev.timings().t(name).ps
}

fn gap(from: u64, limit: u64, bad: bool) -> u64 {
    from + limit - bad as u64
}

fn act(h: &mut Harness, ba: u32) -> u64 {
    h.tick(Cmd::Act { ba, row: 1 })
}

fn rd(ba: u32) -> Cmd {
    Cmd::Rd {
        ba,
        col: 0,
        ap: false,
        bc4: Some(false),
    }
}

fn wr(ba: u32) -> Cmd {
    Cmd::Wr {
        ba,
        col: 0,
        ap: false,
        bc4: Some(false),
    }
}

const D8: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

fn opened(s: &MrSetup, ba: u32) -> (Harness, u64) {
    let mut h = ready(s);
    let a = act(&mut h, ba);
    let t = nck(&h, "tRCD");
    h.until(a + t);
    (h, a)
}

fn sre(h: &mut Harness) -> u64 {
    h.cke = false;
    h.tick(Cmd::Ref)
}

fn srx(h: &mut Harness) -> u64 {
    h.cke = true;
    h.tick(Cmd::Des)
}

fn after_srx(s: &MrSetup) -> (Harness, u64) {
    let mut h = ready(s);
    let e = sre(&mut h);
    let w = nck(&h, "tCKESR") + 2;
    h.until(e + w);
    let x = srx(&mut h);
    (h, x)
}

fn pde(h: &mut Harness) -> u64 {
    h.cke = false;
    h.tick(Cmd::Des)
}

fn pdx(h: &mut Harness) -> u64 {
    h.cke = true;
    h.tick(Cmd::Des)
}

fn mrs_same(h: &Harness, m: u32) -> Cmd {
    Cmd::Mrs {
        mr: m,
        op: h.dev.mode_registers().op[m as usize],
    }
}

fn refresh_n(h: &mut Harness, n: u32) {
    let t = nck(h, "tRFC(min)");
    for _ in 0..n {
        let r = h.tick(Cmd::Ref);
        h.until(r + t);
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
        let a = act(&mut h, 0);
        let t = nck(&h, "tRCD");
        h.at_cycle(gap(a, t, bad), rd(0));
        h.des(40);
        h
    });
    case!(Rule::tRP, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let tras = nck(&h, "tRAS");
        let p = h.at_cycle(a + tras + 5, Cmd::Pre { ba: 0 });
        let t = nck(&h, "tRP");
        h.at_cycle(gap(p, t, bad), Cmd::Act { ba: 0, row: 2 });
        h.des(4);
        h
    });
    case!(Rule::tRAS, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let t = nck(&h, "tRAS");
        h.at_cycle(gap(a, t, bad), Cmd::Pre { ba: 0 });
        h.des(4);
        h
    });
    // nRC = nRAS + nRP for every bin and clock (checked by `trc_equals_tras_plus_trp`): tRC cannot be violated without tRP.
    case!(Rule::tRC, &[Rule::tRP], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let tras = nck(&h, "tRAS");
        h.at_cycle(a + tras, Cmd::Pre { ba: 0 });
        let t = nck(&h, "tRC");
        h.at_cycle(gap(a, t, bad), Cmd::Act { ba: 0, row: 2 });
        h.des(4);
        h
    });
    case!(Rule::tRAS_max, &[], |bad| {
        let mut h = ready(&d());
        refresh_n(&mut h, 8);
        let max = h.dev.timings().tmax("tRAS(max)").unwrap().nck as u64;
        let a = act(&mut h, 0);
        h.at_cycle(a + max + bad as u64, Cmd::Pre { ba: 0 });
        h.des(4);
        h
    });
    case!(Rule::tRRD, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let t = nck(&h, "tRRD");
        h.at_cycle(gap(a, t, bad), Cmd::Act { ba: 1, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tFAW, &[], |bad| {
        let mut h = ready(&d());
        let rrd = nck(&h, "tRRD");
        let a = act(&mut h, 0);
        for k in 1..4u64 {
            h.at_cycle(
                a + k * rrd,
                Cmd::Act {
                    ba: k as u32,
                    row: 1,
                },
            );
        }
        let t = nck(&h, "tFAW");
        assert!(t > 4 * rrd);
        h.at_cycle(gap(a, t, bad), Cmd::Act { ba: 4, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tCCD, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let r = h.tick(rd(0));
        let t = nck(&h, "tCCD");
        h.at_cycle(gap(r, t, bad), rd(0));
        h.des(40);
        h
    });
    case!(Rule::tWTR, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let w = h.write(wr(0), &D8, &WriteOpts::default());
        let end = w + h.dev.latency().wl() as u64 + 4;
        let t = nck(&h, "tWTR");
        h.at_cycle(gap(end, t, bad), rd(0));
        h.des(40);
        h
    });
    case!(Rule::tRTW, &[Rule::tWPRE], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let r = h.tick(rd(0));
        let l = *h.dev.latency();
        let t = (l.rl() + nck(&h, "tCCD") as i64 + 2 - l.wl()) as u64;
        h.write_at(gap(r, t, bad), wr(0), &D8, &WriteOpts::default());
        h.des(40);
        h
    });
    case!(Rule::tRTP, &[], |bad| {
        let (mut h, a) = opened(&d(), 0);
        let tras = nck(&h, "tRAS");
        h.until(a + tras);
        let r = h.tick(rd(0));
        let t = nck(&h, "tRTP");
        h.at_cycle(gap(r, t, bad), Cmd::Pre { ba: 0 });
        h.des(40);
        h
    });
    case!(Rule::tWR, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let w = h.write(wr(0), &D8, &WriteOpts::default());
        let end = w + h.dev.latency().wl() as u64 + 4;
        let t = nck(&h, "tWR");
        h.at_cycle(gap(end, t, bad), Cmd::Pre { ba: 0 });
        h.des(10);
        h
    });
    case!(Rule::tDAL, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let w = h.write(
            Cmd::Wr {
                ba: 0,
                col: 0,
                ap: true,
                bc4: Some(false),
            },
            &D8,
            &WriteOpts::default(),
        );
        let end = w + h.dev.latency().wl() as u64 + 4;
        let t = nckl(&h, "tDAL(min)");
        h.at_cycle(gap(end, t, bad), Cmd::Act { ba: 0, row: 2 });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ mode registers
    case!(Rule::tMRD, &[], |bad| {
        let mut h = ready(&d());
        let m = h.tick(mrs_same(&h, 2));
        let t = nck(&h, "tMRD");
        h.at_cycle(gap(m, t, bad), mrs_same(&h, 2));
        h.des(20);
        h
    });
    case!(Rule::tMOD, &[], |bad| {
        let mut h = ready(&d());
        let m = h.tick(mrs_same(&h, 2));
        let t = nck(&h, "tMOD");
        h.at_cycle(gap(m, t, bad), Cmd::Act { ba: 0, row: 1 });
        h.des(20);
        h
    });
    case!(Rule::mr_reserved, &[], |bad| {
        let mut h = ready(&d());
        let op = h.dev.mode_registers().op[2];
        h.tick(Cmd::Mrs {
            mr: if bad { 4 | 2 } else { 2 },
            op,
        });
        h.des(20);
        h
    });
    case!(Rule::mr_cl, &[], |bad| {
        let mut h = ready(&d());
        let wr = h.wr;
        let op = if bad {
            mr::mr0(1, false, 5, wr, true, true)
        } else {
            h.dev.mode_registers().op[0]
        };
        h.tick(Cmd::Mrs { mr: 0, op });
        h.des(20);
        h
    });
    case!(Rule::mr_cwl, &[], |bad| {
        let mut h = ready(&d());
        let op = if bad {
            mr::mr2(0, 5, false, false, 0)
        } else {
            h.dev.mode_registers().op[2]
        };
        h.tick(Cmd::Mrs { mr: 2, op });
        h.des(20);
        h
    });
    case!(Rule::mr_wr, &[], |bad| {
        let mut h = ready(&d());
        let (cl, wrv) = (h.cl, h.wr);
        let op = mr::mr0(1, false, cl, if bad { 5 } else { wrv }, true, true);
        h.tick(Cmd::Mrs { mr: 0, op });
        h.des(20);
        h
    });
    case!(Rule::mr_combination, &[], |bad| {
        let mut h = ready(&d());
        let cwl = h.cwl;
        h.tick(Cmd::Mrs {
            mr: 2,
            op: mr::mr2(0, cwl, bad, true, 0),
        });
        h.des(20);
        h
    });
    case!(Rule::tDLLK, &[], |bad| {
        let mut h = ready(&d());
        let m = h.tick(mrs_same(&h, 0));
        let tmod = nck(&h, "tMOD");
        h.at_cycle(m + tmod, Cmd::Act { ba: 0, row: 1 });
        let t = nck(&h, "tDLLK");
        h.at_cycle(gap(m, t, bad), rd(0));
        h.des(40);
        h
    });
    // ------------------------------------------------------------ refresh
    case!(Rule::tRFC, &[], |bad| {
        let mut h = ready(&d());
        let r = h.tick(Cmd::Ref);
        let t = nck(&h, "tRFC(min)");
        h.at_cycle(gap(r, t, bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tREFI_postpone, &[], |bad| {
        let mut h = ready(&d());
        let lim = 9 * h.dev.timings().trefi.ps;
        while h.dev.refresh_debt_ps() + h.tck as i64 <= lim {
            h.tick(Cmd::Des);
        }
        if bad {
            h.tick(Cmd::Des);
        }
        h
    });
    case!(Rule::tREFI_burst, &[], |bad| {
        let mut h = ready(&d());
        refresh_n(&mut h, 16 + bad as u32);
        h
    });
    // ------------------------------------------------------------ self refresh
    case!(Rule::srx_extra_ref, &[], |bad| {
        let (mut h, x) = after_srx(&d());
        let t = nck(&h, "tXS");
        h.until(x + t);
        if !bad {
            let r = h.tick(Cmd::Ref);
            let f = nck(&h, "tRFC(min)");
            h.until(r + f);
        }
        sre(&mut h);
        h.des(4);
        h
    });
    case!(Rule::tXS, &[], |bad| {
        let (mut h, x) = after_srx(&d());
        let t = nck(&h, "tXS");
        h.at_cycle(gap(x, t, bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tXSDLL, &[Rule::tDLLK], |bad| {
        let (mut h, x) = after_srx(&d());
        let t = nck(&h, "tXS");
        h.at_cycle(x + t, Cmd::Act { ba: 0, row: 1 });
        let t = nck(&h, "tXSDLL");
        h.at_cycle(gap(x, t, bad), rd(0));
        h.des(40);
        h
    });
    case!(Rule::tCKESR, &[], |bad| {
        let mut h = ready(&d());
        let e = sre(&mut h);
        let t = nck(&h, "tCKESR");
        h.until(gap(e, t, bad));
        srx(&mut h);
        h.des(4);
        h
    });
    case!(Rule::tCKSRE, &[], |bad| {
        let mut h = ready(&d());
        let e = sre(&mut h);
        let t = nck(&h, "tCKSRE");
        h.until(e + t + 1 - bad as u64);
        h.stop_clock(3 * h.tck);
        h.tick(Cmd::Des);
        let sx = nck(&h, "tCKSRX");
        h.des(sx + 2);
        srx(&mut h);
        h.des(4);
        h
    });
    case!(Rule::tCKSRX, &[], |bad| {
        let mut h = ready(&d());
        let e = sre(&mut h);
        let t = nck(&h, "tCKSRE");
        h.until(e + t + 1);
        h.stop_clock(3 * h.tck);
        h.tick(Cmd::Des);
        let sx = nck(&h, "tCKSRX");
        h.des(sx - 1 - bad as u64);
        srx(&mut h);
        h.des(4);
        h
    });
    // ------------------------------------------------------------ power down
    case!(Rule::tCKE, &[], |bad| {
        let mut h = ready(&d());
        let e = pde(&mut h);
        let p = nck(&h, "tPD");
        h.until(e + p);
        let x = pdx(&mut h);
        let t = nck(&h, "tCKE");
        h.until(gap(x, t, bad));
        pde(&mut h);
        h.des(2);
        h
    });
    case!(Rule::tPD, &[], |bad| {
        let mut h = ready(&d());
        let e = pde(&mut h);
        let p = nck(&h, "tPD");
        h.until(gap(e, p, bad));
        pdx(&mut h);
        h.des(10);
        h
    });
    case!(Rule::tPD_max, &[], |bad| {
        let mut h = ready(&d());
        refresh_n(&mut h, 8);
        let e = pde(&mut h);
        let lim = h.rise_time(e) + 9 * h.dev.timings().trefi.ps as u64;
        while h.rise_time(h.dev.cycle() + 1) < lim {
            h.tick(Cmd::Des);
        }
        if bad {
            h.tick(Cmd::Des);
        }
        pdx(&mut h);
        h.des(10);
        h
    });
    case!(Rule::tXP, &[], |bad| {
        let mut h = ready(&d());
        let e = pde(&mut h);
        let p = nck(&h, "tPD");
        h.until(e + p);
        let x = pdx(&mut h);
        let t = nck(&h, "tXP");
        h.at_cycle(gap(x, t, bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tXPDLL, &[], |bad| {
        let mut h = ready(&MrSetup {
            ppd_fast: false,
            ..d()
        });
        let e = pde(&mut h);
        let p = nck(&h, "tPD");
        h.until(e + p);
        let x = pdx(&mut h);
        let t = nck(&h, "tXP");
        h.at_cycle(x + t, Cmd::Act { ba: 0, row: 1 });
        let t = nck(&h, "tXPDLL");
        h.at_cycle(gap(x, t, bad), rd(0));
        h.des(40);
        h
    });
    case!(Rule::tCPDED, &[], |bad| {
        let mut h = ready(&d());
        h.cke = false;
        h.tick(Cmd::Des);
        h.tick(if bad {
            Cmd::Act { ba: 0, row: 1 }
        } else {
            Cmd::Des
        });
        h.des(4);
        h
    });
    case!(Rule::tMRSPDEN, &[], |bad| {
        let mut h = ready(&d());
        let m = h.tick(mrs_same(&h, 2));
        let t = nckl(&h, "tMRSPDEN");
        h.until(gap(m, t, bad));
        pde(&mut h);
        h.des(2);
        h
    });
    case!(Rule::tRDPDEN, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let r = h.tick(rd(0));
        let t = nckl(&h, "tRDPDEN");
        h.until(gap(r, t, bad));
        pde(&mut h);
        h.des(2);
        h
    });
    for (rule, name, ap, fixed) in [
        (Rule::tWRPDEN, "tWRPDEN", false, false),
        (Rule::tWRAPDEN, "tWRAPDEN", true, false),
        (Rule::tWRPBC4DEN, "tWRPBC4DEN", false, true),
        (Rule::tWRAPBC4DEN, "tWRAPBC4DEN", true, true),
    ] {
        v.push((
            rule,
            &[],
            Box::new(move |bad| {
                let (mut h, _) = opened(
                    &MrSetup {
                        bl: if fixed { 2 } else { 1 },
                        ..d()
                    },
                    0,
                );
                let data: &[u32] = if fixed { &D8[..4] } else { &D8 };
                let bc4 = if fixed { None } else { Some(false) };
                let w = h.write(
                    Cmd::Wr {
                        ba: 0,
                        col: 0,
                        ap,
                        bc4,
                    },
                    data,
                    &WriteOpts::default(),
                );
                let t = nckl(&h, name);
                h.until(gap(w, t, bad));
                pde(&mut h);
                h.des(2);
                h
            }),
        ));
    }
    // ------------------------------------------------------------ ZQ
    case!(Rule::tZQinit, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        let z = h.init_with(
            &d(),
            &InitKnobs {
                stop_at_zqcl: true,
                ..InitKnobs::default()
            },
        );
        let t = nck(&h, "tZQinit");
        h.at_cycle(gap(z, t, bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tZQoper, &[], |bad| {
        let mut h = ready(&d());
        let z = h.tick(Cmd::Zqcl);
        let t = nck(&h, "tZQoper");
        h.at_cycle(gap(z, t, bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tZQCS, &[], |bad| {
        let mut h = ready(&d());
        let z = h.tick(Cmd::Zqcs);
        let t = nck(&h, "tZQCS");
        h.at_cycle(gap(z, t, bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ initialization
    case!(Rule::init_no_reset, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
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
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        let need = h.cfg.options.reset_power_up_ps;
        h.init_with(
            &d(),
            &InitKnobs {
                reset_low_ps: Some(need - bad as u64),
                ..InitKnobs::default()
            },
        );
        h.des(2);
        h
    });
    case!(Rule::init_cke_before_reset, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        let need = h.cfg.options.cke_low_before_reset_ps;
        h.init_with(
            &d(),
            &InitKnobs {
                cke_low_before_reset: Some(need - bad as u64),
                ..InitKnobs::default()
            },
        );
        h.des(2);
        h
    });
    case!(Rule::init_reset_to_cke, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        let k = if bad {
            InitKnobs {
                reset_to_cke_short: true,
                ..InitKnobs::default()
            }
        } else {
            InitKnobs {
                reset_to_cke_exact: true,
                ..InitKnobs::default()
            }
        };
        h.init_with(&d(), &k);
        h.des(2);
        h
    });
    case!(Rule::init_clock, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        let need = 5u64.max(10_000u64.div_ceil(h.tck));
        h.init_with(
            &d(),
            &InitKnobs {
                stable_periods: Some(need - bad as u64),
                ..InitKnobs::default()
            },
        );
        h.des(2);
        h
    });
    case!(Rule::tXPR, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        h.init_with(
            &d(),
            &InitKnobs {
                txpr_delta: -(bad as i64),
                ..InitKnobs::default()
            },
        );
        h.des(2);
        h
    });
    case!(Rule::init_mrs_order, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        let order = if bad { [3, 2, 1, 0] } else { [2, 3, 1, 0] };
        h.init_with(
            &d(),
            &InitKnobs {
                order: Some(order),
                ..InitKnobs::default()
            },
        );
        h.des(2);
        h
    });
    case!(Rule::init_incomplete, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        let k = InitKnobs {
            before_zqcl: if bad {
                Some(Cmd::Act { ba: 0, row: 1 })
            } else {
                None
            },
            ..InitKnobs::default()
        };
        h.init_with(&d(), &k);
        h.des(2);
        h
    });
    case!(Rule::init_cke, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
        if bad {
            h.init_with(
                &d(),
                &InitKnobs {
                    stop_after_cke: true,
                    ..InitKnobs::default()
                },
            );
            h.cke = false;
            h.tick(Cmd::Des);
            h.des(2);
        } else {
            h.init(&d());
        }
        h
    });
    // ------------------------------------------------------------ state and protocol
    case!(Rule::state, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let t = nck(&h, "tRC");
        h.at_cycle(
            a + t,
            Cmd::Act {
                ba: if bad { 0 } else { 1 },
                row: 2,
            },
        );
        h.des(4);
        h
    });
    case!(Rule::cmd_illegal, &[], |bad| {
        let mut h = ready(&d());
        h.cke = false;
        h.tick(if bad {
            Cmd::Act { ba: 0, row: 1 }
        } else {
            Cmd::Des
        });
        h
    });
    case!(Rule::x_cmd, &[], |bad| {
        let mut h = ready(&d());
        h.tick_raw(Cmd::Act { ba: 0, row: 1 }, |p| {
            if bad {
                p.ras_n = Bits::x(1);
            }
        });
        h.des(2);
        h
    });
    case!(Rule::x_clock, &[], |bad| {
        let mut h = ready(&d());
        h.des(2);
        if bad {
            let t = h.next_rise - 200;
            h.at(t, |p| p.ck_t = Bits::x(1));
            h.at(t + 50, |p| p.ck_t = Bits::known(0));
        }
        h.des(2);
        h
    });
    // ------------------------------------------------------------ clock
    case!(Rule::tCK_abs, &[], |bad| {
        let mut h = ready(&d());
        let (_, jmax) = h.dev.timings().jit;
        h.shape_override = Some(((h.tck as i64 + jmax + bad as i64) as u64, h.tck / 2));
        h.tick(Cmd::Des);
        h.des(2);
        h
    });
    case!(Rule::tCH_abs, &[], |bad| {
        let mut h = ready(&d());
        let m = h.dev.timings().frac("tCH(abs)").0.unwrap();
        let hi = (m * h.tck as i64 + 999_999) / 1_000_000 - bad as i64;
        h.shape_override = Some((h.tck, hi as u64));
        h.tick(Cmd::Des);
        h.des(2);
        h
    });
    case!(Rule::tCL_abs, &[], |bad| {
        let mut h = ready(&d());
        let m = h.dev.timings().frac("tCL(abs)").0.unwrap();
        let lo = (m * h.tck as i64 + 999_999) / 1_000_000 - bad as i64;
        h.shape_override = Some((h.tck, h.tck - lo as u64));
        h.tick(Cmd::Des);
        h.des(2);
        h
    });
    // ------------------------------------------------------------ command / address pins
    case!(Rule::tIS, &[], |bad| {
        let mut h = ready(&d());
        h.setup_override = Some(ps(&h, "tIS") as u64 - bad as u64);
        h.tick(Cmd::Act { ba: 0, row: 1 });
        h.des(2);
        h
    });
    case!(Rule::tIH, &[], |bad| {
        let mut h = ready(&d());
        h.hold_override = Some(ps(&h, "tIH") as u64 - bad as u64);
        h.tick(Cmd::Act { ba: 0, row: 1 });
        h.des(2);
        h
    });
    case!(Rule::tIPW, &[], |bad| {
        let mut h = ready(&d());
        let setup = 250u64.max(ps(&h, "tIS") as u64);
        h.setup_override = Some(setup);
        let w = ps(&h, "tIPW") as u64 - bad as u64;
        let tih = ps(&h, "tIH") as u64;
        assert!(w - setup >= tih);
        h.hold_override = Some(w - setup);
        h.tick(Cmd::Act { ba: 0, row: 1 });
        h.des(2);
        h
    });
    // ------------------------------------------------------------ write data
    case!(Rule::tDQSS, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let m = h.dev.timings().frac("tDQSS").1.unwrap();
        let lim = (m * h.tck as i64) / 1_000_000;
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                shift_all: lim + bad as i64,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    // tDQSS(max) + tDQSH(max) leaves exactly tDSS to the next CK edge, and tDQSS(min) + tDQSH(min) exactly tDSH: neither can be violated
    // without also violating tDQSH / tDQSL (the limits are consistent with each other); the positive test is the tightest legal waveform.
    case!(Rule::tDSS, &[Rule::tDQSH, Rule::tDQSL], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let tck = h.tck as i64;
        let s0 = h.dev.timings().frac("tDQSS").1.unwrap() * tck / 1_000_000;
        let hi = h.dev.timings().frac("tDQSH").1.unwrap() * tck / 1_000_000;
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                shift_all: s0,
                shift_odd: hi - tck / 2 + 2 * bad as i64,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDSH, &[Rule::tDQSH, Rule::tDQSL], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let tck = h.tck as i64;
        let s0 = h.dev.timings().frac("tDQSS").1.unwrap() * tck / 1_000_000;
        let lo = (h.dev.timings().frac("tDQSH").0.unwrap() * tck + 999_999) / 1_000_000;
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                shift_all: -s0,
                shift_odd: lo - tck / 2 - 2 * bad as i64,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDQSH, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let m = h.dev.timings().frac("tDQSH").1.unwrap();
        let tck = h.tck as i64;
        let lim = (m * tck) / 1_000_000;
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                shift_from: Some((1, lim - tck / 2 + bad as i64)),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDQSL, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let m = h.dev.timings().frac("tDQSL").1.unwrap();
        let tck = h.tck as i64;
        let lim = (m * tck) / 1_000_000;
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                shift_from: Some((2, lim - tck / 2 + bad as i64)),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tWPRE, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let m = h.dev.timings().frac("tWPRE").0.unwrap();
        let pre = (m * h.tck as i64 + 999_999) / 1_000_000 - bad as i64;
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                preamble_ps: Some(pre),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tWPST, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        let m = h.dev.timings().frac("tWPST").0.unwrap();
        let post = (m * h.tck as i64 + 999_999) / 1_000_000 - bad as i64;
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                postamble_ps: Some(post),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::wr_strobe, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                no_dqs: bad,
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::x_data, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                x_beat: if bad { Some(3) } else { None },
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::dq_setup_hold, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                dq_at_edge: if bad { Some(3) } else { None },
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDS, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        h.dev.set_eye(EyeCfg::reference(h.cfg.grade)).unwrap();
        let (tds, _) = h.dev.eye_window().unwrap();
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                dq_lead_ps: Some(tds - bad as i64),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDH, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        h.dev.set_eye(EyeCfg::reference(h.cfg.grade)).unwrap();
        let (_, tdh) = h.dev.eye_window().unwrap();
        // the next beat's DQ change comes (tCK/2 - lead) after this beat's DQS edge
        let lead = h.tck as i64 / 2 - (tdh - bad as i64);
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                dq_lead_ps: Some(lead),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    case!(Rule::tDIPW, &[], |bad| {
        let (mut h, _) = opened(&d(), 0);
        h.dev.set_eye(EyeCfg::reference(h.cfg.grade)).unwrap();
        let dipw = ps(&h, "tDIPW");
        let tck = h.tck as i64;
        // beat 1 changes (tCK/2 + lead0 - lead1) after beat 0's change
        let l0 = 150;
        let l1 = tck / 2 + l0 - dipw + bad as i64;
        h.write(
            wr(0),
            &D8,
            &WriteOpts {
                dq_lead_ps: Some(l0),
                lead_beat: Some((1, l1)),
                ..WriteOpts::default()
            },
        );
        h.des(30);
        h
    });
    // ------------------------------------------------------------ write leveling, MPR, ODT
    case!(Rule::tWLDQSEN, &[], |bad| {
        let mut h = ready(&d());
        let m = wl_enter(&mut h);
        let t0 = h.rise_time(m);
        let need = nck(&h, "tWLDQSEN") * h.tck;
        h.sched_dqs(t0 + need - bad as u64, Some(false));
        h.des(60);
        h
    });
    case!(Rule::tWLMRD, &[], |bad| {
        let mut h = ready(&d());
        let m = wl_enter(&mut h);
        let c = m + nck(&h, "tWLMRD") - bad as u64;
        let t0 = h.rise_time(m);
        h.sched_dqs(t0 + nck(&h, "tWLDQSEN") * h.tck + 100, Some(false));
        let r = h.rise_time(c) + h.tck / 4;
        h.sched_dqs(r, Some(true));
        h.sched_dqs(r + 700, Some(false));
        h.sched_dqs(r + 1600, None);
        h.des(70);
        h
    });
    case!(Rule::tWLS, &[], |bad| {
        let mut h = ready(&d());
        let m = wl_enter(&mut h);
        let t0 = h.rise_time(m);
        h.sched_dqs(t0 + nck(&h, "tWLDQSEN") * h.tck + 100, Some(false));
        let c = m + nck(&h, "tWLMRD") + 2;
        let r = h.rise_time(c) + ps(&h, "tWLS") as u64 - bad as u64;
        h.sched_dqs(r, Some(true));
        h.sched_dqs(r + 700, Some(false));
        h.sched_dqs(r + 1600, None);
        h.des(70);
        h
    });
    case!(Rule::tWLH, &[], |bad| {
        let mut h = ready(&d());
        let m = wl_enter(&mut h);
        let t0 = h.rise_time(m);
        h.sched_dqs(t0 + nck(&h, "tWLDQSEN") * h.tck + 100, Some(false));
        let c = m + nck(&h, "tWLMRD") + 2;
        let r = h.rise_time(c) - ps(&h, "tWLH") as u64 + bad as u64;
        h.sched_dqs(r, Some(true));
        h.sched_dqs(r + 700, Some(false));
        h.sched_dqs(r + 1600, None);
        h.des(70);
        h
    });
    case!(Rule::wl_usage, &[], |bad| {
        let mut h = ready(&d());
        let m = wl_enter(&mut h);
        let t = nck(&h, "tMOD");
        h.until(m + t);
        if bad {
            h.tick(Cmd::Act { ba: 0, row: 1 });
        }
        h.des(4);
        h
    });
    case!(Rule::mpr_usage, &[], |bad| {
        let mut h = ready(&d());
        let m = h.tick(Cmd::Mrs {
            mr: 3,
            op: mr::mr3(true, 0),
        });
        let t = nck(&h, "tMOD");
        h.until(m + t);
        h.tick(Cmd::Rd {
            ba: 0,
            col: bad as u32,
            ap: false,
            bc4: Some(false),
        });
        h.des(40);
        h
    });
    case!(Rule::tMPRR, &[Rule::state], |bad| {
        let mut h = ready(&d());
        let m = h.tick(Cmd::Mrs {
            mr: 3,
            op: mr::mr3(true, 0),
        });
        let t = nck(&h, "tMOD");
        h.until(m + t);
        let r = h.tick(Cmd::Rd {
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        });
        let end = r + h.dev.latency().rl() as u64 + 4;
        let t = nck(&h, "tMPRR");
        h.at_cycle(
            gap(end, t, bad),
            Cmd::Mrs {
                mr: 3,
                op: mr::mr3(false, 0),
            },
        );
        h.des(10);
        h
    });
    case!(Rule::odth, &[], |bad| {
        let mut h = ready(&MrSetup { rtt_nom: 1, ..d() });
        h.odt = true;
        let c = h.tick(Cmd::Des);
        let t = nck(&h, "ODTH4");
        h.until(gap(c, t, bad));
        h.odt = false;
        h.tick(Cmd::Des);
        h.des(30);
        h
    });
    case!(Rule::odt_mrs, &[], |bad| {
        let mut h = ready(&MrSetup { rtt_nom: 1, ..d() });
        h.odt = true;
        let c = h.tick(Cmd::Des);
        let t = nck(&h, "ODTH4");
        h.until(c + t);
        h.odt = false;
        let low = h.tick(Cmd::Des);
        let loff = (h.dev.latency().wl() - 2) as u64;
        h.at_cycle(gap(low, loff + 1, bad), mrs_same(&h, 2));
        h.des(30);
        h
    });
    case!(Rule::odt_low, &[], |bad| {
        let mut h = ready(&d());
        h.odt = bad;
        h.tick(Cmd::Zqcs);
        h.odt = false;
        h.des(4);
        h
    });
    case!(Rule::odt_read, &[], |bad| {
        let (mut h, _) = opened(&MrSetup { rtt_nom: 1, ..d() }, 0);
        h.odt = true;
        let c = h.tick(Cmd::Des);
        h.tick(rd(0));
        let end = if bad { c + 20 } else { c + nck(&h, "ODTH4") };
        h.until(end);
        h.odt = false;
        h.tick(Cmd::Des);
        h.des(60);
        h
    });
    // DLL off needs tCK >= tCK(DLL_OFF) (8 ns) and no ODT (§3.4.3.1, §4.5).
    case!(Rule::dll_off, &[], |bad| {
        let cfg = Config::new_dll_off(Width::X8, Density::Gb2, "DDR3-1600K", 8000)
            .unwrap()
            .with_options(ddr3::Options {
                reset_to_cke_ps: 200_000,
                ..fast_options()
            });
        let mut h = Harness::new(cfg);
        h.init_with(
            &MrSetup {
                dll_enable: false,
                rtt_nom: bad as u32,
                ..d()
            },
            &InitKnobs::default(),
        );
        h.des(2);
        h
    });
    case!(Rule::freq_change, &[], |bad| {
        let mut h = ready(&d());
        h.odt = bad;
        h.tick(Cmd::Des);
        let e = pde(&mut h);
        let _ = e;
        h.shape_override = Some((h.tck + 200, h.tck / 2));
        h.tick(Cmd::Des);
        h.des(3);
        h
    });
    v
}

/// Enter write leveling (MR1 A7) and return the MRS cycle.
fn wl_enter(h: &mut Harness) -> u64 {
    let op = h.dev.mode_registers().op[1] | 1 << 7;
    h.tick(Cmd::Mrs { mr: 1, op })
}

/// Rules whose limit is 1 nCK: the earlier edge is the command itself, so no negative test exists.
const POSITIVE_ONLY: [(Rule, &str); 3] = [
    (Rule::tACTPDEN, "tACTPDEN"),
    (Rule::tPRPDEN, "tPRPDEN"),
    (Rule::tREFPDEN, "tREFPDEN"),
];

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

/// Positive-only rules: the limit is 1 nCK (so the violation is the same edge) and the command at the limit is clean.
#[test]
fn chk_positive_only_rules() {
    for (rule, name) in POSITIVE_ONLY {
        let h = ready(&d());
        assert_eq!(nck(&h, name), 1, "{name} limit");
        let mut h = h;
        match rule {
            Rule::tACTPDEN => {
                let a = act(&mut h, 0);
                h.until(a + 1);
                pde(&mut h);
            }
            Rule::tPRPDEN => {
                let a = act(&mut h, 0);
                let t = nck(&h, "tRAS");
                let p = h.at_cycle(a + t, Cmd::Pre { ba: 0 });
                h.until(p + 1);
                pde(&mut h);
            }
            Rule::tREFPDEN => {
                let r = h.tick(Cmd::Ref);
                h.until(r + 1);
                pde(&mut h);
            }
            _ => unreachable!(),
        }
        h.des(40);
        h.assert_clean();
    }
}

/// nRC = nRAS + nRP for every bin and clock band (the reason tRC shadows tRP).
#[test]
fn trc_equals_tras_plus_trp() {
    for b in ddr3::generated::SPEED_BINS.iter() {
        let mut tck = Config::bin_tck_ps(b.name).unwrap();
        for _ in 0..60 {
            if let Ok(cfg) = Config::new(Width::X8, Density::Gb2, b.name, tck) {
                let tm = ddr3::Timings::resolve(&cfg);
                assert!(
                    tm.t("tRC").nck <= tm.t("tRAS").nck + tm.t("tRP").nck,
                    "{} tCK {tck}",
                    b.name
                );
            }
            tck += 25;
        }
    }
}

#[test]
fn chk_covers_every_core_rule() {
    let covered: Vec<Rule> = cases()
        .iter()
        .map(|c| c.0)
        .chain(POSITIVE_ONLY.iter().map(|p| p.0))
        .collect();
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
    eprintln!(
        "{} core rules, {} produced rules",
        core.len(),
        Rule::ALL.len() - core.len()
    );
}

#[test]
fn every_timing_param_is_classified() {
    let mut names: Vec<&str> = ddr3::generated::TIMING_ROWS
        .iter()
        .map(|r| r.name)
        .collect();
    names.sort();
    names.dedup();
    let unknown: Vec<&&str> = names
        .iter()
        .filter(|n| ddr3::rules::classify_param(n).is_none())
        .collect();
    assert!(
        unknown.is_empty(),
        "unclassified timing.toml parameters: {unknown:?}"
    );
}
