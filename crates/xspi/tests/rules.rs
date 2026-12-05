// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing rules of the checker, per speed grade: for every numeric limit an at-limit waveform passes with no violation and a waveform
//! one picosecond past the limit reports exactly the rule (plus the cascade rules named in the case), and a waveform far past the limit
//! reports it too (negative test). Limits come from the generated tables; the expected values here are written out from JESD251D
//! Tables 23-25 independently of generated.rs (`spec_values` below).

use xspi::checker::{Checker, CheckerCfg, Sample};
use xspi::generated::Grade;
use xspi::proto::Mode;
use xspi::rules::Rule;
use xspi::timing::Timing;
use xspi::Ps;

/// Rules covered by this file (checked against the catalogue by tests/catalogue.rs and against `cases()` below).
pub const COVERED: &[&str] = &[
    "Period", "CkHigh", "CkLow", "Dcd", "CsEdgeCkHigh", "CkLCsL", "CsLCkH", "CkLCsH", "CsHCkH", "DsLCsH", "CsHDsT", "DsDrvCsHigh", "DsTCsL", "Setup", "Hold", "IoContention",
    "DsContention", "Rq", "Rqh", "DsHigh", "DsLow", "DsDcd",
];

/// A timeline builder: each `at` call moves time forward and records the changed state.
struct Tl {
    t: Ps,
    s: Sample,
    out: Vec<Sample>,
}

impl Tl {
    fn new() -> Tl {
        Tl { t: 100_000, s: Sample::idle(100_000), out: vec![Sample::idle(0)] }
    }
    fn at(&mut self, dt: Ps, f: impl FnOnce(&mut Sample)) -> Ps {
        self.t += dt;
        f(&mut self.s);
        self.s.t = self.t;
        self.out.push(self.s);
        self.t
    }
    fn at_abs(&mut self, t: Ps, f: impl FnOnce(&mut Sample)) {
        assert!(t >= self.t, "time goes forward ({t} < {})", self.t);
        self.t = t;
        f(&mut self.s);
        self.s.t = t;
        self.out.push(self.s);
    }
}

fn check(g: Grade, mode: Mode, tl: &Tl) -> Vec<Rule> {
    let mut cfg = CheckerCfg::new(g, mode);
    cfg.decode = false;
    let mut c = Checker::new(cfg);
    for s in &tl.out {
        c.eval(s);
    }
    c.finish(tl.t + 1_000_000);
    let mut v: Vec<Rule> = c.violations().iter().map(|v| v.rule).collect();
    v.sort();
    v.dedup();
    v
}

const G: [Grade; 4] = Grade::ALL;
const BIG: Ps = 20_000;

