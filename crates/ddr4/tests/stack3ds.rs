// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ADD-DDR4-3DS: the 3D stacked DDR4 addendum JESD79-4-1B as an add-only composite of planar devices: the generated tables match the TOML, every
//! logical-rank rule has a one-nCK negative and an at-limit positive, an 8-high stack selects ranks by chip ID, refresh is accounted per logical rank
//! and the planar rules still apply inside a logical rank. The planar `Rule` registry and its catalogue gates are untouched (`StackRule`).

mod common;
use common::*;
use ddr4::stack::{Stack3ds, StackRule, chip_id_pins, tccd_dlr, trfc_dlr_ns};
use ddr4::{Bits, Config, Density, Options, PinsIn, Rule, Width};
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
fn tables_match_toml_and_spec_values() {
    let text = include_str!("../../../docs/ref/ddr4/3ds.toml");
    assert_eq!(fnv1a64(text.as_bytes()), ddr4::stack_gen::SOURCE_HASH, "3ds.toml changed: run python3 tools/ddr4/gen_3ds.py");
    // tCCD_dlr = max(4 nCK, X ns) (Tables 15-18), transcribed a second time: (tCK ps, ps part, nCK)
    for (tck, ps, nck) in [(1250, 5000, 4), (1071, 4284, 4), (937, 3748, 4), (833, 3748, 5), (750, 3748, 5), (682, 3410, 5), (625, 3125, 5)] {
        assert_eq!(tccd_dlr(tck), (ps, nck), "tCK {tck}");
    }
    // tRFC_dlr (Table 19)
    for (d, o, v) in [(4, false, [90, 55, 40]), (8, false, [120, 90, 55]), (16, false, [190, 120, 90]), (16, true, [120, 90, 55])] {
        for (i, r) in [1u32, 2, 4].into_iter().enumerate() {
            assert_eq!(trfc_dlr_ns(d, o, r), Some(v[i]), "{d} Gb {r}X");
        }
    }
    assert_eq!(trfc_dlr_ns(8, false, 3), None);
    assert_eq!((ddr4::stack_gen::TRRD_DLR_NCK, ddr4::stack_gen::TFAW_DLR_NCK), (4, 16));
    assert_eq!([2, 4, 8].map(chip_id_pins), [Some(1), Some(2), Some(3)]);
    assert_eq!(chip_id_pins(3), None);
}

const TCK: u64 = 833;

struct Bus {
    s: Stack3ds,
    p: PinsIn,
    t: u64,
    cyc: u64,
}

fn bits(ras: bool, cas: bool, we: bool) -> u32 {
    (ras as u32) << 16 | (cas as u32) << 15 | (we as u32) << 14
}

fn cfg() -> Config {
    Config::with_options(Width::X8, Density::Gb8, "DDR4-2400R", TCK as u32, Options::fast_init(20_000, 20_000)).unwrap()
}

impl Bus {
    fn new(lr: u32) -> Bus {
        let p = PinsIn {
            a: Bits::known(0),
            bg: Bits::known(0),
            ba: Bits::known(0),
            act_n: Bits::known(1),
            par: Bits::known(0),
            c: Bits::known(0),
            cs_n: Bits::known(1),
            ..PinsIn::default()
        };
        let mut b = Bus { s: Stack3ds::new(cfg(), lr).unwrap(), p, t: 0, cyc: 0 };
        b.s.eval(0, &b.p);
        b
    }
    fn ev(&mut self) {
        self.s.eval(self.t, &self.p);
    }
    /// Clock edges up to `t` (rise at k x tCK, fall half a clock later).
    fn at(&mut self, t: u64) {
        loop {
            let rise = (self.cyc + 1) * TCK;
            let fall = self.cyc * TCK + TCK / 2;
            let (et, is_rise) = if self.cyc > 0 && fall > self.t && fall < rise { (fall, false) } else { (rise, true) };
            if et > t {
                break;
            }
            self.t = et;
            if is_rise {
                self.cyc += 1;
                self.p.ck_t = Bits::known(1);
                self.p.ck_c = Bits::known(0);
            } else {
                self.p.ck_t = Bits::known(0);
                self.p.ck_c = Bits::known(1);
            }
            self.ev();
        }
        self.t = t;
        self.ev();
    }
    /// `(act_n, a, bg, ba)` of a command for rank `lr` at rising edge `cycle`.
    fn raw(&mut self, cycle: u64, lr: u32, act_n: bool, a: u32, bg: u32, ba: u32) {
        let e = cycle * TCK;
        self.at(e - TCK / 2);
        self.p.cs_n = Bits::known(0);
        self.p.c = Bits::known(lr);
        self.p.act_n = Bits::known(act_n as u32);
        self.p.a = Bits::known(a);
        self.p.bg = Bits::known(bg);
        self.p.ba = Bits::known(ba);
        self.ev();
        self.at(e + TCK / 2);
        self.p.cs_n = Bits::known(1);
        self.p.act_n = Bits::known(1);
        self.ev();
    }
    fn act(&mut self, cycle: u64, lr: u32, bg: u32, ba: u32) {
        self.raw(cycle, lr, false, 1, bg, ba);
    }
    fn rd(&mut self, cycle: u64, lr: u32, bg: u32, ba: u32) {
        self.raw(cycle, lr, true, bits(true, false, true) | 1 << 12, bg, ba);
    }
    fn wr(&mut self, cycle: u64, lr: u32, bg: u32, ba: u32) {
        self.raw(cycle, lr, true, bits(true, false, false) | 1 << 12, bg, ba);
    }
    fn refresh(&mut self, cycle: u64, lr: u32) {
        self.raw(cycle, lr, true, bits(false, false, true), 0, 0);
    }
    /// RESET# release, CKE, tXPR, the seven MRS and ZQCL broadcast to every logical rank (one register set / ZQ pin per stack).
    fn init(&mut self) {
        let mut h = Harness::new(cfg());
        let ops = h.mr_values(&MrSetup::default());
        let tm = h.dev.timings().clone();
        self.at(20_000);
        self.p.reset_n = Bits::known(1);
        self.ev();
        self.at(20_000 + 20_000 + 2 * TCK);
        self.p.cke = Bits::known(1);
        self.ev();
        let mut c = self.t / TCK + 2 + tm.t("tXPR").nck as u64;
        for mr in [3u32, 6, 5, 4, 2, 1, 0] {
            self.raw(c, 0, true, ops[mr as usize] & 0x23fff, (mr >> 2) & 1, mr & 3);
            c += tm.t("tMRD").nck as u64;
        }
        c += tm.t("tMOD").nck as u64;
        self.raw(c, 0, true, bits(true, true, false) | 1 << 10, 0, 0);
        c += tm.t("tZQinit").nck as u64 + 4;
        self.at(c * TCK);
    }
    fn rules(&self) -> BTreeSet<StackRule> {
        self.s.stack_violations().iter().map(|v| v.rule).collect()
    }
}

