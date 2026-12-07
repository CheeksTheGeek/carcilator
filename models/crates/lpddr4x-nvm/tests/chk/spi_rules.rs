// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the SPI port: the Table 133 timing (placed pin by pin at picosecond positions) and the protocol rules of §10.3.
use crate::*;
use lpddr4x_nvm::nvm::REG_ICR;
use lpddr4x_nvm::spi::*;
use crate::common::spi::SPI_PERIOD;

/// A mode-0 SPI transaction with every edge placed explicitly.
#[derive(Clone)]
struct Plan {
    /// Bits on SPI_DQ0 (command, address, data).
    bits: Vec<Bits>,
    /// (high, low) of every clock pulse.
    pulses: Vec<(u64, u64)>,
    /// CS# low to the first rise (tCSLCKH).
    cs_to_ck: u64,
    /// Last fall to CS# rise (tCKLCSH).
    ck_to_cs: u64,
    /// Time the DQ change that precedes rise `k` happens, as an offset after the previous rise (default `hold`).
    hold: u64,
    /// One bit with its own change time: (index of the rise it precedes, ps before that rise).
    late: Option<(usize, u64)>,
    /// Gap from the previous CS# rise to this CS# fall (tCSHI).
    gap: u64,
    /// CK high when CS# falls.
    ck_high_at_cs_fall: bool,
}

fn bits_of(v: u64, n: u32) -> Vec<Bits> {
    (0..n).rev().map(|i| Bits::new(((v >> i) & 1) as u32, 0xE)).collect()
}

fn plan(op: u8) -> Plan {
    let bits = bits_of(op as u64, 8);
    let pulses = vec![(10_000, 10_000); bits.len()];
    Plan { bits, pulses, cs_to_ck: 20_000, ck_to_cs: 20_000, hold: 5_000, late: None, gap: 250_000, ck_high_at_cs_fall: false }
}

#[derive(Clone, Copy)]
enum Sig {
    Cs(bool),
    Ck(bool),
    Dq(Bits),
}

/// Play a transaction; the events are applied in time order, one evaluation each.
fn play(b: &mut Bench, p: &Plan) {
    let t0 = b.t.max(b.spi_t_last_cs_rise + p.gap);
    let mut ev: Vec<(u64, Sig)> = Vec::new();
    let cs_fall = t0;
    ev.push((cs_fall, Sig::Cs(true)));
    let mut r = cs_fall + p.cs_to_ck;
    let mut last_rise = r;
    let mut last_fall = r;
    for (i, (h, l)) in p.pulses.iter().enumerate() {
        // the data bit that this rise samples is on the line before it
        if i < p.bits.len() {
            let chg = match p.late {
                Some((k, before)) if k == i => r - before,
                _ => {
                    if i == 0 {
                        cs_fall + 1_000
                    } else {
                        last_rise + p.hold
                    }
                }
            };
            ev.push((chg, Sig::Dq(p.bits[i])));
        }
        ev.push((r, Sig::Ck(true)));
        ev.push((r + h, Sig::Ck(false)));
        last_rise = r;
        last_fall = r + h;
        r += h + l;
    }
    let cs_rise = last_fall + p.ck_to_cs;
    ev.push((cs_rise, Sig::Cs(false)));
    if p.ck_high_at_cs_fall {
        ev.push((cs_fall + 4_000, Sig::Ck(false)));
    }
    ev.sort_by_key(|x| x.0);
    if p.ck_high_at_cs_fall {
        b.advance_to(b.t);
        b.t = cs_fall.saturating_sub(5_000).max(b.t);
        b.p.spi_ck = Bits::known(1);
        b.ev();
    }
    for (t, s) in ev {
        b.t = t.max(b.t);
        match s {
            Sig::Cs(low) => b.p.spi_cs_n = Bits::known(!low as u32),
            Sig::Ck(h) => b.p.spi_ck = Bits::known(h as u32),
            Sig::Dq(d) => b.p.spi_dq = d,
        }
        b.ev();
    }
    b.p.spi_dq = Bits::new(0, 0xF);
    b.ev();
    b.spi_t_last_cs_rise = cs_rise;
    let _ = last_rise;
}

