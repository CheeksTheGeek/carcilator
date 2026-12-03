// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RCD scenario library: for every rule a violating script (`I*`: host stimulus the spec forbids; `O*`: a normal script run against
//! the device defect that breaks the rule) and, for the timed `I*` rules, the at-limit twin that must stay clean. Used by the unit tests
//! (`tests/rcd_rules.rs`) and replayed by the Carcilator host (`crates/ddr5mod-carc`).

use super::cw::{self, cmd};
use super::generation::{self, Gen};
use super::host::{Host, PinEv};
use super::model::{RcdCfg, RcdFault};
use super::rules::RcdRule;
use ddr5::Bits;
use ddr5::command::{BankAddr, enc_act, enc_nop, enc_pde, enc_rd, enc_sre};

/// (generation, tck ps) at the top speed band of each generation.
pub const TOP: [(Gen, i64); 6] = [(Gen::R01, 416), (Gen::R02, 357), (Gen::R03, 312), (Gen::R04, 277), (Gen::R05, 250), (Gen::R06, 217)];

/// One scenario: what the host does, the configuration (device defect) and what must be found.
pub struct Case {
    pub name: String,
    pub host: Host,
    pub cfg: RcdCfg,
    /// the only rule that may be reported (None: a clean twin)
    pub expect: Option<RcdRule>,
}

/// Power-up, sideband frequency / mode writes, tSTAB02, forwarding on, QRST / QCS released.
pub fn setup(tck: i64, ddr: bool) -> Host {
    let mut h = Host::new(tck);
    h.reset_release(40);
    h.sb_write(0, cw::RW05, 0x04);
    h.sb_write(0, cw::RW00, u8::from(ddr));
    h.wait_ps(25_000_000 + 8 * tck);
    h.ddr = ddr;
    h.write_cw_sp(0, cw::RW01, 0x02, 0);
    for op in [cmd::A_DRAM_RESET_CLR, cmd::A_QCS_HIGH, cmd::B_DRAM_RESET_CLR, cmd::B_QCS_HIGH] {
        h.write_cw_sp(0, cw::RW04, op, 0);
    }
    h
}

/// ACT / RD on rank 0 of channel A, ACT on rank 1 of channel B, with asymmetric data in both halves.
pub fn traffic(h: &mut Host) {
    let b = BankAddr { bg: 1, ba: 2 };
    let (a1, a2) = enc_act(b, 0x1234);
    h.command(0, 1, &[a1, a2], &[]);
    h.idle(40);
    let (r1, r2) = enc_rd(b, 0x40, false, false);
    h.command(0, 1, &[r1, r2], &[]);
    h.idle(40);
    let (a1, a2) = enc_act(BankAddr { bg: 3, ba: 1 }, 0x2aaa);
    h.command(1, 2, &[a1, a2], &[]);
    h.idle(20);
}

fn parity_on(h: &mut Host, extra: u8) {
    h.write_cw_sp(0, cw::RW01, 0x03 | extra, 0);
}

fn clear_parity(h: &mut Host) {
    h.write_cw_sp(0, cw::RW04, cmd::A_CLR_PARITY, 0);
    h.idle(20);
}

/// Cycles a control-word write occupies on the DCA bus.
fn span(h: &Host) -> i64 {
    if h.ddr { 2 } else { 4 }
}

/// The nCK limit of a class at this clock / mode.
fn limit(h: &Host, c: cw::Class) -> i64 {
    let t = generation::cw_times(generation::band_of(h.tck).unwrap_or(6), !h.ddr);
    match c {
        cw::Class::Mrd => t.tmrd,
        cw::Class::MrdL => t.tmrd_l,
        cw::Class::MrdL2 => t.tmrd_l2,
        cw::Class::Mrc => t.tmrc,
    }
}

/// A CW write of `rw`, then a NOP command `d` cycles after its start.
fn cw_then_cmd(tck: i64, ddr: bool, rw: u8, op: u8, d: i64) -> Host {
    let mut h = setup(tck, ddr);
    h.idle(100);
    let n = span(&h);
    h.write_cw(0, rw, op);
    h.idle(d - n);
    h.nop(0, 1);
    h.idle(100);
    h
}

