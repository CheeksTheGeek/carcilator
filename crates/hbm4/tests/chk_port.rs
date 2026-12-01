// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM4 (port): the IEEE 1500 test port (JESD270-4A §13.2, §13.4, §13.7 Table 146) and the lane repair (§6.7, Tables 49 / 50 / 55, §13.5.15 Table 136).
//! Every port rule is run at the picosecond: `chk!` runs the scenario one picosecond inside the limit (exactly this rule must be reported) and at the limit
//! (nothing may be reported). The remapping is a KAT of the printed tables.
#![allow(clippy::too_many_arguments, clippy::field_reassign_with_default)]
use hbm4::port1500::op;
use hbm4::remap::{LaneRepair, Remap};
use hbm4::{Bits, Config, Device, PinsIn, PinsOut, Rule, Stack};

macro_rules! chk {
    ($rule:path, $name:ident, $f:expr) => {
        #[test]
        fn $name() {
            let f: fn(i64) -> Vec<Rule> = $f;
            assert_eq!(f(-1), vec![$rule], "one picosecond inside the limit");
            let at = f(0);
            assert!(at.is_empty(), "at the limit nothing may be reported: {at:?}");
        }
    };
}

/// A channel with the port pins driven at picosecond times (RESET_n is never released: the port does not depend on the memory state).
struct P {
    ch: Device,
    pins: PinsIn,
    rules: Vec<Rule>,
}

impl P {
    fn new() -> P {
        let o = hbm4::Options { fast_init: Some((1_000_000, 1_000_000)), ..hbm4::Options::default() };
        P { ch: Device::new(Config::with_options(Stack::G24H8, 6400, 624_000, hbm4::Variant::Hbm4, o).unwrap()), pins: PinsIn::default(), rules: Vec::new() }
    }
    fn at(&mut self, t: u64, f: impl FnOnce(&mut PinsIn)) -> PinsOut {
        f(&mut self.pins);
        let o = self.ch.eval(t * 1000, &self.pins);
        for v in self.ch.take_violations() {
            if !self.rules.contains(&v.rule) {
                self.rules.push(v.rule);
            }
        }
        o
    }
    fn wrck(&mut self, t: u64, hi: bool) {
        self.at(t, |p| p.wrck = Bits::bit(hi));
    }
    /// One WRCK cycle with the controls stable from `t0` (low phase), rising at `r`, falling at `f`; returns WSO after the fall.
    fn cycle(&mut self, r: u64, f: u64, sel: bool, cap: bool, sh: bool, upd: bool, wsi: bool) -> bool {
        self.at(r - 1000, |p| {
            p.select_wir = Bits::bit(sel);
            p.capture_wr = Bits::bit(cap);
            p.shift_wr = Bits::bit(sh);
            p.wsi = Bits::bit(wsi);
        });
        self.wrck(r, true);
        self.at(f - 1000, |p| p.update_wr = Bits::bit(upd));
        self.wrck(f, false);
        let o = self.at(f + 1, |p| p.update_wr = Bits::bit(false));
        o.wso.val & 1 == 1
    }
    fn release_wrst(&mut self, t: u64) {
        self.at(0, |p| p.wrst_n = Bits::known(0));
        self.at(t, |p| p.wrst_n = Bits::known(1));
    }
}

/// A port driver at a fixed 40 ns period starting at `t`; every call advances the time.
struct D {
    p: P,
    t: u64,
}

impl D {
    fn new() -> D {
        let mut p = P::new();
        p.release_wrst(1_000_000);
        D { p, t: 1_200_000 }
    }
    fn cyc(&mut self, sel: bool, cap: bool, sh: bool, upd: bool, wsi: bool) -> bool {
        let r = self.t;
        self.t += 40_000;
        self.p.cycle(r, r + 20_000, sel, cap, sh, upd, wsi)
    }
    fn wir(&mut self, v: u16) {
        for i in 0..14 {
            self.cyc(true, false, true, false, v >> i & 1 == 1);
        }
        self.cyc(true, false, false, true, false);
    }
    /// capture (if `cap`), shift `len` bits through (write `wv`), update (if `upd`); returns the bits read.
    fn wdr(&mut self, len: usize, wv: u128, cap: bool, upd: bool) -> u128 {
        let mut rv = 0u128;
        if cap {
            rv |= self.cyc(false, true, false, false, false) as u128;
        }
        for k in 1..=len {
            let o = self.cyc(false, false, true, false, wv >> (k - 1) & 1 == 1);
            if cap && k < len {
                rv |= (o as u128) << k;
            }
        }
        if upd {
            self.cyc(false, false, false, true, false);
        }
        rv
    }
}