/// JESD251D Tables 23, 24, 25 (ps), written out independently of the generated tables.
fn spec_values(g: Grade) -> [(&'static str, Ps); 16] {
    let i = g.index();
    let pick = |a: [Ps; 4]| a[i];
    [
        ("tPERIOD", pick([5000, 6000, 7500, 10000])),
        ("tCKDCD", pick([250, 300, 375, 500])),
        ("tCKMPW", pick([2250, 2700, 3375, 4500])),
        ("tISUddr", pick([500, 600, 800, 1000])),
        ("tIHddr", pick([500, 600, 800, 1000])),
        ("tDSDCD", pick([200, 240, 300, 400])),
        ("tDSMPW", pick([2050, 2460, 3075, 4100])),
        ("tRQ", pick([400, 480, 600, 800])),
        ("tRQH", pick([400, 480, 600, 800])),
        ("tCKLCSL", pick([4000, 4800, 6000, 8000])),
        ("tCSLCKH", pick([4000, 4800, 6000, 8000])),
        ("tCKLCSH", pick([4000, 4800, 6000, 8000])),
        ("tCSHCKH", pick([4000, 4800, 6000, 8000])),
        ("tDSLCSH", pick([4000, 4800, 6000, 8000])),
        ("tCSHDST", pick([5000, 6000, 7500, 10000])),
        ("tCSLDSL", 0),
    ]
}

#[test]
fn spec_values_match_the_tables() {
    for g in G {
        let tm = Timing::new(g);
        let v = spec_values(g);
        let got = [tm.period(), tm.ckdcd(), tm.ckmpw(), tm.isu(), tm.ih(), tm.dsdcd(), tm.dsmpw(), tm.rq(), tm.rqh(), tm.ckl_csl(), tm.csl_ckh(), tm.ckl_csh(), tm.csh_ckh(), tm.dsl_csh(), tm.csh_dst(), tm.csl_dsl()];
        for (k, (n, want)) in v.iter().enumerate() {
            assert_eq!(got[k], *want, "{} {n}", g.name());
        }
        assert_eq!(tm.dst_csl(), 0);
    }
}

/// One timing case: the rule, the cascade rules that may accompany it, the limit (ps), whether it is a minimum, and the waveform
/// builder taking the measured value of the quantity.
struct Case {
    rule: Rule,
    cascade: &'static [Rule],
    limit: fn(&Timing) -> Ps,
    min: bool,
    mode: Mode,
    build: fn(&Timing, Ps) -> Tl,
}

fn start(tl: &mut Tl, gap: Ps) {
    tl.at(0, |_| {});
    tl.at(gap, |s| s.cs_n = false);
}

fn finish(tl: &mut Tl) {
    tl.at(BIG, |s| s.cs_n = true);
}


fn ds_prefix() -> Tl {
    let mut tl = Tl::new();
    tl.at(0, |_| {});
    tl.at(BIG, |s| {
        s.cs_n = false;
        s.t_ds_oe = true;
    });
    tl
}

fn ds_end(tl: &mut Tl) {
    tl.at(BIG, |s| s.cs_n = true);
    tl.at(1000, |s| {
        s.t_ds_oe = false;
        s.t_oe = 0;
    });
}

fn cases() -> Vec<Case> {
    vec![
        // K1: two cycles at period P
        Case { rule: Rule::Period, cascade: &[], limit: |t| t.period(), min: true, mode: Mode::D8, build: |_, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            let h = m / 2;
            tl.at(BIG, |s| s.ck = true);
            tl.at(h, |s| s.ck = false);
            tl.at(m - h, |s| s.ck = true);
            tl.at(h, |s| s.ck = false);
            finish(&mut tl);
            tl
        } },
        // K2: the last pulse before the clock stops is HIGH for m
        Case { rule: Rule::CkHigh, cascade: &[], limit: |t| t.ckmpw(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            let p = t.period_nominal();
            tl.at(BIG, |s| s.ck = true);
            tl.at(p / 2, |s| s.ck = false);
            tl.at(p / 2, |s| s.ck = true);
            tl.at(m, |s| s.ck = false);
            finish(&mut tl);
            tl
        } },
        // K3: a LOW pulse of m between two HIGH pulses; the cycle is stretched to the period so only the pulse (and the distortion it causes) is short
        Case { rule: Rule::CkLow, cascade: &[Rule::Dcd], limit: |t| t.ckmpw(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            let p = t.period_nominal();
            tl.at(BIG, |s| s.ck = true);
            tl.at(p - m, |s| s.ck = false);
            tl.at(m, |s| s.ck = true);
            tl.at(p / 2, |s| s.ck = false);
            finish(&mut tl);
            tl
        } },
        // K4: high - low = 2 * m over a cycle of 2 x period
        Case { rule: Rule::Dcd, cascade: &[], limit: |t| t.ckdcd(), min: false, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            let p = t.period_nominal() * 2;
            tl.at(BIG, |s| s.ck = true);
            tl.at(p / 2 + m, |s| s.ck = false);
            tl.at(p / 2 - m, |s| s.ck = true);
            tl.at(p / 2, |s| s.ck = false);
            finish(&mut tl);
            tl
        } },
        // S1: CK last fell m before CS# falls (CK runs while CS# is HIGH)
        Case { rule: Rule::CkLCsL, cascade: &[], limit: |t| t.ckl_csl(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            tl.at(BIG, |s| s.ck = true);
            let f = tl.at(t.period_nominal() / 2, |s| s.ck = false);
            tl.at_abs(f + m, |s| s.cs_n = false);
            tl.at(BIG, |s| s.cs_n = true);
            tl
        } },
        // S2: the first CK rising edge m after CS# falls
        Case { rule: Rule::CsLCkH, cascade: &[], limit: |t| t.csl_ckh(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(m, |s| s.ck = true);
            tl.at(t.period_nominal() / 2, |s| s.ck = false);
            finish(&mut tl);
            tl
        } },
        // S3: CS# rises m after the last CK fall
        Case { rule: Rule::CkLCsH, cascade: &[], limit: |t| t.ckl_csh(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| s.ck = true);
            tl.at(t.period_nominal() / 2, |s| s.ck = false);
            tl.at(m, |s| s.cs_n = true);
            tl
        } },
        // S4: an (idle) CS# cycle, then CK rises m after CS# rose while CS# is HIGH
        Case { rule: Rule::CsHCkH, cascade: &[], limit: |t| t.csh_ckh(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| s.cs_n = true);
            tl.at(m, |s| s.ck = true);
            tl.at(t.period_nominal() / 2, |s| s.ck = false);
            tl
        } },
        // S5: the target drives DS; DS fell m before CS# rises, CK fell more than tCKLCSH earlier
        Case { rule: Rule::DsLCsH, cascade: &[], limit: |t| t.dsl_csh(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            tl.at(0, |_| {});
            tl.at(BIG, |s| {
                s.cs_n = false;
                s.t_ds_oe = true;
            });
            tl.at(BIG, |s| {
                s.ck = true;
                s.ds = true;
            });
            let f = tl.at(t.period_nominal() / 2, |s| s.ck = false);
            let _ = f;
            tl.at(600, |s| s.ds = false);
            tl.at(m, |s| s.cs_n = true);
            tl.at(1000, |s| s.t_ds_oe = false);
            tl
        } },
        // S6: the target releases DS m after CS# rises
        Case { rule: Rule::CsHDsT, cascade: &[], limit: |t| t.csh_dst(), min: false, mode: Mode::D8, build: |_, m| {
            let mut tl = Tl::new();
            tl.at(0, |_| {});
            tl.at(BIG, |s| {
                s.cs_n = false;
                s.t_ds_oe = true;
            });
            tl.at(BIG, |s| s.cs_n = true);
            tl.at(m, |s| s.t_ds_oe = false);
            tl
        } },
        // S7: the target starts to drive DS m after CS# falls: m = 0 is at the edge; the negative case drives it 1 ps (-1) before
        Case { rule: Rule::DsDrvCsHigh, cascade: &[Rule::DsTCsL], limit: |_| 0, min: true, mode: Mode::D8, build: |_, m| {
            let mut tl = Tl::new();
            tl.at(0, |_| {});
            let cs = tl.t + BIG;
            // m is the time from the DS drive to CS# falling shifted: DS drive at cs + m (m = 0: with CS#, m = -1 would be before)
            // expressed as `cs + (m as i64 - 0)`: for the minimum 0 the measured value m (>= 0) is the delay after CS# falls
            let _ = cs;
            if m == 0 {
                tl.at(BIG, |s| {
                    s.cs_n = false;
                    s.t_ds_oe = true;
                });
            } else {
                // m < 0 encoded as u64 wrap is avoided: the harness passes the shortfall in `m` as 1 for the negative case
                tl.at(BIG, |s| s.t_ds_oe = true);
                tl.at(1, |s| s.cs_n = false);
            }
            tl.at(BIG, |s| s.cs_n = true);
            tl.at(1000, |s| s.t_ds_oe = false);
            tl
        } },

        // K5: CS# rises m after CK fell (m = tCKLCSH passes; m = 0 encodes CS# rising while CK is still HIGH)
        Case { rule: Rule::CsEdgeCkHigh, cascade: &[], limit: |t| t.ckl_csh(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| s.ck = true);
            tl.at(t.period_nominal() / 2, |s| if m > 0 { s.ck = false });
            if m > 0 {
                tl.at(m, |s| s.cs_n = true);
            } else {
                tl.at(0, |s| s.cs_n = true);
                tl.at(1, |s| s.ck = false);
            }
            tl
        } },
        // D1: IO valid m before the CK rising edge (the controller drives)
        Case { rule: Rule::Setup, cascade: &[], limit: |t| t.isu(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| {
                s.io = 0x5A;
                s.c_oe = 0xFF;
            });
            tl.at(m, |s| s.ck = true);
            let h = t.period_nominal() / 2;
            tl.at(h / 2, |s| s.io = 0xA5);
            tl.at(h / 2, |s| s.ck = false);
            tl.at(BIG, |s| s.c_oe = 0);
            finish(&mut tl);
            tl
        } },
        Case { rule: Rule::Setup, cascade: &[], limit: |t| t.isu(), min: true, mode: Mode::S1, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| {
                s.io = 0x01;
                s.c_oe = 0x01;
            });
            tl.at(m, |s| s.ck = true);
            tl.at(t.period_nominal() / 2, |s| s.ck = false);
            tl.at(BIG, |s| s.c_oe = 0);
            finish(&mut tl);
            tl
        } },
        // D2: IO held m after the CK rising edge
        Case { rule: Rule::Hold, cascade: &[], limit: |t| t.ih(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| {
                s.io = 0x5A;
                s.c_oe = 0xFF;
            });
            tl.at(t.period_nominal() / 4, |s| s.ck = true);
            tl.at(m, |s| s.io = 0xA5);
            tl.at(t.period_nominal() / 2 - m, |s| s.ck = false);
            tl.at(BIG, |s| s.c_oe = 0);
            finish(&mut tl);
            tl
        } },
        Case { rule: Rule::Hold, cascade: &[], limit: |t| t.ih(), min: true, mode: Mode::S1, build: |t, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| {
                s.io = 0x01;
                s.c_oe = 0x01;
            });
            tl.at(t.period_nominal() / 4, |s| s.ck = true);
            tl.at(m, |s| s.io = 0x00);
            tl.at(t.period_nominal() / 2 - m, |s| s.ck = false);
            tl.at(BIG, |s| s.c_oe = 0);
            finish(&mut tl);
            tl
        } },
        // B1 / B2: the controller releases and the target drives in one sample (m = 0) or overlapping by 1 ps (m = 1)
        Case { rule: Rule::IoContention, cascade: &[], limit: |_| 0, min: true, mode: Mode::D8, build: |_, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| {
                s.io = 0x11;
                s.c_oe = 0xFF;
            });
            if m == 0 {
                tl.at(BIG, |s| {
                    s.c_oe = 0;
                    s.t_oe = 0xFF;
                });
            } else {
                tl.at(BIG, |s| s.t_oe = 0xFF);
                tl.at(m, |s| s.c_oe = 0);
            }
            tl.at(BIG, |s| s.t_oe = 0);
            finish(&mut tl);
            tl
        } },
        Case { rule: Rule::DsContention, cascade: &[], limit: |_| 0, min: true, mode: Mode::D8, build: |_, m| {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| s.c_ds_oe = true);
            if m == 0 {
                tl.at(BIG, |s| {
                    s.c_ds_oe = false;
                    s.t_ds_oe = true;
                });
            } else {
                tl.at(BIG, |s| s.t_ds_oe = true);
                tl.at(m, |s| s.c_ds_oe = false);
            }
            tl.at(BIG, |s| s.t_ds_oe = false);
            finish(&mut tl);
            tl
        } },
        // O1: the first read IO transition m after the DS rising edge
        Case { rule: Rule::Rq, cascade: &[], limit: |t| t.rq(), min: false, mode: Mode::D8, build: |t, m| {
            let mut tl = ds_prefix();
            let h = t.period_nominal() / 2;
            tl.at(BIG, |s| s.ds = true);
            tl.at(m, |s| {
                s.t_oe = 0xFF;
                s.io = 0xA5;
            });
            tl.at(h - m, |s| {
                s.ds = false;
                s.io = 0x5A;
            });
            ds_end(&mut tl);
            tl
        } },
        // O2: the read IO transition m before the next DS (falling) edge
        Case { rule: Rule::Rqh, cascade: &[], limit: |t| t.rqh(), min: false, mode: Mode::D8, build: |t, m| {
            let mut tl = ds_prefix();
            let h = t.period_nominal() / 2;
            tl.at(BIG, |s| s.ds = true);
            tl.at(h - m, |s| {
                s.t_oe = 0xFF;
                s.io = 0xA5;
            });
            tl.at(m, |s| {
                s.ds = false;
                s.io = 0x5A;
            });
            ds_end(&mut tl);
            tl
        } },
        // O3: the last DS pulse is HIGH for m
        Case { rule: Rule::DsHigh, cascade: &[], limit: |t| t.dsmpw(), min: true, mode: Mode::D8, build: |_, m| {
            let mut tl = ds_prefix();
            tl.at(BIG, |s| s.ds = true);
            tl.at(m, |s| s.ds = false);
            ds_end(&mut tl);
            tl
        } },
        // O4: a DS LOW pulse of m between two pulses of half-period width
        Case { rule: Rule::DsLow, cascade: &[], limit: |t| t.dsmpw(), min: true, mode: Mode::D8, build: |t, m| {
            let mut tl = ds_prefix();
            let h = t.period_nominal() / 2;
            tl.at(BIG, |s| s.ds = true);
            tl.at(h, |s| s.ds = false);
            tl.at(m, |s| s.ds = true);
            tl.at(h, |s| s.ds = false);
            ds_end(&mut tl);
            tl
        } },
        // O5: a DS cycle (longer than a clock cycle) with high - low = 2 x m
        Case { rule: Rule::DsDcd, cascade: &[], limit: |t| t.ds_dcd(), min: false, mode: Mode::D8, build: |t, m| {
            let mut tl = ds_prefix();
            let h = t.period_nominal() / 2 + 1000;
            tl.at(BIG, |s| s.ds = true);
            tl.at(h + m, |s| s.ds = false);
            tl.at(h - m, |s| s.ds = true);
            tl.at(h, |s| s.ds = false);
            ds_end(&mut tl);
            tl
        } },
        // S8: the target releases DS m after CS# rose, the next CS# fall comes 3000 after the rise
        Case { rule: Rule::DsTCsL, cascade: &[], limit: |_| 3000, min: true, mode: Mode::D8, build: |_, m| {
            // the measured quantity is the time from DS tri-state to CS# LOW: DS released at rise + 3000 - m ... built as: release at rise + 3000, CS# falls at rise + 3000 + m'
            let mut tl = Tl::new();
            tl.at(0, |_| {});
            tl.at(BIG, |s| {
                s.cs_n = false;
                s.t_ds_oe = true;
            });
            tl.at(BIG, |s| s.cs_n = true);
            let r = tl.t;
            // m = 3000 => release exactly at the CS# fall (limit); m = 2999 => CS# falls 1 ps before the release
            if m >= 3000 {
                tl.at_abs(r + 3000, |s| {
                    s.cs_n = false;
                    s.t_ds_oe = false;
                });
            } else {
                tl.at_abs(r + m, |s| s.cs_n = false);
                tl.at_abs(r + 3000, |s| s.t_ds_oe = false);
            }
            tl.at(BIG, |s| s.cs_n = true);
            tl
        } },
    ]
}