fn check(bus: &Bus, bad: bool, want: &[StackRule]) {
    let r = bus.rules();
    if bad {
        assert_eq!(r, want.iter().copied().collect::<BTreeSet<_>>(), "{:?}", bus.s.stack_violations());
    } else {
        assert!(r.is_empty(), "{:?}", bus.s.stack_violations());
    }
}

#[test]
fn init_leaves_every_logical_rank_idle_and_clean() {
    for lr in [2u32, 4, 8] {
        let mut b = Bus::new(lr);
        b.init();
        assert!(b.s.violations().is_empty(), "{lr}H: {:?}", b.s.violations());
        assert!(b.s.stack_violations().is_empty());
        for i in 0..lr {
            assert_eq!(b.s.rank(i).rank_state(), ddr4::RankState::Idle, "{lr}H rank {i}");
        }
    }
}

#[test]
fn rrd_faw_ccd_rfc_negatives_and_at_limit_positives() {
    // tRRD_dlr = 4 nCK
    for (gap, bad) in [(4u64, false), (3, true)] {
        let mut b = Bus::new(2);
        b.init();
        let c = b.cyc + 4;
        b.act(c, 0, 0, 0);
        b.act(c + gap, 1, 0, 0);
        b.at((c + 10) * TCK);
        check(&b, bad, &[StackRule::TrrdDlr]);
        assert!(b.s.violations().iter().all(|(_, v)| v.rule != Rule::tRRD_S && v.rule != Rule::tRRD_L), "tRRD_slr does not apply across logical ranks");
    }
    // tFAW_dlr = 16 nCK is 4 x tRRD_dlr: one nCK early is also one nCK inside tRRD_dlr (shadowed)
    for (gap, bad) in [(16u64, false), (15, true)] {
        let mut b = Bus::new(4);
        b.init();
        let c = b.cyc + 4;
        for k in 0..4u64 {
            b.act(c + 4 * k, k as u32, 0, 0);
        }
        b.act(c + gap, 0, 1, 0);
        b.at((c + 24) * TCK);
        check(&b, bad, &[StackRule::TrrdDlr, StackRule::TfawDlr]);
    }
    // tCCD_dlr = max(4 nCK, 3.748 ns) = 5 nCK at 833 ps: RD/RD and WR/WR of different logical ranks
    for is_rd in [true, false] {
        for (gap, bad) in [(5u64, false), (4, true)] {
            let mut b = Bus::new(2);
            b.init();
            let c = b.cyc + 4;
            b.act(c, 0, 0, 0);
            b.act(c + 4, 1, 0, 0);
            let r0 = c + 4 + 20;
            if is_rd {
                b.rd(r0, 0, 0, 0);
                b.rd(r0 + gap, 1, 0, 0);
            } else {
                b.wr(r0, 0, 0, 0);
                b.wr(r0 + gap, 1, 0, 0);
            }
            b.at((r0 + 40) * TCK);
            check(&b, bad, &[StackRule::TccdDlr]);
        }
    }
    // tRFC_dlr = 120 ns (8 Gb, 1X) = 145 nCK at 833 ps
    for (gap, bad) in [(145u64, false), (144, true)] {
        let mut b = Bus::new(2);
        b.init();
        let c = b.cyc + 4;
        b.refresh(c, 0);
        b.refresh(c + gap, 1);
        b.at((c + gap + 8) * TCK);
        check(&b, bad, &[StackRule::TrfcDlr]);
    }
}