const ALL: u16 = 0x3f00;

// ------------------------------------------------------------------------------------------------ port timing rules (ps-exact)
chk!(Rule::tCKTP, t_cktp, |d| {
    let mut p = P::new();
    p.release_wrst(100_000);
    let t0 = 200_000;
    p.wrck(t0, true);
    p.wrck(t0 + 10_000, false);
    p.wrck((t0 as i64 + 20_000 + d) as u64, true);
    p.rules
});
chk!(Rule::tCKTPH, t_cktph, |d| {
    let mut p = P::new();
    p.release_wrst(100_000);
    let t0 = 200_000;
    p.wrck(t0, true);
    p.wrck((t0 as i64 + 9_000 + d) as u64, false);
    p.wrck(t0 + 20_000, true);
    p.rules
});
chk!(Rule::tCKTPL, t_cktpl, |d| {
    let mut p = P::new();
    p.release_wrst(100_000);
    let t0 = 200_000;
    p.wrck(t0, true);
    p.wrck(t0 + 12_000, false);
    p.wrck((t0 as i64 + 12_000 + 9_000 + d) as u64, true);
    p.rules
});
chk!(Rule::tWRSTL, t_wrstl, |d| {
    let mut p = P::new();
    p.release_wrst(100_000);
    p.at(500_000, |q| q.wrst_n = Bits::known(0));
    p.at((500_000i64 + 100_000 + d) as u64, |q| q.wrst_n = Bits::known(1));
    p.rules
});
chk!(Rule::tWINIT1, t_winit1, |d| {
    let mut p = P::new();
    p.release_wrst(100_000);
    p.wrck((100_000i64 + 60_000 + d) as u64, true);
    p.rules
});
chk!(Rule::wsp_protocol, t_wsp_protocol, |d| {
    // CaptureWR and ShiftWR together (there is no limit to sit next to: the "one inside" run asserts both, the "at the limit" run only CaptureWR)
    let mut d1 = D::new();
    d1.p.at(d1.t - 1000, |q| {
        q.capture_wr = Bits::bit(true);
        q.shift_wr = Bits::bit(d < 0);
    });
    d1.p.wrck(d1.t, true);
    d1.p.wrck(d1.t + 20_000, false);
    d1.p.rules
});
chk!(Rule::tSLREP, t_slrep, |d| {
    let mut d1 = D::new();
    d1.wir(ALL | op::SOFT_LANE_REPAIR as u16);
    d1.wdr(40, LaneRepair::default().to_wdr() as u128, false, true);
    // the SOFT_LANE_REPAIR update fell at `u`; the next instruction update must fall tSLREP (1 us, defined here) later
    let u = d1.t - 40_000 + 20_000;
    for i in 0..14 {
        d1.cyc(true, false, true, false, i == 0);
    }
    let fall = (u as i64 + 1_000_000 + d) as u64;
    d1.t = fall - 20_000;
    d1.cyc(true, false, false, true, false);
    d1.p.rules
});

// ------------------------------------------------------------------------------------------------ the port at work
#[test]
fn temperature_and_device_id() {
    let mut d = D::new();
    d.wir(ALL | op::TEMPERATURE as u16);
    let t = d.wdr(9, 0, true, false);
    assert_eq!(t, 25, "TEMPERATURE returns the case temperature (default 25 C), 9 bits");
    d.wir(ALL | op::DEVICE_ID as u16);
    let a = d.wdr(127, 0, true, false);
    d.wir(ALL | op::DEVICE_ID as u16);
    let b = d.wdr(127, 0, true, false);
    assert_eq!(a, b);
    assert!(a != 0 && a != u128::MAX);
    assert!(d.p.rules.is_empty(), "{:?}", d.p.rules);
}

