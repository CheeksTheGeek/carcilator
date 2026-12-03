// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ADD-DDR3: the addenda JESD79-3-1A.01 (DDR3L), JESD79-3-2 (DDR3U) and JESD79-3-3 (3D stacked DDR3) as versioned, optional rules: the generated tables
//! match the TOML, the setup / hold base values of every grade (transcribed a second time here), negative one-ps tests and at-limit positives of
//! tIS / tIH / tDS / tDH per standard, the supply rules, the default standard changes nothing, and for the stack every logical-rank rule with a
//! negative case, an at-limit positive and a random multi-rank run.

mod common;
use common::*;
use ddr3::addenda::{self, AddRule};
use ddr3::stack::{PinsIn3ds, Stack3ds, cs_inputs};
use ddr3::{Bits, Config, Density, Options, Rule, Standard, Width};
use std::collections::BTreeSet;

fn fnv1a64(b: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF29CE484222325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001B3);
    }
    h
}

#[test]
fn addenda_tables_match_toml() {
    let text = include_str!("../../../docs/ref/ddr3/addenda.toml");
    assert_eq!(fnv1a64(text.as_bytes()), ddr3::addenda_gen::SOURCE_HASH, "addenda.toml changed: run python3 tools/ddr3/gen_addenda.py");
    assert_eq!(ddr3::addenda_gen::STD_ROWS.len(), 14);
    assert_eq!(ddr3::addenda_gen::STACK_ROWS.len(), 9);
    assert_eq!(addenda::organizations(), &[(2, 2, 1, 1), (4, 4, 1, 1), (8, 4, 1, 1)]);
}

/// (tIS, tIH, tDS, tDH) of the primary thresholds per grade, transcribed from JESD79-3-1A.01 Table 6 / JESD79-3-2 Table 6.
const L: [[i64; 4]; 5] = [[215, 285, 90, 160], [140, 210, 40, 110], [80, 150, 45, 75], [60, 130, 25, 55], [65, 110, 70, 75]];
const U: [[i64; 4]; 4] = [[225, 285, 100, 160], [150, 210, 50, 110], [90, 150, 60, 75], [70, 130, 40, 55]];

fn cfg(std: Standard, bin: &str, tck: u32) -> Config {
    let mut c = Config::new(Width::X8, Density::Gb2, bin, tck).unwrap();
    c.options = Options { standard: std, ..fast_options() };
    c
}

#[test]
fn setup_hold_base_values_per_standard_and_grade() {
    let bins = [("DDR3-800D", 2500u32), ("DDR3-1066F", 1875), ("DDR3-1333H", 1500), ("DDR3-1600K", 1250), ("DDR3-1866M", 1070)];
    for (gi, (bin, tck)) in bins.into_iter().enumerate() {
        let t = ddr3::Timings::resolve(&cfg(Standard::Ddr3L, bin, tck));
        let got = [t.t("tIS").ps, t.t("tIH").ps, t.t("tDS").ps, t.t("tDH").ps];
        assert_eq!(got, L[gi], "DDR3L {bin}");
        if gi < 4 {
            let t = ddr3::Timings::resolve(&cfg(Standard::Ddr3U, bin, tck));
            let got = [t.t("tIS").ps, t.t("tIH").ps, t.t("tDS").ps, t.t("tDH").ps];
            assert_eq!(got, U[gi], "DDR3U {bin}");
        }
        // the base specification is unchanged: the default standard resolves exactly as before
        let base = ddr3::Timings::resolve(&cfg(Standard::Jesd79_3F, bin, tck));
        let dflt = ddr3::Timings::resolve(&Config::new(Width::X8, Density::Gb2, bin, tck).unwrap().with_options(fast_options()));
        for n in ["tIS", "tIH", "tDS", "tDH", "tRCD", "tRAS", "tFAW", "tWR"] {
            assert_eq!(base.t(n), dflt.t(n), "{bin} {n}");
        }
    }
    // the sources of the rows name the addendum
    let t = ddr3::Timings::resolve(&cfg(Standard::Ddr3L, "DDR3-1600K", 1250));
    assert!(t.param("tIS").unwrap().src.contains("JESD79-3-1A.01"));
    let t = ddr3::Timings::resolve(&cfg(Standard::Ddr3U, "DDR3-1600K", 1250));
    assert!(t.param("tIS").unwrap().src.contains("JESD79-3-2"));
}