#[test]
fn chip_id_beyond_the_stack_height_is_reported() {
    for (lr, cid, bad) in [(2u32, 1u32, false), (2, 2, true), (4, 3, false), (4, 4, true), (8, 7, false)] {
        let mut b = Bus::new(lr);
        b.init();
        let c = b.cyc + 4;
        b.act(c, cid, 0, 0);
        b.at((c + 6) * TCK);
        check(&b, bad, &[StackRule::CidRange]);
    }
}

#[test]
fn eight_high_stack_selects_ranks_by_chip_id() {
    for (gap, bad) in [(4u64, false), (3, true)] {
        let mut b = Bus::new(8);
        b.init();
        let c = b.cyc + 4;
        b.act(c, 5, 0, 0);
        b.act(c + gap, 1, 0, 0);
        b.at((c + 10) * TCK);
        check(&b, bad, &[StackRule::TrrdDlr]);
        assert!(b.s.violations().is_empty(), "{:?}", b.s.violations());
        for (lr, open) in [(5u32, true), (1, true), (0, false), (7, false)] {
            assert_eq!(b.s.rank(lr).bank_state(0, 0) != ddr4::BankState::Idle, open, "rank {lr}");
        }
    }
}

#[test]
fn refresh_is_accounted_per_logical_rank_and_planar_rules_apply_inside_a_rank() {
    let mut b = Bus::new(2);
    b.init();
    let c = b.cyc + 4;
    b.refresh(c, 0);
    let trefi = 7_800_000 / TCK;
    for k in 0..16u64 {
        b.refresh(c + 160 + k * trefi, 1);
    }
    b.at((c + 160 + 16 * trefi) * TCK);
    let v: Vec<(u32, Rule)> = b.s.violations().iter().map(|(l, v)| (*l, v.rule)).collect();
    assert!(v.contains(&(0, Rule::tREFI_postpone)), "{v:?}");
    assert!(!v.iter().any(|(l, r)| *l == 1 && *r == Rule::tREFI_postpone), "{v:?}");
    // tRRD_L of the planar rule still applies to two banks of one group inside one logical rank (4 nCK < tRRD_L = 6 nCK at 2400)
    let mut b = Bus::new(2);
    b.init();
    let c = b.cyc + 4;
    b.act(c, 0, 0, 0);
    b.act(c + 4, 0, 0, 1);
    b.at((c + 12) * TCK);
    assert!(b.s.violations().iter().any(|(l, v)| *l == 0 && v.rule == Rule::tRRD_L), "{:?}", b.s.violations());
    assert!(b.s.stack_violations().is_empty());
}

/// A seeded run over stacks of 2 / 4 / 8 logical ranks: every round each rank is activated, read and precharged on a staggered schedule (6 nCK apart,
/// the cross-rank commands never closer than tRRD_dlr / tFAW_dlr / tCCD_dlr) and one rank per round is refreshed; the run must be clean, and is
/// repeated with the schedule squeezed to 3 nCK, which must report only the cross-rank rules (so the check is not vacuous).
#[test]
fn staggered_multi_rank_run_is_clean_and_the_squeezed_run_is_not() {
    for lr in [2u32, 4, 8] {
        for (stride, clean) in [(6u64, true), (3, false)] {
            let mut b = Bus::new(lr);
            b.init();
            let base0 = b.cyc + 8;
            let round = 600u64;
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
                    let bg = r % 4;
                    match kind {
                        0 => b.act(c, r, bg, 0),
                        1 => b.rd(c, r, bg, 0),
                        2 => b.raw(c, r, true, bits(false, true, false), bg, 0),
                        _ => b.refresh(c, r),
                    }
                }
            }
            b.at((base0 + lr as u64 * 3 * round + 40) * TCK);
            if clean {
                assert!(b.s.stack_violations().is_empty(), "{lr}H: {:?}", b.s.stack_violations());
                assert!(b.s.violations().is_empty(), "{lr}H: {:?}", &b.s.violations()[..b.s.violations().len().min(4)]);
            } else {
                let r = b.rules();
                assert!(r.contains(&StackRule::TrrdDlr) && r.contains(&StackRule::TccdDlr), "{lr}H: {r:?}");
                assert!(r.iter().all(|x| matches!(x, StackRule::TrrdDlr | StackRule::TfawDlr | StackRule::TccdDlr)), "{lr}H: {r:?}");
            }
        }
    }
}