fn limit_of(c: &Case, g: Grade) -> Ps {
    (c.limit)(&Timing::new(g))
}

#[test]
fn at_limit_passes_one_ps_past_fails_exactly_the_rule() {
    for g in G {
        let tm = Timing::new(g);
        for c in cases() {
            let l = limit_of(&c, g);
            // S7 / S8 use special encodings (see their builders)
            let (at, past): (Ps, Ps) = match c.rule {
                Rule::DsDrvCsHigh | Rule::IoContention | Rule::DsContention => (0, 1),
                Rule::CsEdgeCkHigh => (l, 0),
                Rule::DsTCsL => (3000, 2999),
                _ => {
                    if c.min {
                        (l, l - 1)
                    } else {
                        (l, l + 1)
                    }
                }
            };
            let tl = (c.build)(&tm, at);
            let v = check(g, c.mode, &tl);
            assert!(v.is_empty(), "{} {:?} at the limit {at}: {v:?}", g.name(), c.rule);
            let tl = (c.build)(&tm, past);
            let v = check(g, c.mode, &tl);
            assert!(v.contains(&c.rule), "{} {:?} one ps past the limit ({past}): {v:?}", g.name(), c.rule);
            let extra: Vec<&Rule> = v.iter().filter(|r| **r != c.rule && !c.cascade.contains(r)).collect();
            assert!(extra.is_empty(), "{} {:?}: unexpected extra rules {extra:?} in {v:?}", g.name(), c.rule);
        }
    }
}