fn ready(c: Config) -> Harness {
    let mut h = Harness::new(c);
    h.init(&MrSetup::default());
    h.assert_clean();
    h
}

fn std_case(std: Standard, bin: &str, tck: u32, rule: Rule, bad: bool) -> Harness {
    let mut h = ready(cfg(std, bin, tck));
    let ps = |h: &Harness, n: &str| h.dev.timings().t(n).ps;
    match rule {
        Rule::tIS => {
            h.setup_override = Some(ps(&h, "tIS") as u64 - bad as u64);
            h.tick(Cmd::Act { ba: 0, row: 1 });
            h.des(2);
        }
        Rule::tIH => {
            h.hold_override = Some(ps(&h, "tIH") as u64 - bad as u64);
            h.tick(Cmd::Act { ba: 0, row: 1 });
            h.des(2);
        }
        Rule::tDS | Rule::tDH => {
            let a = h.tick(Cmd::Act { ba: 0, row: 1 });
            let t = h.dev.timings().t("tRCD").nck as u64;
            h.until(a + t);
            h.dev.set_eye(ddr3::EyeCfg::reference(h.cfg.grade)).unwrap();
            let (tds, tdh) = h.dev.eye_window().unwrap();
            let lead = if rule == Rule::tDS { tds - bad as i64 } else { h.tck as i64 / 2 - (tdh - bad as i64) };
            h.write(Cmd::Wr { ba: 0, col: 0, ap: false, bc4: Some(false) }, &[1, 2, 3, 4, 5, 6, 7, 8], &WriteOpts { dq_lead_ps: Some(lead), ..WriteOpts::default() });
            h.des(30);
        }
        _ => unreachable!(),
    }
    h
}

#[test]
fn negatives_and_at_limit_positives_per_standard() {
    let setups: [(Standard, &str, u32); 4] = [(Standard::Ddr3L, "DDR3-1600K", 1250), (Standard::Ddr3L, "DDR3-800D", 2500), (Standard::Ddr3U, "DDR3-1066F", 1875), (Standard::Ddr3U, "DDR3-1600K", 1250)];
    for (std, bin, tck) in setups {
        for rule in [Rule::tIS, Rule::tIH, Rule::tDS, Rule::tDH] {
            let ok = std_case(std, bin, tck, rule, false);
            assert!(ok.dev.violations().is_empty(), "{std:?} {bin} {rule:?} at the limit:\n{}", ok.fmt_viol());
            let bad = std_case(std, bin, tck, rule, true);
            let got: BTreeSet<Rule> = bad.dev.violations().iter().map(|v| v.rule).collect();
            assert_eq!(got, BTreeSet::from([rule]), "{std:?} {bin} {rule:?} one ps inside the limit:\n{}", bad.fmt_viol());
        }
    }
}

