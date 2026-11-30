// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row and column command decode from the rising / falling samples of the R and C buses (JESD235D §6.3.1 Tables 30, 31; JESD235 Tables 26, 27)
//! and the command/address parity function (§6.4.1 Table 36). `docs/ref/hbm2/commands.toml` is the table this file implements.

use crate::config::{Config, Mode, Variant};
use crate::pins::Bits;

/// Bank / pseudo channel selected by a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Target {
    /// Pseudo channel (0 in legacy mode).
    pub pc: usize,
    /// Flat bank index (SID x 16 + BA for stacked configurations).
    pub bank: u32,
}

/// A decoded row command cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowCmd {
    Rnop,
    /// First cycle of ACT: target and RA14..RA11 (RA13, RA12, RA11 in bits 2..0 of `ra_hi`, RA14 bit 3; HBM1 RA15 bit 4).
    Act1 { t: Target, ra_hi: u32 },
    Pre { t: Target },
    /// PREALL (`pc` is the BA4 value; both PCs in legacy mode).
    Prea { pc: usize },
    Refsb { t: Target },
    Ref { pc: usize },
    /// RNOP encoding with CKE HIGH -> LOW.
    Pde,
    /// REF encoding with CKE HIGH -> LOW.
    Sre,
    /// RNOP encoding with CKE LOW -> HIGH (power-down or self refresh exit).
    Exit,
    /// A reserved encoding of R[2:0].
    Reserved(u8),
}

/// Row address of an ACT from the second cycle and the first-cycle high bits.
pub fn act_row(rise2: &Bits, fall2: &Bits, ra_hi: u32) -> u32 {
    let b = |x: &Bits, i: u32| x.val >> i & 1;
    let lo = b(fall2, 0) | b(fall2, 1) << 1 | b(fall2, 3) << 2 | b(fall2, 4) << 3 | b(fall2, 5) << 4
        | b(rise2, 0) << 5 | b(rise2, 1) << 6 | b(rise2, 2) << 7 | b(rise2, 3) << 8 | b(rise2, 4) << 9 | b(rise2, 5) << 10;
    lo as u32 | (ra_hi & 0x1f) << 11
}

fn bit(x: &Bits, i: u32) -> u32 {
    (x.val >> i & 1) as u32
}

/// Command/address parity: PAR (falling edge bit 2) must make the number of H over all bits of both edges even (Table 36); `n` is the width of
/// the bus (R: 7 or 6, C: 9 or 8). Returns Some(true) = parity OK.
pub fn parity_ok(rise: &Bits, fall: &Bits, n: u32) -> bool {
    let m = (1u128 << n) - 1;
    ((rise.val & m).count_ones() + (fall.val & m).count_ones()).is_multiple_of(2)
}

/// The parity bit that makes (rise, fall) even over `n` bits with the PAR position (fall bit 2) cleared first.
pub fn parity_bit(rise: &Bits, fall: &Bits, n: u32) -> bool {
    let m = (1u128 << n) - 1;
    ((rise.val & m).count_ones() + (fall.val & m & !4).count_ones()) % 2 == 1
}

fn target(cfg: &Config, ba: u32, sid: u32, pc: usize) -> Target {
    let banks = cfg.org.banks();
    let bank = if cfg.org.sid_bits > 0 { sid * 16 + (ba & 15) } else { ba & (banks - 1) };
    Target { pc: if cfg.mode == Mode::PseudoChannel { pc } else { 0 }, bank }
}