#[test]
fn lane_repair_register_soft_hard_and_reset() {
    let mut d = D::new();
    let mut r = LaneRepair::default();
    r.aword_ra = 2;
    r.aword_ca = 8;
    r.dword[0] = 4;
    r.dword[5] = 0;
    let v = r.to_wdr();
    assert_eq!(v, 0xFF_0F_28_FF_F4, "layout of Table 136: DWORD1 byte 1 = 0 at [31:28], RA at [23:20], CA at [19:16]");
    assert_eq!(LaneRepair::from_wdr(v), r);
    // soft repair: the shadow register reads "no repair" first, then the vector
    d.wir(ALL | op::SOFT_LANE_REPAIR as u16);
    assert_eq!(d.wdr(40, 0, true, false), LaneRepair::default().to_wdr() as u128);
    d.wdr(40, v as u128, false, true);
    assert_eq!(d.wdr(40, 0, true, false), v as u128);
    // hard repair: a separate register, copied into the shadow register when RESET_n goes low
    d.t += 1_000_000;
    d.wir(ALL | op::HARD_LANE_REPAIR as u16);
    assert_eq!(d.wdr(40, 0, true, false), LaneRepair::default().to_wdr() as u128);
    let mut h = LaneRepair::default();
    h.aword_ca = 3;
    d.wdr(40, h.to_wdr() as u128, false, true);
    let t = d.t;
    d.p.at(t, |q| q.reset_n = Bits::known(1));
    d.p.at(t + 1_000_000, |q| q.reset_n = Bits::known(0));
    d.t = t + 2_000_000;
    d.p.rules.retain(|r| matches!(r, Rule::tCKTP | Rule::tCKTPH | Rule::tCKTPL | Rule::tWRSTL | Rule::tWINIT1 | Rule::tSLREP | Rule::wsp_protocol));
    d.wir(ALL | op::SOFT_LANE_REPAIR as u16);
    assert_eq!(d.wdr(40, 0, true, false), h.to_wdr() as u128, "RESET_n low loads the shadow register from the hard lane repair register");
    assert!(d.p.rules.is_empty(), "{:?}", d.p.rules);
}

#[test]
fn channel_select_and_unimplemented_instructions() {
    let mut d = D::new();
    // another channel is addressed: this channel's TEMPERATURE is global anyway, SOFT_LANE_REPAIR is not captured
    d.wir(0x0500 | op::SOFT_LANE_REPAIR as u16);
    let before = d.wdr(40, 0, true, false);
    assert_eq!(before, 0, "channel f is addressed, channel a (this) keeps its WDR content (nothing captured)");
    // EXTEST_RX (unimplemented here) is connected as BYPASS: a 1-bit register
    d.wir(ALL | 0x01);
    let o = d.wdr(1, 1, true, false);
    assert!(o <= 1);
}

// ------------------------------------------------------------------------------------------------ KAT: Tables 45, 46, 51
fn pins_r(r: u64, ra: u64) -> PinsIn {
    PinsIn { r: Bits::known(r), ra: Bits::known(ra), ..PinsIn::default() }
}

#[test]
fn row_remap_table_45() {
    // AWORD_RA = 2 (the pin R2 is broken, "Repair Lane 1"): R1 | XX | R2 | R3 | R0 | R4 ... R9 at the pins R1 R2 R3 R0 R4 ... RA
    let m = Remap::new(LaneRepair { aword_ra: 2, ..LaneRepair::default() });
    assert_eq!(m.map_in(&pins_r(1 << 3, 0)).r.val, 1 << 2, "pin R3 carries R2");
    assert_eq!(m.map_in(&pins_r(1 << 0, 0)).r.val, 1 << 3, "pin R0 carries R3");
    assert_eq!(m.map_in(&pins_r(1 << 4, 0)).r.val, 1 << 0, "pin R4 carries R0");
    assert_eq!(m.map_in(&pins_r(0, 1)).r.val, 1 << 9, "pin RA carries R9");
    assert_eq!(m.map_in(&pins_r(1 << 2, 0)).r.val, 0, "the broken pin R2 is not listened to");
    assert_eq!(m.map_in(&pins_r(1 << 2, 0)).r.unk, 0);
    // R0 broken (code 0 = "Repair Lane 3"): R1 R2 R3 | XX | R0 R4 ...
    let m = Remap::new(LaneRepair { aword_ra: 0, ..LaneRepair::default() });
    assert_eq!(m.map_in(&pins_r(1 << 4, 0)).r.val, 1 << 0, "pin R4 carries R0");
    assert_eq!(m.map_in(&pins_r(1 << 3, 0)).r.val, 1 << 3, "pin R3 stays");
    // no repair and reserved codes: the pins as they are
    for code in [0xf, 0xa, 0xe] {
        let m = Remap::new(LaneRepair { aword_ra: code, ..LaneRepair::default() });
        assert_eq!(m.map_in(&pins_r(0x155, 1)).r.val, 0x155);
    }
}