#[test]
fn supply_rules() {
    // a DDR3L device: 1.283 V - 1.425 V run the DDR3L parameters, above it up to 1.575 V the JESD79-3F ones; outside is a violation
    let mut d = ddr3::Device::new(cfg(Standard::Ddr3L, "DDR3-1600K", 1250));
    d.set_supply_mv(0, 1350);
    assert_eq!(d.active_standard(), Standard::Ddr3L);
    assert_eq!(d.timings().t("tIS").ps, 60);
    d.set_supply_mv(1, 1283);
    d.set_supply_mv(2, 1425);
    assert!(d.addenda_violations().is_empty(), "{:?}", d.addenda_violations());
    // power-on state counts as reset: the change to 1.5 V is allowed and selects the JESD79-3F parameters
    d.set_supply_mv(3, 1500);
    assert_eq!(d.active_standard(), Standard::Jesd79_3F);
    assert!(d.addenda_violations().is_empty());
    let base = ddr3::Device::new(Config::new(Width::X8, Density::Gb2, "DDR3-1600K", 1250).unwrap());
    assert_eq!(d.timings().t("tIS"), base.timings().t("tIS"));
    d.set_supply_mv(4, 1576);
    d.set_supply_mv(5, 1282);
    let r: Vec<AddRule> = d.take_addenda_violations().iter().map(|v| v.rule).collect();
    assert_eq!(r, vec![AddRule::VddRange, AddRule::VddRange]);
    // DDR3U: 1.19 V - 1.31 V; above it up to 1.425 V the DDR3L parameters; 1.5 V is not supported
    let mut d = ddr3::Device::new(cfg(Standard::Ddr3U, "DDR3-1600K", 1250));
    d.set_supply_mv(0, 1190);
    assert_eq!((d.active_standard(), d.timings().t("tIS").ps), (Standard::Ddr3U, 70));
    d.set_supply_mv(1, 1310);
    d.set_supply_mv(2, 1311);
    assert_eq!((d.active_standard(), d.timings().t("tIS").ps), (Standard::Ddr3L, 60));
    assert!(d.addenda_violations().is_empty());
    d.set_supply_mv(3, 1189);
    d.set_supply_mv(4, 1450);
    assert_eq!(d.take_addenda_violations().len(), 2);
    // JESD79-3F: only 1.5 V
    let mut d = ddr3::Device::new(Config::new(Width::X8, Density::Gb2, "DDR3-1600K", 1250).unwrap());
    d.set_supply_mv(0, 1425);
    d.set_supply_mv(1, 1575);
    assert!(d.addenda_violations().is_empty());
    d.set_supply_mv(2, 1424);
    assert_eq!(d.take_addenda_violations().len(), 1);
}

#[test]
fn supply_change_outside_reset_is_reported() {
    let mut h = ready(cfg(Standard::Ddr3L, "DDR3-1600K", 1250));
    h.dev.set_supply_mv(0, 1350);
    assert!(h.dev.addenda_violations().is_empty());
    // the device is initialized (idle): moving to 1.5 V is JESD79-3-1A.01 Table 2 note 4
    h.dev.set_supply_mv(1, 1500);
    let r: Vec<AddRule> = h.dev.addenda_violations().iter().map(|v| v.rule).collect();
    assert_eq!(r, vec![AddRule::VddChange]);
    // staying inside one class is fine
    h.dev.take_addenda_violations();
    h.dev.set_supply_mv(2, 1550);
    assert!(h.dev.addenda_violations().is_empty());
}

// ------------------------------------------------------------------------------------------------ 3DS

fn stack(lr: u32) -> Stack3ds {
    let c = Config::new(Width::X8, Density::Gb4, "DDR3-1600K", 1250).unwrap().with_options(fast_options());
    Stack3ds::new(c, lr).unwrap()
}

struct Bus {
    s: Stack3ds,
    p: PinsIn3ds,
    t: u64,
    tck: u64,
    cyc: u64,
}

const TCK: u64 = 1250;