#[test]
fn far_past_the_limit_is_a_negative_test() {
    for g in G {
        let tm = Timing::new(g);
        for c in cases() {
            let l = limit_of(&c, g);
            let far = match c.rule {
                Rule::DsDrvCsHigh | Rule::IoContention | Rule::DsContention => 1,
                Rule::CsEdgeCkHigh => 0,
                Rule::DsTCsL => 1000,
                _ if c.min => l / 2,
                _ => l * 2 + 10,
            };
            let tl = (c.build)(&tm, far);
            let v = check(g, c.mode, &tl);
            assert!(v.contains(&c.rule), "{} {:?} far past the limit ({far}): {v:?}", g.name(), c.rule);
        }
    }
}

#[test]
fn covered_list_is_the_case_list() {
    let mut a: Vec<String> = cases().iter().map(|c| format!("{:?}", c.rule)).collect();
    a.sort();
    a.dedup();
    let mut b: Vec<String> = COVERED.iter().map(|s| s.to_string()).collect();
    b.sort();
    assert_eq!(a, b);
}

#[test]
fn a_stopped_clock_is_not_a_distorted_cycle() {
    // JESD251D 5.3: CK may stop LOW; a LOW pulse longer than twice the minimum period (defined here) is not measured for the distortion rule
    for g in G {
        let p = Timing::new(g).period_nominal();
        for (l, dcd) in [(2 * p, true), (2 * p + 1, false), (10 * p, false), (p / 2, false)] {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| s.ck = true);
            tl.at(p / 2, |s| s.ck = false);
            tl.at(l, |s| s.ck = true);
            tl.at(p / 2, |s| s.ck = false);
            finish(&mut tl);
            let v = check(g, Mode::D8, &tl);
            assert_eq!(v.contains(&Rule::Dcd), dcd, "{} low {l}: {v:?}", g.name());
            if l >= p {
                assert!(!v.iter().any(|r| *r != Rule::Dcd), "{} low {l}: {v:?}", g.name());
            }
        }
    }
}