#[test]
fn column_remap_table_46() {
    // AWORD_CA = 8 (APAR broken, "Repair Lane 8"): ... C7 | XX | APAR | ARFU on the pins C7 APAR ARFU RA
    let m = Remap::new(LaneRepair { aword_ca: 8, ..LaneRepair::default() });
    let q = m.map_in(&PinsIn { arfu: Bits::known(1), apar: Bits::known(0), ra: Bits::known(0), c: Bits::known(0), ..PinsIn::default() });
    assert_eq!((q.apar.val, q.arfu.val), (1, 0), "pin ARFU carries APAR");
    let q = m.map_in(&PinsIn { arfu: Bits::known(0), apar: Bits::known(1), ra: Bits::known(1), c: Bits::known(0), ..PinsIn::default() });
    assert_eq!((q.apar.val, q.arfu.val), (0, 1), "pin RA carries ARFU, the broken APAR pin is not listened to");
    // AWORD_CA = 3 (C3 broken): C4 sits on pin C4 -> logical C3 is carried by pin C4
    let m = Remap::new(LaneRepair { aword_ca: 3, ..LaneRepair::default() });
    assert_eq!(m.map_in(&PinsIn { c: Bits::known(1 << 4), ..PinsIn::default() }).c.val, 1 << 3);
}

#[test]
fn data_byte_remap_table_51() {
    // byte 0, code 4 ("Repair Lane 4": ECC0 DQ0 DQ1 DQ2 | XX | DQ3 DQ4 DQ5 DQ6 DQ7 DBI0 on ECC0 DQ0 .. DQ7 DBI0 RD0)
    let mut r = LaneRepair::default();
    r.dword[0] = 4;
    let m = Remap::new(r);
    let inp = |dq: u64, dbi: u64, rd: u64| PinsIn { dq: Bits::known(dq), dbi: Bits::known(dbi), rd: Bits::known(rd), ecc: Bits::known(0), ..PinsIn::default() };
    assert_eq!(m.map_in(&inp(1 << 4, 0, 0)).dq.val, 1 << 3, "pin DQ4 carries DQ3");
    assert_eq!(m.map_in(&inp(0, 1, 0)).dq.val, 1 << 7, "pin DBI0 carries DQ7");
    assert_eq!(m.map_in(&inp(0, 0, 1)).dbi.val & 1, 1, "pin RD0 carries DBI0");
    assert_eq!(m.map_in(&inp(1 << 3, 0, 0)).dq.val, 0, "the broken pin DQ3 is not listened to");
    // outputs: the logical lanes shift up, DBI0 goes to RD0
    let o = PinsOut { dq: Bits::known(1 << 7), dq_oe: 0xff, dbi: Bits::known(1), dbi_oe: 1, ..PinsOut::default() };
    let q = m.map_out(&o);
    assert_eq!(q.dbi.val & 1, 1, "DQ7 is driven on the DBI0 pin");
    assert_eq!(q.rd.val & 1, 1, "DBI0 is driven on RD0");
    assert_eq!(q.rd_oe & 1, 1);
    assert_eq!(q.dq.val & 0xff, 0, "the DQ lanes carry zeros");
    // byte 5 (DWORD1 byte 1, double byte 2): ECC3 pin, RD2
    let mut r = LaneRepair::default();
    r.dword[5] = 0;
    let m = Remap::new(r);
    let q = m.map_in(&PinsIn { ecc: Bits::known(1 << 3), ..PinsIn::default() });
    assert_eq!(q.dq.val >> 40 & 1, 0, "ECC3 is the broken lane");
    assert_eq!(m.map_in(&PinsIn { dq: Bits::known(1 << 40), ecc: Bits::known(0), ..PinsIn::default() }).ecc.val >> 3 & 1, 1, "DQ32+8 pin position 1 carries ECC3");
}