impl Bus {
    fn new(lr: u32) -> Bus {
        let mut p = PinsIn3ds::default();
        p.base.cs_n = Bits::known(1);
        p.base.ras_n = Bits::known(1);
        p.base.cas_n = Bits::known(1);
        p.base.we_n = Bits::known(1);
        p.base.a = Bits::known(0);
        p.base.ba = Bits::known(0);
        p.base.odt = Bits::known(0);
        p.base.cke = Bits::known(0);
        p.base.reset_n = Bits::known(0);
        let mut b = Bus { s: stack(lr), p, t: 0, tck: TCK, cyc: 0 };
        b.s.eval(0, &b.p);
        b
    }
    fn ev(&mut self) {
        self.s.eval(self.t, &self.p);
    }
    fn at(&mut self, t: u64) {
        // clock edges up to t: rise at cycle c * tck, fall half a clock later
        loop {
            let next_rise = (self.cyc + 1) * self.tck;
            let next_fall = self.cyc * self.tck + self.tck / 2;
            let (et, is_rise) = if self.cyc > 0 && next_fall > self.t && next_fall < next_rise { (next_fall, false) } else { (next_rise, true) };
            if et > t {
                break;
            }
            self.t = et;
            if is_rise {
                self.cyc += 1;
                self.p.base.ck_t = Bits::known(1);
                self.p.base.ck_c = Bits::known(0);
            } else {
                self.p.base.ck_t = Bits::known(0);
                self.p.base.ck_c = Bits::known(1);
            }
            self.ev();
        }
        self.t = t;
        self.ev();
    }
    /// A command for logical rank `lr` sampled at rising edge `cycle`.
    fn cmd(&mut self, cycle: u64, lr: u32, c: Cmd) {
        let (cs, r, ca, w, ba, a) = match c {
            Cmd::Des => (true, true, true, true, 0, 0),
            Cmd::Act { ba, row } => (false, false, true, true, ba, row),
            Cmd::Rd { ba, col, ap, .. } => (false, true, false, true, ba, (col & 0x3ff) | ((ap as u32) << 10) | (1 << 12)),
            Cmd::Wr { ba, col, ap, .. } => (false, true, false, false, ba, (col & 0x3ff) | ((ap as u32) << 10) | (1 << 12)),
            Cmd::Pre { ba } => (false, false, true, false, ba, 0),
            Cmd::Prea => (false, false, true, false, 0, 1 << 10),
            Cmd::Ref => (false, false, false, true, 0, 0),
            _ => unreachable!(),
        };
        let e = cycle * self.tck;
        self.at(e - self.tck / 2);
        let cs_bits = if cs { 0xf } else { 0xf & !(1u32 << (lr % 4)) };
        self.p.cs_n = Bits::known(cs_bits);
        self.p.cid = Bits::known(lr / 4);
        self.p.base.ras_n = Bits::known(r as u32);
        self.p.base.cas_n = Bits::known(ca as u32);
        self.p.base.we_n = Bits::known(w as u32);
        self.p.base.ba = Bits::known(ba);
        self.p.base.a = Bits::known(a);
        self.ev();
        self.at(e + self.tck / 2);
        self.p.cs_n = Bits::known(0xf);
        self.p.base.ras_n = Bits::known(1);
        self.p.base.cas_n = Bits::known(1);
        self.p.base.we_n = Bits::known(1);
        self.ev();
    }
}

// The 3DS device is a composite of planar devices: the logical rank rules are checked on the commands as sampled; the planar devices are initialized
// through the same bus (every rank gets the same initialization, MRS broadcast with all chip selects low).
impl Bus {
    /// Every logical rank gets the same initialization: RESET# release, CKE, tXPR, MR2 / MR3 / MR1 / MR0 broadcast (all chip selects low), ZQCL.
    fn init(&mut self) {
        let mut h = Harness::new(Config::new(Width::X8, Density::Gb4, "DDR3-1600K", 1250).unwrap().with_options(fast_options()));
        let ops = h.mr_values(&MrSetup::default());
        let tm = h.dev.timings().clone();
        self.at(20_000);
        self.p.base.reset_n = Bits::known(1);
        self.ev();
        self.at(20_000 + 20_000 + 2 * TCK);
        self.p.base.cke = Bits::known(1);
        self.ev();
        let mut c = self.t / TCK + 2;
        let all = |s: &mut Bus, cycle: u64, ras: u32, cas: u32, we: u32, ba: u32, a: u32| {
          for cid in 0..(s.s.logical_ranks() / 4).max(1) as u64 {
            let cycle = cycle + cid;
            let e = cycle * TCK;
            s.at(e - TCK / 2);
            s.p.cs_n = Bits::known(0xf & !((1u32 << cs_inputs(s.s.logical_ranks())) - 1));
            s.p.cid = Bits::known(cid as u32);
            s.p.base.ras_n = Bits::known(ras);
            s.p.base.cas_n = Bits::known(cas);
            s.p.base.we_n = Bits::known(we);
            s.p.base.ba = Bits::known(ba);
            s.p.base.a = Bits::known(a);
            s.ev();
            s.at(e + TCK / 2);
            s.p.cs_n = Bits::known(0xf);
            s.p.base.ras_n = Bits::known(1);
            s.p.base.cas_n = Bits::known(1);
            s.p.base.we_n = Bits::known(1);
            s.ev();
          }
        };
        c += tm.t("tXPR").nck as u64;
        for (n, mr) in [2u32, 3, 1, 0].into_iter().enumerate() {
            all(self, c, 0, 0, 0, mr, ops[mr as usize]);
            c += tm.t("tMRD").nck as u64 + if n == 3 { tm.t("tMOD").nck as u64 } else { 0 };
        }
        all(self, c, 1, 1, 0, 0, 1 << 10);
        c += tm.t("tZQinit").nck as u64 + 4;
        self.at(c * TCK);
    }
}