/// Decode one row command cycle. `cke_prev` / `cke_cur`: CKE at the previous and this rising edge. Unknown bits must have been rejected by the caller.
pub fn decode_row(cfg: &Config, rise: &Bits, fall: &Bits, cke_prev: bool, cke_cur: bool) -> RowCmd {
    let hbm1 = cfg.variant == Variant::Hbm1;
    let (r0, r1, r2) = (bit(rise, 0), bit(rise, 1), bit(rise, 2));
    let pc_bit = if hbm1 { 0 } else { bit(fall, 3) as usize };
    let ba3 = bit(fall, 5);
    let ba_rise = bit(rise, 3) | bit(rise, 4) << 1 | bit(rise, 5) << 2 | ba3 << 3;
    match (r0, r1, r2) {
        (1, 1, 1) => match (cke_prev, cke_cur) {
            (true, false) => RowCmd::Pde,
            (false, true) => RowCmd::Exit,
            _ => RowCmd::Rnop,
        },
        (0, 1, _) => {
            // ACT cycle 1: SID at R2 (8-high) / SID0 (12-high), SID1 at R6 of the rising edge (stack ids), RA14 at R6 of the rising edge
            let sid = if hbm1 { 0 } else if cfg.org.sid_bits == 1 { r2 } else if cfg.org.sid_bits == 2 { r2 | bit(fall, 6) << 1 } else { 0 };
            let ra_hi = if hbm1 {
                bit(fall, 0) | bit(fall, 1) << 1 | bit(fall, 3) << 2 | bit(fall, 4) << 3 | r2 << 4
            } else {
                // RA11 (fall R0), RA12 (fall R1), RA13 (fall R4), RA14 (rise R6): bits 0..3 of the high part, HBM2 only has RA11..RA14 here
                bit(fall, 0) | bit(fall, 1) << 1 | bit(fall, 4) << 2 | bit(rise, 6) << 3
            };
            RowCmd::Act1 { t: target(cfg, ba_rise & 15, sid, pc_bit), ra_hi }
        }
        (1, 1, 0) => {
            if bit(fall, 4) == 1 {
                RowCmd::Prea { pc: pc_bit }
            } else {
                let sid = pre_sid(cfg, rise, fall);
                RowCmd::Pre { t: target(cfg, ba_rise & 15, sid, pc_bit) }
            }
        }
        (0, 0, 1) => {
            let refsb = bit(fall, 4) == 0;
            match (refsb, cke_prev, cke_cur) {
                (_, true, false) => RowCmd::Sre,
                (true, _, _) => {
                    let sid = pre_sid(cfg, rise, fall);
                    RowCmd::Refsb { t: target(cfg, ba_rise & 15, sid, pc_bit) }
                }
                (false, _, _) => RowCmd::Ref { pc: pc_bit },
            }
        }
        _ => RowCmd::Reserved((r0 | r1 << 1 | r2 << 2) as u8),
    }
}

fn pre_sid(cfg: &Config, rise: &Bits, fall: &Bits) -> u32 {
    if cfg.variant == Variant::Hbm1 {
        return 0;
    }
    match cfg.org.sid_bits {
        1 => bit(fall, 1),
        2 => bit(fall, 1) | bit(rise, 6) << 1,
        _ => 0,
    }
}

/// A decoded column command cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColCmd {
    Cnop,
    Rd { t: Target, col: u32, ap: bool },
    Wr { t: Target, col: u32, ap: bool },
    Mrs { mr: usize, op: u8 },
    Reserved(u8),
}

/// Decode one column command cycle.
pub fn decode_col(cfg: &Config, rise: &Bits, fall: &Bits) -> ColCmd {
    let hbm1 = cfg.variant == Variant::Hbm1;
    let (c0, c1, c2) = (bit(rise, 0), bit(rise, 1), bit(rise, 2));
    let ap = bit(rise, 3) == 1;
    let ba = bit(rise, 4) | bit(rise, 5) << 1 | bit(rise, 6) << 2 | bit(rise, 7) << 3;
    let pc_mode = cfg.mode == Mode::PseudoChannel;
    let pc = if pc_mode { bit(fall, 7) as usize } else { 0 };
    let sid = if hbm1 || !pc_mode {
        0
    } else {
        match cfg.org.sid_bits {
            1 => bit(fall, 0),
            2 => bit(fall, 0) | bit(rise, 8) << 1,
            _ => 0,
        }
    };
    // CA0 only in legacy mode (C0 of the falling edge); CA1 .. CA5 at C1, C3..C6
    let col = bit(fall, 1) | bit(fall, 3) << 1 | bit(fall, 4) << 2 | bit(fall, 5) << 3 | bit(fall, 6) << 4;
    let col = if pc_mode { col } else { bit(fall, 0) | col << 1 };
    match (c0, c1, c2) {
        (1, 1, 1) => ColCmd::Cnop,
        (1, 0, 1) => ColCmd::Rd { t: target(cfg, ba, sid, pc), col, ap },
        (1, 0, 0) => ColCmd::Wr { t: target(cfg, ba, sid, pc), col, ap },
        (0, 0, 0) => {
            let op = (ap as u8) << 7
                | bit(fall, 0) as u8
                | (bit(fall, 1) as u8) << 1
                | (bit(fall, 3) as u8) << 2
                | (bit(fall, 4) as u8) << 3
                | (bit(fall, 5) as u8) << 4
                | (bit(fall, 6) as u8) << 5
                | (bit(fall, 7) as u8) << 6;
            ColCmd::Mrs { mr: ba as usize, op }
        }
        _ => ColCmd::Reserved((c0 | c1 << 1 | c2 << 2) as u8),
    }
}