#[test]
fn unrelated_activity_does_not_move_setup_or_hold() {
    // a pin change that is not a controller IO change (here the target's DS output enable) between the IO change and the CK edge, and between the CK
    // edge and the next IO change, must not shorten the measured setup or hold
    for g in G {
        let tm = Timing::new(g);
        let p = tm.period_nominal();
        let mut tl = Tl::new();
        start(&mut tl, BIG);
        tl.at(BIG, |s| {
            s.io = 0x5A;
            s.c_oe = 0xFF;
        });
        tl.at(50, |s| s.t_ds_oe = true);
        tl.at(tm.isu() + 100 - 50, |s| s.ck = true);
        tl.at(50, |s| s.t_ds_oe = false);
        tl.at(tm.ih() + 100 - 50, |s| s.io = 0xA5);
        tl.at(p / 2 - tm.ih() - 100, |s| s.ck = false);
        tl.at(BIG, |s| s.c_oe = 0);
        finish(&mut tl);
        assert_eq!(check(g, Mode::D8, &tl), vec![], "{}", g.name());
    }
}

#[test]
fn a_ds_that_is_never_released_is_caught_at_the_next_sample_after_tcshdst() {
    for g in G {
        let tm = Timing::new(g);
        let l = tm.csh_dst();
        // later samples (CK activity while CS# is HIGH) at the limit: no violation yet; the release at the limit passes
        let mut tl = Tl::new();
        tl.at(0, |_| {});
        tl.at(BIG, |s| {
            s.cs_n = false;
            s.t_ds_oe = true;
        });
        let r = tl.at(BIG, |s| s.cs_n = true);
        tl.at_abs(r + l / 2, |s| s.ds = true);
        tl.at_abs(r + l, |s| s.ds = false);
        tl.at_abs(r + l, |s| s.t_ds_oe = false);
        assert_eq!(check(g, Mode::D8, &tl), vec![], "{} at the limit", g.name());
        // a sample one ps past the limit with DS still driven
        let mut tl2 = Tl::new();
        tl2.at(0, |_| {});
        tl2.at(BIG, |s| {
            s.cs_n = false;
            s.t_ds_oe = true;
        });
        let r = tl2.at(BIG, |s| s.cs_n = true);
        tl2.at_abs(r + l + 1, |s| s.ck = true);
        assert_eq!(check(g, Mode::D8, &tl2), vec![Rule::CsHDsT], "{} sample past the limit", g.name());
        // no later sample at all: the end of the run settles it
        let mut tl3 = Tl::new();
        tl3.at(0, |_| {});
        tl3.at(BIG, |s| {
            s.cs_n = false;
            s.t_ds_oe = true;
        });
        tl3.at(BIG, |s| s.cs_n = true);
        assert_eq!(check(g, Mode::D8, &tl3), vec![Rule::CsHDsT], "{} end of run", g.name());
    }
}