fn fresh(e: &E) -> Bench {
    e.bench()
}

fn spi_ck(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    let period = if ok { 10_000 } else { 9_999 };
    p.pulses = vec![(period / 2, period - period / 2); 8];
    p.hold = period / 2;
    play(&mut b, &p);
    b
}

/// High / low pulse shapes: pulse 0 and 1 are chosen, the rest are 10 ns / 10 ns.
fn duty(e: &E, ok: bool, kind: u8) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    // (H0, L0, H1) at the limit and one ps beyond it; kind: 0 CKH min, 1 CKH max, 2 CKL min, 3 CKL max
    let ((h0, l0), h1) = match (kind, ok) {
        (0, true) => ((9_000, 11_000), 10_000),
        (0, false) => ((8_999, 11_000), 10_000),
        (1, true) => ((11_000, 9_000), 10_000),
        (1, false) => ((11_001, 9_000), 10_000),
        (2, true) => ((9_900, 8_100), 9_900),
        (2, false) => ((9_900, 8_100), 9_901),
        (3, true) => ((10_000, 11_000), 9_000),
        (_, _) => ((10_000, 11_001), 9_000),
    };
    p.pulses[0] = (h0, l0);
    p.pulses[1] = (h1, 10_000);
    play(&mut b, &p);
    b
}

fn ckh_min(e: &E, ok: bool) -> Bench {
    duty(e, ok, 0)
}
fn ckh_max(e: &E, ok: bool) -> Bench {
    duty(e, ok, 1)
}
fn ckl_min(e: &E, ok: bool) -> Bench {
    duty(e, ok, 2)
}
fn ckl_max(e: &E, ok: bool) -> Bench {
    duty(e, ok, 3)
}

fn cslckh(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    p.cs_to_ck = if ok { 8_000 } else { 7_999 };
    play(&mut b, &p);
    b
}

fn cklcsh(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    p.ck_to_cs = if ok { 8_000 } else { 7_999 };
    play(&mut b, &p);
    b
}

fn cshckh(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    play(&mut b, &plan(OP_WREN));
    let c = b.spi_t_last_cs_rise;
    b.t = c + if ok { 8_000 } else { 7_999 };
    b.p.spi_ck = Bits::known(1);
    b.ev();
    b.t += 10_000;
    b.p.spi_ck = Bits::known(0);
    b.ev();
    b
}

fn cklcsl_pulse(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    play(&mut b, &plan(OP_WREN));
    let c = b.spi_t_last_cs_rise;
    b.t = c + 120_000;
    b.p.spi_ck = Bits::known(1);
    b.ev();
    b.t += 10_000;
    let f = b.t;
    b.p.spi_ck = Bits::known(0);
    b.ev();
    // the next transaction starts exactly 8 ns (or 1 ps less) after that fall
    b.t = f + if ok { 8_000 } else { 7_999 };
    b.spi_t_last_cs_rise = 0;
    let mut p = plan(OP_WREN);
    p.gap = 0;
    play(&mut b, &p);
    b
}

fn cklcsl_high(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    p.ck_high_at_cs_fall = !ok;
    play(&mut b, &p);
    b
}

fn cshi(e: &E, ok: bool, first: u8) -> Bench {
    let mut b = fresh(e);
    play(&mut b, &plan(first));
    let mut p = plan(first);
    // CS# fall exactly `gap` after the previous rise
    p.gap = if ok { 100_000 } else { 99_999 };
    b.t = b.spi_t_last_cs_rise;
    play(&mut b, &p);
    b
}

fn cshi_1(e: &E, ok: bool) -> Bench {
    cshi(e, ok, OP_RDID)
}