#[test]
fn stack_rules_have_negatives_and_at_limit_positives() {
    // ACT of logical rank 1 right after the ACT of rank 0: tRRD_dlr = 4 nCK
    for (gap, bad) in [(4u64, false), (3, true)] {
        let mut b = Bus::new(2);
        b.init();
        let c = b.cyc + 4;
        b.cmd(c, 0, Cmd::Act { ba: 0, row: 1 });
        b.cmd(c + gap, 1, Cmd::Act { ba: 0, row: 1 });
        b.at((c + 8) * TCK);
        let r: BTreeSet<AddRule> = b.s.stack_violations().iter().map(|v| v.rule).collect();
        if bad {
            assert_eq!(r, BTreeSet::from([AddRule::TrrdDlr]));
        } else {
            assert!(r.is_empty(), "{:?}", b.s.stack_violations());
        }
        assert!(b.s.violations().iter().all(|(_, v)| v.rule != Rule::tRRD), "the planar tRRD_slr does not apply across logical ranks");
    }
    // tFAW_dlr = 16 nCK: four ACTs spaced 4 nCK over two logical ranks, the fifth 16 nCK after the first
    for (gap, bad) in [(16u64, false), (15, true)] {
        let mut b = Bus::new(4);
        b.init();
        let c = b.cyc + 4;
        for k in 0..4u64 {
            b.cmd(c + 4 * k, (k % 4) as u32, Cmd::Act { ba: 0, row: 1 });
        }
        b.cmd(c + gap, 0, Cmd::Act { ba: 1, row: 1 });
        b.at((c + 24) * TCK);
        let r: BTreeSet<AddRule> = b.s.stack_violations().iter().map(|v| v.rule).collect();
        if bad {
            // tFAW_dlr = 4 x tRRD_dlr: a fifth ACT one nCK early is also one nCK inside tRRD_dlr of the fourth (shadowed, like tRC / tRP)
            assert_eq!(r, BTreeSet::from([AddRule::TrrdDlr, AddRule::TfawDlr]));
        } else {
            assert!(r.is_empty(), "{:?}", b.s.stack_violations());
        }
    }
    // tCCD_dlr (RD / RD of different logical ranks: tCCD = 4) and the turnarounds
    for (gap, bad) in [(4u64, false), (3, true)] {
        let mut b = Bus::new(2);
        b.init();
        let c = b.cyc + 4;
        b.cmd(c, 0, Cmd::Act { ba: 0, row: 1 });
        b.cmd(c + 4, 1, Cmd::Act { ba: 0, row: 1 });
        let r0 = c + 4 + 12;
        b.cmd(r0, 0, Cmd::Rd { ba: 0, col: 0, ap: false, bc4: Some(false) });
        b.cmd(r0 + gap, 1, Cmd::Rd { ba: 0, col: 0, ap: false, bc4: Some(false) });
        b.at((r0 + 30) * TCK);
        let r: BTreeSet<AddRule> = b.s.stack_violations().iter().map(|v| v.rule).collect();
        if bad {
            assert_eq!(r, BTreeSet::from([AddRule::TccdDlr]));
        } else {
            assert!(r.is_empty(), "{:?}", b.s.stack_violations());
        }
    }
    // write after read across logical ranks: RL + BL/2 + 2 - WL (11 + 4 + 2 - 8 = 9); read after write: CWL + BL/2 + tWTR (8 + 4 + 6 = 18)
    for (gap, bad) in [(9u64, false), (8, true)] {
        let mut b = Bus::new(2);
        b.init();
        let c = b.cyc + 4;
        b.cmd(c, 0, Cmd::Act { ba: 0, row: 1 });
        b.cmd(c + 4, 1, Cmd::Act { ba: 0, row: 1 });
        let r0 = c + 4 + 12;
        b.cmd(r0, 0, Cmd::Rd { ba: 0, col: 0, ap: false, bc4: Some(false) });
        b.cmd(r0 + gap, 1, Cmd::Wr { ba: 0, col: 0, ap: false, bc4: Some(false) });
        b.at((r0 + 40) * TCK);
        let r: BTreeSet<AddRule> = b.s.stack_violations().iter().map(|v| v.rule).collect();
        if bad {
            assert!(r.contains(&AddRule::TturnDlr), "{r:?}");
        } else {
            assert!(!r.contains(&AddRule::TturnDlr), "{:?}", b.s.stack_violations());
        }
    }
    // tRFC_dlr: 90 ns for a 4 Gb logical rank = 72 nCK at 1250 ps
    for (gap, bad) in [(72u64, false), (71, true)] {
        let mut b = Bus::new(2);
        b.init();
        let c = b.cyc + 4;
        b.cmd(c, 0, Cmd::Ref);
        b.cmd(c + gap, 1, Cmd::Ref);
        b.at((c + gap + 8) * TCK);
        let r: BTreeSet<AddRule> = b.s.stack_violations().iter().map(|v| v.rule).collect();
        if bad {
            assert_eq!(r, BTreeSet::from([AddRule::TrfcDlr]));
        } else {
            assert!(r.is_empty(), "{:?}", b.s.stack_violations());
        }
    }
    // one chip select per command (MRS excepted); a chip ID beyond the stack height
    let mut b = Bus::new(2);
    b.init();
    let c = b.cyc + 4;
    let e = c * TCK;
    b.at(e - TCK / 2);
    b.p.cs_n = Bits::known(0b1100);
    b.p.base.ras_n = Bits::known(0);
    b.p.base.cas_n = Bits::known(1);
    b.p.base.we_n = Bits::known(1);
    b.ev();
    b.at(e + TCK / 2);
    b.p.cs_n = Bits::known(0xf);
    b.p.base.ras_n = Bits::known(1);
    b.ev();
    let c = c + 8;
    let e = c * TCK;
    b.at(e - TCK / 2);
    b.p.cs_n = Bits::known(0b1011);
    b.p.base.ras_n = Bits::known(0);
    b.ev();
    b.at(e + TCK / 2);
    b.p.cs_n = Bits::known(0xf);
    b.p.base.ras_n = Bits::known(1);
    b.ev();
    let r: Vec<AddRule> = b.s.stack_violations().iter().map(|v| v.rule).collect();
    assert_eq!(r, vec![AddRule::CsMulti, AddRule::CidRange], "{:?}", b.s.stack_violations());
}