// ---- encoders (used by the tests and the controller models: the inverse of the decode above)

/// Parity bit helpers for the encoders: returns (rise, fall) with PAR set so the cycle has correct (`good = true`) or wrong parity.
pub fn with_parity(rise: u128, mut fall: u128, n: u32, good: bool) -> (Bits, Bits) {
    fall &= !4;
    let r = Bits::known(rise);
    let f = Bits::known(fall);
    let p = parity_bit(&r, &f, n) ^ !good;
    (r, Bits::known(fall | (p as u128) << 2))
}

fn put(v: &mut u128, i: u32, b: u32) {
    *v = (*v & !(1 << i)) | ((b as u128 & 1) << i);
}

/// Encoded row cycle samples (rise, fall) before parity.
#[derive(Clone, Copy, Debug)]
pub struct RowBits {
    pub rise: u128,
    pub fall: u128,
}

fn pc_bank(cfg: &Config, t: Target) -> (u32, u32, u32, u32) {
    // (ba[3:0], sid0, sid1, pc)
    let ba = t.bank & 15;
    let sid = if cfg.org.sid_bits > 0 { t.bank >> 4 } else { 0 };
    (ba, sid & 1, sid >> 1 & 1, t.pc as u32)
}

/// Encode ACT cycle 1 (rise, fall) and cycle 2 for `row` of `t`.
pub fn enc_act(cfg: &Config, t: Target, row: u32) -> [RowBits; 2] {
    let hbm1 = cfg.variant == Variant::Hbm1;
    let (ba, s0, s1, pc) = pc_bank(cfg, t);
    let (mut r1, mut f1, mut r2, mut f2) = (0u128, 0u128, 0u128, 0u128);
    put(&mut r1, 0, 0);
    put(&mut r1, 1, 1);
    put(&mut r1, 3, ba);
    put(&mut r1, 4, ba >> 1);
    put(&mut r1, 5, ba >> 2);
    put(&mut f1, 5, ba >> 3);
    put(&mut f1, 0, row >> 11);
    put(&mut f1, 1, row >> 12);
    if hbm1 {
        put(&mut f1, 3, row >> 13);
        put(&mut f1, 4, row >> 14);
        put(&mut r1, 2, row >> 15);
    } else {
        put(&mut f1, 4, row >> 13);
        put(&mut r1, 6, row >> 14);
        put(&mut r1, 2, s0);
        put(&mut f1, 6, s1);
        put(&mut f1, 3, pc);
    }
    for i in 0..6 {
        put(&mut r2, i, row >> (5 + i));
    }
    put(&mut f2, 0, row);
    put(&mut f2, 1, row >> 1);
    put(&mut f2, 3, row >> 2);
    put(&mut f2, 4, row >> 3);
    put(&mut f2, 5, row >> 4);
    [RowBits { rise: r1, fall: f1 }, RowBits { rise: r2, fall: f2 }]
}