fn cshi_2(e: &E, ok: bool) -> Bench {
    cshi(e, ok, OP_WREN)
}

/// A bit that changes `before` ps ahead of the rise it precedes (tISU) or `after` ps after the rise before it (tIHD).
fn isu(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    p.late = Some((5, if ok { 2_000 } else { 1_999 }));
    play(&mut b, &p);
    b
}

fn ihd(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    // the change before rise 5 happens `hold` after rise 4
    let hold = if ok { 2_000 } else { 1_999 };
    p.late = Some((5, 20_000 - hold));
    play(&mut b, &p);
    b
}

fn x_spi(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    if !ok {
        p.bits[3] = Bits::x(4);
    }
    play(&mut b, &p);
    b
}

fn spi_opcode(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    play(&mut b, &plan(if ok { OP_WREN } else { 0xFF }));
    b
}

fn spi_len(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    let mut p = plan(OP_WREN);
    if !ok {
        p.bits.truncate(7);
        p.pulses.truncate(7);
    }
    play(&mut b, &p);
    b
}

fn spi_wel(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    if ok {
        b.spi_wren();
    }
    b.spi_raw(OP_PROG, Some((0, 4)), 0, &[0x11, 0x22], 0, false, SPI_PERIOD);
    b.spi_wait_idle();
    b
}

fn spi_busy(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    b.spi_wren();
    b.spi_raw(OP_PROG, Some((0, 4)), 0, &[0x11, 0x22], 0, false, SPI_PERIOD);
    if ok {
        b.spi_wait_idle();
    }
    b.spi_wren();
    b.spi_wait_idle();
    b
}

fn spi_prog(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    b.spi_wren();
    let page = b.cfg.nvm.page_bytes as usize;
    let data = vec![0xA5u8; if ok { page } else { page + 1 }];
    b.spi_raw(OP_PROG, Some((0, 4)), 0, &data, 0, false, SPI_PERIOD);
    b.spi_wait_idle();
    b
}

fn spi_reg(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    b.spi_wren();
    let reg = if ok { REG_ICR } else { REG_ICR + 0x100 };
    b.spi_raw(OP_WRREG, Some((reg as u64, 4)), 0, &[0x01], 0, false, SPI_PERIOD);
    b.spi_wait_idle();
    b
}

pub fn cases() -> Vec<Case> {
    let c = Case::new;
    vec![
        c(Rule::tSPI_CK, ANY, BIG, spi_ck),
        c(Rule::tSPI_CKH, ANY, BIG, ckh_min),
        c(Rule::tSPI_CKH, ANY, BIG, ckh_max),
        c(Rule::tSPI_CKL, ANY, BIG, ckl_min),
        c(Rule::tSPI_CKL, ANY, BIG, ckl_max),
        c(Rule::tCSLCKH, ANY, BIG, cslckh),
        c(Rule::tCKLCSH, ANY, BIG, cklcsh),
        c(Rule::tCSHCKH, ANY, BIG, cshckh),
        c(Rule::tCKLCSL, ANY, BIG, cklcsl_pulse),
        c(Rule::tCKLCSL, ANY, BIG, cklcsl_high),
        c(Rule::tCSHI_1, ANY, BIG, cshi_1),
        c(Rule::tCSHI_2, ANY, BIG, cshi_2),
        c(Rule::tISU, ANY, BIG, isu),
        c(Rule::tIHD, ANY, BIG, ihd),
        c(Rule::X_spi, ANY, BIG, x_spi),
        c(Rule::SPI_opcode, ANY, BIG, spi_opcode),
        c(Rule::SPI_len, ANY, BIG, spi_len),
        c(Rule::SPI_wel, ANY, BIG, spi_wel),
        c(Rule::SPI_busy, ANY, BIG, spi_busy),
        c(Rule::SPI_prog, ANY, BIG, spi_prog),
        c(Rule::SPI_reg, ANY, BIG, spi_reg),
    ]
}