#[test]
fn per_logical_rank_refresh_and_planar_rules() {
    // each logical rank has its own refresh interval: rank 1 is refreshed in time, rank 0 is not
    let mut b = Bus::new(2);
    b.init();
    let c = b.cyc + 4;
    b.cmd(c, 0, Cmd::Ref);
    let trefi = 7_800_000 / TCK;
    for k in 0..16u64 {
        b.cmd(c + 80 + k * trefi, 1, Cmd::Ref);
    }
    b.at((c + 80 + 16 * trefi) * TCK);
    let v: Vec<(u32, Rule)> = b.s.violations().iter().map(|(l, v)| (*l, v.rule)).collect();
    assert!(v.contains(&(0, Rule::tREFI_postpone)), "{v:?}");
    assert!(!v.iter().any(|(l, r)| *l == 1 && *r == Rule::tREFI_postpone));
    // tRRD_slr of the planar rule still applies inside one logical rank
    let mut b = Bus::new(2);
    b.init();
    let c = b.cyc + 4;
    b.cmd(c, 0, Cmd::Act { ba: 0, row: 1 });
    b.cmd(c + 4, 0, Cmd::Act { ba: 1, row: 1 });
    b.at((c + 12) * TCK);
    assert!(b.s.violations().iter().any(|(l, v)| *l == 0 && v.rule == Rule::tRRD), "{:?}", b.s.violations());
    assert!(b.s.stack_violations().is_empty());
}

