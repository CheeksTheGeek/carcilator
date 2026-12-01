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
        P::with(Config::with_options(Stack::G24H8, 6400, 624_000, hbm4::Variant::Hbm4, o).unwrap())
    }
    fn with(cfg: Config) -> P {
        P { ch: Device::new(cfg), pins: PinsIn::default(), rules: Vec::new() }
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
        D::from(P::new())
    }
    fn from(mut p: P) -> D {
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

// ================================================================================================ the remaining instructions (§13.5, Table 108)
impl D {
    /// Like `wdr` for registers of any length: capture (if `cap`), shift `wv` (bit 0 first), update (if `upd`); returns the bits read.
    fn wdr_bits(&mut self, wv: &[bool], cap: bool, upd: bool) -> Vec<bool> {
        let len = wv.len();
        let mut rv = vec![false; len];
        if cap {
            rv[0] = self.cyc(false, true, false, false, false);
        }
        for k in 1..=len {
            let o = self.cyc(false, false, true, false, wv[k - 1]);
            if cap && k < len {
                rv[k] = o;
            }
        }
        if upd {
            self.cyc(false, false, false, true, false);
        }
        rv
    }
    fn read(&mut self, instr: u8, len: usize) -> Vec<bool> {
        self.wir(ALL | instr as u16);
        self.wdr_bits(&vec![false; len], true, false)
    }
    fn write(&mut self, instr: u8, v: u64, len: usize) {
        self.wir(ALL | instr as u16);
        let w: Vec<bool> = (0..len).map(|i| i < 64 && v >> i & 1 == 1).collect();
        self.wdr_bits(&w, false, true);
    }
}

fn val(b: &[bool], lo: usize, n: usize) -> u64 {
    (0..n).fold(0u64, |a, i| a | (b[lo + i] as u64) << i)
}

fn d8() -> D {
    // an 8-high stack: SID0 and SID1
    let mut d = D::new();
    d.p.ch.set_temperature_c(25);
    d
}

#[test]
fn channel_temperature_register() {
    let mut d = d8();
    let r = d.read(op::CHANNEL_TEMPERATURE, 36);
    // Table 138: per SID {TEMP[7:0], VALID}; 25 C = 8'b0100_0001 (Table 138 example), unsupported SIDs read invalid and zero
    assert_eq!(val(&r, 1, 8), 0x41);
    assert!(r[0]);
    assert_eq!(val(&r, 10, 8), 0x41);
    assert!(r[9]);
    assert_eq!(val(&r, 19, 17), 0, "SID2 / SID3 unsupported");
    d.p.ch.set_temperature_c(127);
    assert_eq!(val(&d.read(op::CHANNEL_TEMPERATURE, 36), 1, 8), 0xa7, "127 C");
    d.p.ch.set_temperature_c(-40);
    assert_eq!(val(&d.read(op::CHANNEL_TEMPERATURE, 36), 1, 8), 0x00, "-40 C");
}

#[test]
fn wosc_run_and_count() {
    let mut d = d8();
    // WOSC_COUNT at reset: count 0, invalid (Table 128)
    assert_eq!(val(&d.read(op::WOSC_COUNT, 25), 0, 25), 0);
    d.write(op::WOSC_RUN, 1, 1);
    d.wir(ALL | op::WOSC_COUNT as u16);
    let a = d.wdr_bits(&[false; 25], true, false);
    assert!(a[0], "valid once the oscillator has run");
    let ca = val(&a, 1, 24);
    assert!(ca > 0);
    d.write(op::WOSC_RUN, 0, 1);
    let b = d.read(op::WOSC_COUNT, 25);
    let c = d.read(op::WOSC_COUNT, 25);
    assert!(val(&b, 1, 24) > ca, "the count grows while it runs");
    assert_eq!(val(&b, 1, 24), val(&c, 1, 24), "stopped: frozen");
    // starting it again resets the count (Table 128 note 2)
    d.write(op::WOSC_RUN, 1, 1);
    let e = d.read(op::WOSC_COUNT, 25);
    assert!(val(&e, 1, 24) < val(&b, 1, 24));
}

#[test]
fn ecs_error_log_layout() {
    let mut d = d8();
    assert_eq!(val(&d.read(op::ECS_ERROR_LOG, 216)[..64], 0, 64), 0, "no error logged: every VALID bit 0");
    // SID1 PC1 bank 5, row 0x1234, column 9: a UE; SID0 PC0: a CEs and then a CEm (priority: CEm over CEs)
    d.p.ch.log_ecs_error(1, 1, (1 << 4) | 5, 0x1234, 9, hbm4::memory::Severity::Ue);
    d.p.ch.log_ecs_error(0, 0, 3, 7, 1, hbm4::memory::Severity::Ces);
    d.p.ch.log_ecs_error(0, 0, 3, 8, 2, hbm4::memory::Severity::Cem);
    let r = d.read(op::ECS_ERROR_LOG, 216);
    let base = 54 + 27; // SID1, PC1
    assert!(r[base]);
    assert_eq!(val(&r, base + 1, 2), 0b10, "UE");
    assert_eq!(val(&r, base + 3, 5), 9);
    assert_eq!(val(&r, base + 8, 15), 0x1234);
    assert_eq!(val(&r, base + 23, 4), 5);
    assert!(r[0]);
    assert_eq!(val(&r, 1, 2), 0b11, "CEm");
    assert_eq!(val(&r, 8, 15), 8, "the CEm replaces the CEs");
    assert_eq!(val(&r, 23, 4), 3);
    assert!(!r[27] && !r[54], "SID0 PC1 and SID1 PC0 invalid");
}

#[test]
fn hs_rep_cap_and_repairs() {
    let mut d = d8();
    let r = d.read(op::HS_REP_CAP, 256);
    // SID0 / SID1: every bank "2 or more" (11b); SID2 / SID3 unsupported: 0
    assert!((0..64).all(|i| r[i]) && (64..128).all(|i| r[i]));
    assert!(!r[128..].iter().any(|&b| b));
    // SOFT_REPAIR (Table 114): PC0, SID0, bank 3, row 0x55; the capacity is NOT decremented; UNDO restores; LOCK locks
    let soft = |lock: u64, undo: u64, pc: u64, sid: u64, bk: u64, row: u64| lock << 24 | undo << 23 | pc << 22 | sid << 20 | bk << 16 | row << 1 | 1;
    d.write(op::SOFT_REPAIR, soft(0, 0, 0, 0, 3, 0x55), 25);
    assert_eq!(d.read(op::HS_REP_CAP, 256), r, "a soft repair does not decrement HS_REP_CAP");
    // HARD_REPAIR (Table 115): two repairs in PC1 SID1 bank 7 use both resources: 11b -> 01b -> 00b
    let hard = |pc: u64, sid: u64, bk: u64, row: u64| pc << 22 | sid << 20 | bk << 16 | row << 1 | 1;
    d.write(op::HARD_REPAIR, hard(1, 1, 7, 0x10), 25);
    let r1 = d.read(op::HS_REP_CAP, 256);
    assert_eq!(val(&r1, 64 + 32 + 14, 2), 0b01, "one resource left");
    d.write(op::HARD_REPAIR, hard(1, 1, 7, 0x11), 25);
    assert_eq!(val(&d.read(op::HS_REP_CAP, 256), 64 + 32 + 14, 2), 0b00, "no resource left");
    // START = 0 does nothing
    d.write(op::HARD_REPAIR, hard(0, 0, 0, 1) & !1, 25);
    assert_eq!(val(&d.read(op::HS_REP_CAP, 256), 0, 2), 0b11);
}

#[test]
fn self_rep_registers() {
    let mut d = d8();
    assert_eq!(val(&d.read(op::SELF_REP, 9), 0, 2), 0, "not running (default)");
    assert_eq!(val(&d.read(op::SELF_REP_RESULTS, 8), 0, 8), 0);
    // REP_TYPE = 11b (self-test and auto-repair) on SID1, rate 0.5 x tREFI
    d.write(op::SELF_REP, 0b11 << 2 | 1 << 4 | 1 << 6, 9);
    let r = d.read(op::SELF_REP, 9);
    assert_eq!(val(&r, 0, 2), 1, "self-test in progress");
    assert_eq!(val(&r, 2, 2), 0b11);
    assert_eq!(val(&r, 4, 2), 1, "SID_SELECT");
    assert_eq!(val(&r, 6, 2), 1, "SELFR_REP_RATE");
    // cancel while the self-test runs: SR_PROGRESS back to 00b
    d.write(op::SELF_REP, 0, 9);
    assert_eq!(val(&d.read(op::SELF_REP, 9), 0, 2), 0);
    // a run left to finish (the model's self-test takes 10 us + 10 us of auto repair): Complete, results 00b (no fails)
    d.write(op::SELF_REP, 0b11 << 2, 9);
    for _ in 0..600 {
        d.cyc(false, false, false, false, false);
    }
    assert_eq!(val(&d.read(op::SELF_REP, 9), 0, 2), 3, "complete");
    assert_eq!(val(&d.read(op::SELF_REP_RESULTS, 8), 0, 8), 0);
}

#[test]
fn mbist_register() {
    let mut d = d8();
    assert_eq!(val(&d.read(op::MBIST, 32), 0, 32), 0);
    // START (bit 0) with scratch bits: DONE (bit 1) afterwards, no FAIL, the scratch bits kept; START reads back 0 (W)
    d.write(op::MBIST, 1 | 0xabcd << 3, 32);
    let r = d.read(op::MBIST, 32);
    assert_eq!(val(&r, 0, 3), 0b010);
    assert_eq!(val(&r, 3, 16), 0xabcd);
}

#[test]
fn channel_id_drives_high_and_bscan_modes() {
    let mut d = d8();
    d.p.ch.set_temperature_c(25);
    // EXTEST_RX captures the micro bump levels in Table 122 order: DQ0 is bit 1, DQ9 bit 14 DBI0 bit 11
    d.p.at(d.t, |p| p.dq = Bits::known(1 << 9 | 1));
    let r = d.read(op::EXTEST_RX, 120);
    assert!(r[1], "DQ0 (bit 1)");
    // the idle levels of the other pins: CK_c (bit 66) and WDQS0_c / WDQS1_c (bits 18 / 90) are high, everything else low
    let set: Vec<usize> = (0..120).filter(|&i| r[i]).collect();
    assert_eq!(set, vec![1, 14, 18, 66, 90]);
    // EXTEST_RX: every functional pin High-Z
    let o = d.p.at(d.t + 1, |_| {});
    assert!(!o.ctl_drv && o.dq_oe == 0);
    // EXTEST_TX: the shift stage drives the outputs straight away (no update stage); DQ0 = bit 1 and DBI0 = bit 11
    d.wir(ALL | op::EXTEST_TX as u16);
    let mut w = vec![false; 120];
    w[1] = true;
    w[11] = true;
    d.wdr_bits(&w, false, false);
    let o = d.p.at(d.t + 1, |_| {});
    assert!(o.ctl_drv);
    assert_eq!(o.dq.val & 0xffff_ffff, 1);
    assert_eq!(o.dq_oe, u64::MAX);
    assert_eq!(o.dbi.val & 1, 1);
    // CHANNEL_ID: ENABLE = 1 drives every TX IO high; another instruction returns them to the default state
    d.write(op::BYPASS, 0, 1);
    d.write(op::CHANNEL_ID, 1, 1);
    let o = d.p.at(d.t + 1, |_| {});
    assert_eq!(o.dq.val, u64::MAX);
    assert_eq!(o.dq_oe, u64::MAX);
    d.write(op::BYPASS, 0, 1);
    let o = d.p.at(d.t + 1, |_| {});
    assert_eq!(o.dq_oe, 0);
}

#[test]
fn channel_disable_sequence() {
    // allowed before the CK clock starts and with only BYPASS / DEVICE_ID loaded before
    let mut d = d8();
    d.read(op::DEVICE_ID, 182);
    d.write(op::CHANNEL_DISABLE, 1, 1);
    assert!(d.p.ch.is_disabled());
    assert!(d.p.rules.is_empty(), "{:?}", d.p.rules);
    // the WSO of a disabled channel drives low
    let r = d.read(op::DEVICE_ID, 182);
    assert!(r.iter().all(|&b| !b));
    // RESET_n and WRST_n LOW enable it again (the reset releases the channel)
    d.p.at(d.t, |p| {
        p.reset_n = Bits::known(0);
        p.wrst_n = Bits::known(0);
    });
    assert!(!d.p.ch.is_disabled());
    // another instruction loaded before: reported
    let mut d = d8();
    d.read(op::TEMPERATURE, 9);
    d.write(op::CHANNEL_DISABLE, 1, 1);
    assert_eq!(d.p.rules, vec![Rule::wsp_protocol]);
}

/// DEVICE_ID (Table 132): every field against a layout written field by field from the MSB (independent of the positions the model uses).
fn cat(fields: &[(u32, u128)]) -> Vec<bool> {
    let mut msb_first = Vec::new();
    for (w, v) in fields {
        for i in (0..*w).rev() {
            msb_first.push(v >> i & 1 == 1);
        }
    }
    msb_first.reverse();
    msb_first
}

fn read_bits(d: &mut D, len: usize) -> Vec<bool> {
    let mut v = vec![d.cyc(false, true, false, false, false)];
    for _ in 1..len {
        v.push(d.cyc(false, false, true, false, false));
    }
    v
}

#[test]
fn device_id_follows_table_132() {
    let id = hbm4::DeviceId {
        rfm: true,
        arfm: false,
        raaimt: 3,
        raammt: 2,
        raadec: 1,
        level: [(1, 3, 0), (5, 1, 1), (6, 0, 1)],
        drfm_brc: 1,
        sre_ecs_flag: false,
        prog_rdqs_pst: true,
        rxoffc: false,
        read_dca: true,
        per_pc_vrefd: false,
        extended_mr: true,
        low_temp: true,
        opt_features: 0b101,
        shared_rep_res: true,
        ppr_rsvd: false,
        ppr_ra: 0x2a55,
        year: 6,
        week: 0x1f,
        serial: 0x0123_4567_89ab_cdef,
        manufacturer: 0x6,
        part: 0x3c,
        channels: 0xdead_beef,
    };
    let o = hbm4::Options { fast_init: Some((1_000_000, 1_000_000)), dev_id: id, ..hbm4::Options::default() };
    // 32 Gb dies, 12-high: density 0101b
    let mut d = D::from(P::with(Config::with_options(Stack::G32H12, 6400, 624_000, hbm4::Variant::Hbm4, o).unwrap()));
    d.wir(ALL | op::DEVICE_ID as u16);
    let got = read_bits(&mut d, 182);
    let want = cat(&[
        (1, 1),                        // [181] PROG_RDQS_PST
        (1, 0),                        // [180] SRE_ECS_FLAG
        (1, 1),                        // [179] EXTENDED_MR
        (1, 1),                        // [178] READ_DCA
        (1, 0),                        // [177] RXoffC
        (1, 1),                        // [176] LOW_TEMP
        (3, 0b101),                    // [175:173] OPT_FEATURES
        (1, 0),                        // [172] PER_PC_VREFD
        (1, 1),                        // [171] SHARED_REP_RES
        (1, 0),                        // [170] PPR_RSVD
        (14, 0x2a55),                  // [169:156] PPR_RA
        (1, 1), (2, 0), (3, 6),        // [155:150] level C: RAADEC, RAAMMT, RAAIMT
        (1, 1), (2, 1), (3, 5),        // [149:144] level B
        (1, 0), (2, 3), (3, 1),        // [143:138] level A
        (1, 1), (2, 2), (3, 3),        // [137:132] default
        (2, 1),                        // [131:130] DRFM_BRC
        (1, 0),                        // [129] ARFM
        (1, 1),                        // [128] RFM
        (8, 6),                        // [127:120] year
        (8, 0x1f),                     // [119:112] week
        (64, 0x0123_4567_89ab_cdef),   // [111:48] serial
        (4, 6),                        // [47:44] manufacturer
        (4, 0b0101),                   // [43:40] density: 32 Gb 12-high
        (32, 0xdead_beef),             // [39:8] channel available
        (8, 0x3c),                     // [7:0] part
    ]);
    assert_eq!(got, want);
}

#[test]
fn device_id_density_codes() {
    for (st, code) in [(Stack::G24H4, 0u128), (Stack::G24H8, 2), (Stack::G24H12, 4), (Stack::G24H16, 6), (Stack::G32H4, 1), (Stack::G32H8, 3), (Stack::G32H12, 5), (Stack::G32H16, 7)] {
        let o = hbm4::Options { fast_init: Some((1_000_000, 1_000_000)), ..hbm4::Options::default() };
        let mut d = D::from(P::with(Config::with_options(st, 6400, 624_000, hbm4::Variant::Hbm4, o).unwrap()));
        d.wir(ALL | op::DEVICE_ID as u16);
        let got = read_bits(&mut d, 182);
        assert_eq!(got[40..44].iter().enumerate().fold(0u128, |a, (i, x)| a | (*x as u128) << i), code, "{st:?}");
    }
}