/// Encode PRE / PREA / REFSB / REF / RNOP / PDE / SRE / PDX.
pub fn enc_row(cfg: &Config, c: &RowCmd) -> RowBits {
    let (mut r, mut f) = (0u128, 0u128);
    let hbm1 = cfg.variant == Variant::Hbm1;
    let set_bank = |r: &mut u128, f: &mut u128, t: Target| {
        let (ba, s0, s1, pc) = pc_bank(cfg, t);
        put(r, 3, ba);
        put(r, 4, ba >> 1);
        put(r, 5, ba >> 2);
        put(f, 5, ba >> 3);
        if !hbm1 {
            put(f, 1, s0);
            put(r, 6, s1);
            put(f, 3, pc);
        }
    };
    match *c {
        RowCmd::Rnop | RowCmd::Pde | RowCmd::Exit => {
            r = 0b111;
        }
        RowCmd::Pre { t } => {
            r = 0b011;
            set_bank(&mut r, &mut f, t);
            f &= !(1 << 4);
        }
        RowCmd::Prea { pc } => {
            r = 0b011;
            f = 1 << 4;
            if !hbm1 {
                put(&mut f, 3, pc as u32);
            }
        }
        RowCmd::Refsb { t } => {
            r = 0b100;
            set_bank(&mut r, &mut f, t);
            f &= !(1 << 4);
        }
        RowCmd::Ref { pc } => {
            r = 0b100;
            f = 1 << 4;
            if !hbm1 {
                put(&mut f, 3, pc as u32);
            }
        }
        RowCmd::Sre => {
            r = 0b100;
            f = 1 << 4;
        }
        RowCmd::Act1 { .. } | RowCmd::Reserved(_) => {}
    }
    // R0 R1 R2 are bits 0..2 of `r`; the encodings above wrote them as the R0 R1 R2 pattern (bit i = R_i): fix the polarity patterns
    // (RNOP H H H = 111, PRE H H L = 011, REF L L H = 100)
    RowBits { rise: r, fall: f }
}

/// Encode a column command.
pub fn enc_col(cfg: &Config, c: &ColCmd) -> RowBits {
    let mut r: u128;
    let mut f = 0u128;
    let pc_mode = cfg.mode == Mode::PseudoChannel;
    match *c {
        ColCmd::Cnop => r = 0b111,
        ColCmd::Rd { t, col, ap } | ColCmd::Wr { t, col, ap } => {
            let is_rd = matches!(c, ColCmd::Rd { .. });
            // C0 C1 C2: RD H L H, WR H L L
            r = if is_rd { 0b101 } else { 0b001 };
            put(&mut r, 3, ap as u32);
            let (ba, s0, s1, pc) = pc_bank(cfg, t);
            put(&mut r, 4, ba);
            put(&mut r, 5, ba >> 1);
            put(&mut r, 6, ba >> 2);
            put(&mut r, 7, ba >> 3);
            if pc_mode {
                put(&mut f, 0, s0);
                put(&mut r, 8, s1);
                put(&mut f, 7, pc);
                put(&mut f, 1, col);
                put(&mut f, 3, col >> 1);
                put(&mut f, 4, col >> 2);
                put(&mut f, 5, col >> 3);
                put(&mut f, 6, col >> 4);
            } else {
                put(&mut f, 0, col);
                put(&mut f, 1, col >> 1);
                put(&mut f, 3, col >> 2);
                put(&mut f, 4, col >> 3);
                put(&mut f, 5, col >> 4);
                put(&mut f, 6, col >> 5);
            }
        }
        ColCmd::Mrs { mr, op } => {
            r = 0;
            put(&mut r, 3, (op >> 7) as u32);
            put(&mut r, 4, mr as u32);
            put(&mut r, 5, (mr >> 1) as u32);
            put(&mut r, 6, (mr >> 2) as u32);
            put(&mut r, 7, (mr >> 3) as u32);
            for (i, p) in [(0u32, 0u32), (1, 1), (2, 3), (3, 4), (4, 5), (5, 6), (6, 7)] {
                put(&mut f, p, (op as u32) >> i);
            }
        }
        ColCmd::Reserved(x) => r = x as u128,
    }
    RowBits { rise: r, fall: f }
}