#[test]
fn the_last_read_io_change_after_the_final_ds_edge_is_judged_against_trq() {
    for g in G {
        let tm = Timing::new(g);
        for (m, bad) in [(0, false), (tm.rq(), false), (tm.rq() + 1, true)] {
            let mut tl = ds_prefix();
            let h = tm.period_nominal() / 2;
            tl.at(BIG, |s| s.ds = true);
            tl.at(h, |s| s.ds = false);
            tl.at(m, |s| {
                s.t_oe = 0xFF;
                s.io = 0xA5;
            });
            ds_end(&mut tl);
            let v = check(g, Mode::D8, &tl);
            assert_eq!(v.contains(&Rule::Rq), bad, "{} lag {m}: {v:?}", g.name());
            assert!(v.iter().all(|r| *r == Rule::Rq), "{} lag {m}: {v:?}", g.name());
        }
    }
}

#[test]
fn releasing_the_bus_counts_as_the_end_of_the_hold_window() {
    // the controller tri-states IO after its last sampling edge: that is an IO change for tIH (D2) as well
    for g in G {
        let tm = Timing::new(g);
        for (m, bad) in [(tm.ih(), false), (tm.ih() - 1, true), (tm.ih() + 1, false)] {
            let mut tl = Tl::new();
            start(&mut tl, BIG);
            tl.at(BIG, |s| {
                s.io = 0x5A;
                s.c_oe = 0xFF;
            });
            tl.at(tm.period_nominal() / 4, |s| s.ck = true);
            tl.at(m, |s| s.c_oe = 0);
            tl.at(tm.period_nominal() / 2 - m, |s| s.ck = false);
            finish(&mut tl);
            let v = check(g, Mode::D8, &tl);
            assert_eq!(v.contains(&Rule::Hold), bad, "{} release after {m}: {v:?}", g.name());
        }
    }
}