fn case(name: &str, host: Host, cfg: RcdCfg, expect: Option<RcdRule>) -> Case {
    Case { name: name.to_string(), host, cfg, expect }
}

/// The scenario of `rule`. `kind`: `"neg"` (the violating script), `"limit"` (the at-limit twin) for `I*`; `"fault"` for `O*` (the device
/// defect that breaks exactly that rule) and `"clean"` (the same script without the defect). `rev` / `tck` pick the generation and clock.
pub fn build(rule: RcdRule, kind: &str, rev: Gen, tck: i64, ddr: bool) -> Option<Case> {
    let cfg = RcdCfg::new(rev, tck);
    let neg = kind == "neg";
    let id = rule.id();
    let nm = format!("{id}_{kind}_{}_{}", rev.name(), if ddr { "ddr" } else { "sdr" });
    let mk = |h: Host, fault: Option<RcdFault>, exp: Option<RcdRule>| {
        let mut c = cfg;
        c.fault = fault;
        case(&nm, h, c, exp)
    };
    let lim_of = |rw: u8, op: u8, cl: cw::Class| -> Case {
        let probe = Host::new(tck);
        let mut p = probe;
        p.ddr = ddr;
        let l = limit(&p, cl);
        let d = if neg { l - 1 } else { l };
        mk(cw_then_cmd(tck, ddr, rw, op, d), None, if neg { Some(rule) } else { None })
    };
    let is_o = id.starts_with("RCD-O");
    if is_o && kind != "fault" && kind != "clean" {
        return None;
    }
    if !is_o && kind != "neg" && kind != "limit" {
        return None;
    }
    let fault = if kind == "fault" { RcdFault::ALL.iter().find(|f| f.2 == rule).map(|f| f.0) } else { None };
    let expect = if kind == "fault" { Some(rule) } else { None };
    let c = match rule {
        RcdRule::I1 => lim_of(0x08, 0x00, cw::Class::Mrd),
        RcdRule::I2 => lim_of(0x0A, 0x00, cw::Class::MrdL),
        RcdRule::I3 => lim_of(0x09, 0x00, cw::Class::MrdL2),
        RcdRule::I4 => lim_of(cw::RW04, cmd::NOP, cw::Class::Mrc),
        RcdRule::I5 => {
            let mut h = setup(tck, ddr);
            h.idle(50);
            h.write_cw_sp(0, cw::RW01, if neg { 0x02 | 0x04 } else { 0x02 }, 0x02);
            h.idle(50);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I6 => {
            let mut h = setup(tck, ddr);
            h.idle(50);
            if neg {
                h.write_cw_sp(0, cw::RW20, 0x00, 0);
            } else {
                h.write_cw_sp(0, 0x08, 0x00, 0);
            }
            h.idle(50);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I7 => {
            let mut h = setup(tck, ddr);
            h.idle(50);
            h.write_cw_sp(if neg { 1 } else { 0 }, cw::RW02, 0x00, 0);
            h.idle(50);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I8 => {
            // in-band RW05 change, then the next DCS_n assertion before / at the end of tSTAB02
            let mut h = setup(tck, ddr);
            h.idle(100);
            let s = h.cyc;
            h.write_cw(0, cw::RW05, 0x05);
            // the write completes at the falling edge of cycle s+1 (DDR) / the rising edge of cycle s+3 (SDR)
            let done = if ddr { h.rise_of(s + 1) + tck / 2 } else { h.rise_of(s + 3) };
            let until = done + 25_000_000;
            // first cycle whose rising edge is at or after `until`
            let mut k0 = s + 1;
            while h.rise_of(k0) < until {
                k0 += (until - h.rise_of(k0)) / tck;
                if h.rise_of(k0) < until {
                    k0 += 1;
                }
            }
            // when a rising edge sits exactly on `until`, the neg twin moves that edge 1 ps early; otherwise the cycle before it is used
            let exact = h.rise_of(k0) == until;
            let k = if neg && !exact { k0 - 1 } else { k0 };
            h.idle(k - h.cyc);
            if neg && exact {
                h.next_rise -= 1;
            }
            h.nop(0, 1);
            h.idle(50);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I9 => {
            let over = TOP.iter().find(|t| t.0 == rev).map(|t| t.1).unwrap_or(416);
            // one band faster than the generation's last band (neg) / the last band itself
            let (tk, g) = if neg { (generation::BAND_FMAX_MHZ[rev.max_band()], rev) } else { (0, rev) };
            let _ = g;
            let tck2 = if neg { 1_000_000 / (tk + 40) } else { over };
            let mut c = cfg;
            c.tck_ps = tck2;
            let mut h = setup(tck2, ddr);
            h.idle(50);
            traffic(&mut h);
            case(&nm, h, c, neg.then_some(rule))
        }
        RcdRule::I10 => {
            let mut h = setup(tck, ddr);
            h.idle(50);
            if neg {
                h.cycle_x(0, 1);
                h.idle(2);
            } else {
                h.nop(0, 1);
            }
            h.idle(50);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I11 => {
            // parity error with pulsed ALERT_n, then DCS_n 7 / 8 nCK before the rising edge of ALERT_n
            let mut h = setup(tck, ddr);
            parity_on(&mut h, 0x40);
            h.idle(20);
            let c0 = h.cyc;
            h.frame(0, 1, enc_nop(), 1);
            let (mn, _) = generation::alert_pulse_nck(2_000_000 / tck);
            let first = if ddr { c0 } else { c0 + 1 };
            let rise = first + 3 + mn;
            let k = if neg { rise - 7 } else { rise - 8 };
            h.idle(k - h.cyc);
            h.nop(0, 1);
            h.idle(2 * mn);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I12 => {
            let mut h = setup(tck, ddr);
            h.idle(50);
            let c0 = h.cyc;
            h.frame(0, 1, enc_pde(false), 0);
            let need = 16.max((10_000 + tck - 1) / tck);
            let k = c0 + if neg { need - 1 } else { need };
            h.idle(k - h.cyc);
            h.nop(0, 1);
            h.idle(30);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I13 => {
            let mut h = setup(tck, ddr);
            h.idle(50);
            h.frame(0, 3, enc_sre(), 0);
            h.idle(1);
            let cssr = (24 * tck).max(15_000);
            // the DCS_n pins of both ranks go low and high again at exact picoseconds: `cssr` (limit) or `cssr - 1` (neg) wide
            let width = if neg { cssr - 1 } else { cssr };
            let low_at = h.next_rise - tck / 4;
            h.push(low_at, PinEv::Cs { c: 0, low: 3 });
            h.push(low_at + width, PinEv::Cs { c: 0, low: 0 });
            while h.next_rise < low_at + width + 2 * tck {
                h.clock_only();
            }
            h.idle(4);
            h.nop(0, 3);
            h.idle(30);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I14 => {
            // clock-stop self refresh with the clock stopped earlier (neg) / exactly tCKoff after DCS_n went low
            let mut h = setup(tck, ddr);
            h.idle(50);
            h.frame(0, 3, enc_sre(), 0);
            h.idle(1);
            let off = (24 * tck).max(15_000);
            // the clock runs 40 more cycles; DCS_n of both sub-channels goes low `off` (limit) / `off - 1` (neg) ps before the last edge
            let s0 = h.cyc;
            let n = off / tck + 10;
            for _ in 0..n {
                h.clock_only();
            }
            let last_fall = h.rise_of(s0 + n - 1) + tck / 2;
            let low_at = last_fall - if neg { off - 1 } else { off };
            h.push(low_at, PinEv::Cs { c: 0, low: 3 });
            h.push(low_at, PinEv::Cs { c: 1, low: 3 });
            h.next_rise += 20 * tck; // the gap
            for _ in 0..6 {
                h.clock_only();
            }
            let hi = h.next_rise;
            h.push(hi - tck / 4, PinEv::Cs { c: 0, low: 0 });
            h.push(hi - tck / 4, PinEv::Cs { c: 1, low: 0 });
            h.idle(6);
            h.nop(0, 3);
            h.idle(30);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I15 => {
            let mut h = setup(tck, ddr);
            h.idle(50);
            if neg {
                parity_on(&mut h, 0); // parity checking enabled
            }
            h.write_cw_sp(0, cw::RW00, if ddr { 0x05 } else { 0x04 }, if ddr { 1 } else { 0 });
            h.idle(30);
            h.sb_write(0, cw::RW00, u8::from(ddr));
            h.idle(30);
            mk(h, None, neg.then_some(rule))
        }
        RcdRule::I16 | RcdRule::I17 => {
            let mut h = Host::new(tck);
            h.reset_release(0);
            // reset_release already scheduled all four DCS_n rising at one instant; rebuild with the skew under test
            let mut s = Host::new(tck);
            s.push(0, PinEv::Drst(false));
            for c in 0..2 {
                s.push(0, PinEv::Cs { c, low: 3 });
                s.push(0, PinEv::Dca { c, v: Bits::known(0x7f) });
                s.push(0, PinEv::Dpar { c, v: Bits::known(1) });
            }
            s.push(0, PinEv::Clk(false));
            let rel = s.next_rise - tck;
            s.push(rel, PinEv::Drst(true));
            let t0 = s.next_rise + tck / 4;
            let (a0, a1, b0, b1);
            if rule == RcdRule::I16 {
                let sk = if neg { 501 } else { 500 };
                (a0, a1, b0, b1) = (t0, t0 + sk, t0, t0 + sk);
            } else {
                let sk = if neg { 200_001 } else { 200_000 };
                (a0, a1, b0, b1) = (t0, t0, t0 + sk, t0 + sk);
            }
            // DCS0_n / DCS1_n of each sub-channel rise separately
            s.push(a0, PinEv::Cs { c: 0, low: 2 });
            s.push(a1, PinEv::Cs { c: 0, low: 0 });
            s.push(b0, PinEv::Cs { c: 1, low: 2 });
            s.push(b1, PinEv::Cs { c: 1, low: 0 });
            for _ in 0..(400_000 / tck + 40) {
                s.clock_only();
            }
            s.idle(10);
            let e = neg.then_some(rule);
            mk(s, None, e)
        }
        RcdRule::I18 => {
            let mut h = setup(tck, ddr);
            h.idle(50);
            parity_on(&mut h, 0);
            h.write_cw_sp(0, cw::RW01, 0x02, 0x03);
            h.write_cw_sp(0, cw::RW00, if ddr { 0x05 } else { 0x04 }, if ddr { 1 } else { 0 });
            h.idle(30);
            if neg {
                h.dram_mrw(0, 2, 0x3f, 0xAA);
            } else {
                h.dram_mrw(0, 2, 0x10, 0xAA);
            }
            h.idle(30);
            h.sb_write(0, cw::RW00, u8::from(ddr));
            h.idle(30);
            mk(h, None, neg.then_some(rule))
        }
        // ---------------------------------------------------------------- output rules
        RcdRule::O1 | RcdRule::O3 | RcdRule::O4 | RcdRule::O5 | RcdRule::O11 => {
            let mut h = setup(tck, ddr);
            h.idle(30);
            traffic(&mut h);
            mk(h, fault, expect)
        }
        RcdRule::O2 => {
            let mut h = setup(tck, false);
            h.idle(30);
            traffic(&mut h);
            mk(h, fault, expect)
        }
        RcdRule::O6 | RcdRule::O8 | RcdRule::O21 | RcdRule::O20 => {
            let mut h = setup(tck, ddr);
            parity_on(&mut h, 0);
            h.idle(30);
            h.frame(0, 1, enc_nop(), 1);
            h.idle(40);
            if rule == RcdRule::O21 {
                traffic(&mut h);
            }
            if rule == RcdRule::O20 {
                h.write_cw_sp(0, cw::RW5E, 0x21, 0);
                h.dram_mrw(0, 1, 0x3f, 0x55);
                h.idle(20);
            }
            clear_parity(&mut h);
            h.idle(10);
            mk(h, fault, expect)
        }
        RcdRule::O7 => {
            let mut h = setup(tck, ddr);
            parity_on(&mut h, 0);
            h.idle(30);
            let (a1, a2) = enc_act(BankAddr { bg: 2, ba: 1 }, 0x0ABC);
            h.command(0, 1, &[a1, a2], &[0, 1]);
            h.idle(40);
            clear_parity(&mut h);
            h.idle(10);
            mk(h, fault, expect)
        }
        RcdRule::O9 => {
            let mut h = setup(tck, ddr);
            parity_on(&mut h, 0x40);
            h.idle(30);
            h.frame(0, 1, enc_nop(), 1);
            let (_, mx) = generation::alert_pulse_nck(2_000_000 / tck);
            h.idle(mx + 40);
            clear_parity(&mut h);
            h.idle(10);
            mk(h, fault, expect)
        }
        RcdRule::O10 => {
            let mut h = setup(tck, ddr);
            h.write_cw_sp(0, cw::RW11, 2, 0);
            h.idle(30);
            traffic(&mut h);
            mk(h, fault, expect)
        }
        RcdRule::O12 => {
            let mut h = setup(tck, ddr);
            h.idle(30);
            h.write_cw_sp(0, 0x08, 0x00, 0);
            h.idle(30);
            mk(h, fault, expect)
        }
        RcdRule::O13 => {
            let mut h = setup(tck, ddr);
            h.idle(30);
            h.write_cw_sp(0, cw::RW5E, 0x00, 0);
            h.dram_mrw(0, 1, 0x3f, 0xAA);
            h.idle(30);
            mk(h, fault, expect)
        }
        RcdRule::O14 => {
            let mut h = Host::new(tck);
            h.reset_release(60);
            h.sb_write(0, cw::RW05, 0x04);
            h.idle(60);
            mk(h, fault, expect)
        }
        RcdRule::O15 => {
            let mut h = setup(tck, ddr);
            h.idle(30);
            h.write_cw_sp(0, cw::RW00, if ddr { 0x05 } else { 0x04 }, if ddr { 1 } else { 0 });
            h.idle(30);
            let b = BankAddr { bg: 1, ba: 2 };
            let (a1, a2) = enc_act(b, 0x1234);
            h.command(0, 3, &[a1, a2], &[]);
            h.idle(10);
            h.sb_write(0, cw::RW00, u8::from(ddr));
            h.idle(30);
            mk(h, fault, expect)
        }
        RcdRule::O16 => {
            let mut h = setup(tck, ddr);
            h.idle(30);
            h.sb_write(0, cw::RW02, 0x02);
            h.idle(2);
            // DCS_n samples: groups 0101 (-> 0), 1111, 0100, 0101
            for s in [0, 1, 0, 1, 1, 1, 1, 1, 0, 1, 0, 0, 0, 1, 0, 1, 0, 1, 1, 1] {
                h.cycle(0, if s == 0 { 1 } else { 0 }, [None, None]);
            }
            h.sb_write(0, cw::RW02, 0x00);
            h.idle(20);
            mk(h, fault, expect)
        }
        RcdRule::O17 => {
            let mut h = setup(tck, ddr);
            h.idle(30);
            h.sb_write(0, cw::RW02, 0x11);
            h.idle(2);
            for (d, p) in [(0x55u8, 0u8), (0x2a, 1), (0x7f, 1), (0x01, 1), (0x40, 0), (0x33, 0)] {
                h.cycle(0, 1, [Some((d, p)), Some((d ^ 0x0f, p ^ 1))]);
                h.idle(4);
            }
            h.sb_write(0, cw::RW02, 0x00);
            h.idle(20);
            mk(h, fault, expect)
        }
        RcdRule::O18 => {
            let mut h = setup(tck, ddr);
            h.idle(30);
            h.sb_write(0, cw::RW03, 0x01);
            h.idle(24);
            h.sb_write(0, cw::RW03, 0x00);
            h.idle(20);
            mk(h, fault, expect)
        }
        RcdRule::O19 => {
            let mut h = setup(tck, ddr);
            h.idle(30);
            h.frame(0, 3, enc_sre(), 0);
            h.idle(1);
            let n = ((24 * tck).max(15_000) + tck - 1) / tck + 4;
            for _ in 0..n {
                h.cycle(0, 3, [None, None]);
            }
            h.idle(6);
            h.nop(0, 3);
            h.idle(30);
            mk(h, fault, expect)
        }
    };
    Some(c)
}

/// The rules that have a clean at-limit twin (`I*`) or a clean twin of the faulted script (`O*`).
pub fn kinds(rule: RcdRule) -> [&'static str; 2] {
    if rule.id().starts_with("RCD-O") { ["fault", "clean"] } else { ["neg", "limit"] }
}

/// The spec value of tPDM: min, max (ps).
pub fn tpdm(rev: Gen) -> (i64, i64) {
    rev.tpdm_ps()
}