#[test]
fn eight_high_stack_chip_id_selects_the_upper_ranks() {
    // 8 logical ranks: CS0_n .. CS3_n and CID; ranks 1 and 5 share CS1_n and differ in CID
    for (gap, bad) in [(4u64, false), (3, true)] {
        let mut b = Bus::new(8);
        b.init();
        let c = b.cyc + 4;
        b.cmd(c, 5, Cmd::Act { ba: 0, row: 1 });
        b.cmd(c + gap, 1, Cmd::Act { ba: 0, row: 1 });
        b.at((c + 10) * TCK);
        let r: BTreeSet<AddRule> = b.s.stack_violations().iter().map(|v| v.rule).collect();
        assert_eq!(r.contains(&AddRule::TrrdDlr), bad, "{:?}", b.s.stack_violations());
        assert!(b.s.violations().is_empty(), "{:?}", b.s.violations());
        assert_ne!(b.s.rank(5).bank_state(0), ddr3::BankState::Idle);
        assert_ne!(b.s.rank(1).bank_state(0), ddr3::BankState::Idle);
        assert_eq!(b.s.rank(0).bank_state(0), ddr3::BankState::Idle);
    }
}

/// A run over stacks of 2 / 4 / 8 logical ranks: every round each rank is activated, read and precharged on a staggered schedule (6 nCK apart, the
/// cross-rank commands never closer than tRRD_dlr / tFAW_dlr / tCCD_dlr) and one rank per round is refreshed; the run must be clean, and is repeated
/// with the schedule squeezed to 3 nCK, which must report only the cross-rank rules (so the check is not vacuous).
#[test]
fn staggered_multi_rank_run_is_clean_and_the_squeezed_run_is_not() {
    for lr in [2u32, 4, 8] {
        for (stride, clean) in [(6u64, true), (3, false)] {
            let mut b = Bus::new(lr);
            b.init();
            let base0 = b.cyc + 8;
            let round = 400u64;
            for k in 0..(lr as u64 * 3) {
                let base = base0 + k * round;
                let mut cmds: Vec<(u64, u32, u8)> = Vec::new();
                for r in 0..lr {
                    cmds.push((base + stride * r as u64, r, 0));
                    cmds.push((base + 24 + stride * r as u64 + 1, r, 1));
                    cmds.push((base + 90 + stride * r as u64 + 2, r, 2));
                }
                cmds.push((base + 160, (k % lr as u64) as u32, 3));
                cmds.sort();
                for (c, r, kind) in cmds {
                    let ba = r % 8;
                    match kind {
                        0 => b.cmd(c, r, Cmd::Act { ba, row: 1 }),
                        1 => b.cmd(c, r, Cmd::Rd { ba, col: 0, ap: false, bc4: Some(false) }),
                        2 => b.cmd(c, r, Cmd::Pre { ba }),
                        _ => b.cmd(c, r, Cmd::Ref),
                    }
                }
            }
            b.at((base0 + lr as u64 * 3 * round + 40) * TCK);
            if clean {
                assert!(b.s.stack_violations().is_empty(), "{lr}H: {:?}", b.s.stack_violations());
                assert!(b.s.violations().is_empty(), "{lr}H: {:?}", &b.s.violations()[..b.s.violations().len().min(4)]);
            } else {
                let r: BTreeSet<AddRule> = b.s.stack_violations().iter().map(|v| v.rule).collect();
                assert!(r.contains(&AddRule::TrrdDlr) && r.contains(&AddRule::TccdDlr), "{lr}H: {r:?}");
                assert!(r.iter().all(|x| matches!(x, AddRule::TrrdDlr | AddRule::TfawDlr | AddRule::TccdDlr)), "{lr}H: {r:?}");
            }
        }
    }
}
