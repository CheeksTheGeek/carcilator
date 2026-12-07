// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Interconnect redundancy remapping (JESD238B.01 §6.7, Tables 45, 46, 51) and the LANE_REPAIR wrapper data register (§13.5.15, Table 124).
//!
//! One redundant AWORD lane (RA) repairs one lane of the row bus (R) or of the column bus (C, APAR, ARFU); one redundant lane per double byte (RD[k])
//! repairs one lane of the DWORD byte it is programmed for. The register code is the physical position of the broken lane in the order of the table:
//! row `R1 R2 R3 R0 R4 R5 R6 R7 R8 R9 RA` (code n = pin Rn), column `C0 .. C7 APAR ARFU RA`, data byte `ECC/SEV DQ0 .. DQ7 DBI RD` (code 0 = ECC / SEV, 1-8 = DQ,
//! 9 = DBI). The lanes from the broken position on shift one position towards the redundant lane; F = no repair, A-E reserved (no repair).
//! **Defined here**: the redundant lane RD[k] of double byte k (DQ[16k+15:16k]) serves the byte of the pair that carries the code (the standard does not say which
//! of the two bytes holds the physical RD pin of an odd or even pair beyond "RD0 / RD2 in even bytes, RD1 / RD3 in odd bytes"); the ECC pin of bytes 0, 1 of a DWORD
//! is ECC, the lane 0 of bytes 2, 3 is SEV (output only).

use crate::pins::{Bits, PinsIn, PinsOut};

pub const NO_REPAIR: u8 = 0xf;

/// The lane repair registers: one 4-bit code per DWORD byte (DWORD0 bytes 0-3 = DQ[31:0], DWORD1 bytes = DQ[63:32]), per AWORD bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneRepair {
    pub dword: [u8; 8],
    pub aword_ra: u8,
    pub aword_ca: u8,
}

impl Default for LaneRepair {
    fn default() -> Self {
        LaneRepair { dword: [NO_REPAIR; 8], aword_ra: NO_REPAIR, aword_ca: NO_REPAIR }
    }
}

impl LaneRepair {
    /// The 40-bit WDR (Table 124): DWORD1 bytes 3..0 [39:24], AWORD_RA [23:20], AWORD_CA [19:16], DWORD0 bytes 3..0 [15:0].
    pub fn to_wdr(&self) -> u64 {
        let mut v = 0u64;
        for b in 0..4 {
            v |= (self.dword[b] as u64 & 15) << (4 * b);
            v |= (self.dword[4 + b] as u64 & 15) << (24 + 4 * b);
        }
        v | (self.aword_ca as u64 & 15) << 16 | (self.aword_ra as u64 & 15) << 20
    }
    pub fn from_wdr(v: u64) -> LaneRepair {
        let mut r = LaneRepair::default();
        for b in 0..4 {
            r.dword[b] = (v >> (4 * b) & 15) as u8;
            r.dword[4 + b] = (v >> (24 + 4 * b) & 15) as u8;
        }
        r.aword_ca = (v >> 16 & 15) as u8;
        r.aword_ra = (v >> 20 & 15) as u8;
        r
    }
    pub fn is_none(&self) -> bool {
        *self == LaneRepair::default()
    }
}

/// Position of the pin `Rn` in the row order R1 R2 R3 R0 R4 .. R9 (RA = 10).
const ROW_ORDER: [u32; 10] = [1, 2, 3, 0, 4, 5, 6, 7, 8, 9];

fn row_broken(code: u8) -> Option<usize> {
    ROW_ORDER.iter().position(|&n| n == code as u32).filter(|_| code <= 9)
}

fn col_broken(code: u8) -> Option<usize> {
    (code <= 9).then_some(code as usize)
}

/// Gather the 4-state planes of the logical lanes from the physical vector: logical lane p reads physical position p (p < broken) or p + 1.
fn shifted(p: usize, broken: Option<usize>) -> usize {
    match broken {
        Some(b) if p >= b => p + 1,
        _ => p,
    }
}

/// The remapped lanes of a channel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Remap {
    pub regs: LaneRepair,
}

impl Remap {
    pub fn new(regs: LaneRepair) -> Remap {
        Remap { regs }
    }

    /// Physical -> logical inputs of the channel (row, column, APAR, ARFU, and the data bytes of the DWORDs).
    pub fn map_in(&self, p: &PinsIn) -> PinsIn {
        if self.regs.is_none() {
            return *p;
        }
        let mut q = *p;
        // row bus: physical positions R1 R2 R3 R0 R4 .. R9 RA; logical lane p carries pin R_ROW_ORDER[p]
        if let Some(b) = row_broken(self.regs.aword_ra) {
            let (mut v, mut u) = (0u64, 0u64);
            for (lp, &n) in ROW_ORDER.iter().enumerate() {
                let ph = shifted(lp, Some(b));
                let (pv, pu) = if ph < 10 { (p.r.val >> ROW_ORDER[ph] & 1, p.r.unk >> ROW_ORDER[ph] & 1) } else { (p.ra.val & 1, p.ra.unk & 1) };
                v |= pv << n;
                u |= pu << n;
            }
            q.r = Bits::new(v, u);
        }
        // column bus: C0..C7, APAR, ARFU, RA
        if let Some(b) = col_broken(self.regs.aword_ca) {
            let phys = |i: usize| -> (u64, u64) {
                match i {
                    0..=7 => (p.c.val >> i & 1, p.c.unk >> i & 1),
                    8 => (p.apar.val & 1, p.apar.unk & 1),
                    9 => (p.arfu.val & 1, p.arfu.unk & 1),
                    _ => (p.ra.val & 1, p.ra.unk & 1),
                }
            };
            let (mut cv, mut cu) = (0u64, 0u64);
            for lp in 0..10usize {
                let (pv, pu) = phys(shifted(lp, Some(b)));
                match lp {
                    0..=7 => {
                        cv |= pv << lp;
                        cu |= pu << lp;
                    }
                    8 => q.apar = Bits::new(pv, pu),
                    _ => q.arfu = Bits::new(pv, pu),
                }
            }
            q.c = Bits::new(cv, cu);
        }
        // data bytes
        for byte in 0..8usize {
            let code = self.regs.dword[byte];
            if code > 9 {
                continue;
            }
            let k = byte / 2;
            let phys = |i: usize| -> (u64, u64) {
                match i {
                    0 => ecc_in(p, byte),
                    1..=8 => (p.dq.val >> (8 * byte + i - 1) & 1, p.dq.unk >> (8 * byte + i - 1) & 1),
                    9 => (p.dbi.val >> byte & 1, p.dbi.unk >> byte & 1),
                    _ => (p.rd.val >> k & 1, p.rd.unk >> k & 1),
                }
            };
            for lp in 0..10usize {
                let (pv, pu) = phys(shifted(lp, Some(code as usize)));
                match lp {
                    0 => set_ecc(&mut q, byte, pv, pu),
                    1..=8 => {
                        let bit = 8 * byte + lp - 1;
                        q.dq.val = q.dq.val & !(1 << bit) | pv << bit;
                        q.dq.unk = q.dq.unk & !(1 << bit) | pu << bit;
                    }
                    _ => {
                        q.dbi.val = q.dbi.val & !(1 << byte) | pv << byte;
                        q.dbi.unk = q.dbi.unk & !(1 << byte) | pu << byte;
                    }
                }
            }
        }
        q
    }

    /// Logical -> physical outputs of the channel (the data bytes; RD[k] carries the lane that is shifted past DBI).
    pub fn map_out(&self, o: &PinsOut) -> PinsOut {
        if self.regs.dword.iter().all(|&c| c > 9) {
            return *o;
        }
        let mut q = *o;
        for byte in 0..8usize {
            let code = self.regs.dword[byte];
            if code > 9 {
                continue;
            }
            let k = byte / 2;
            // logical lane values / enables (lane 0 = ECC or SEV, 1-8 = DQ, 9 = DBI)
            let lane = |lp: usize| -> (u64, u64, bool) {
                match lp {
                    0 => lane0_out(o, byte),
                    1..=8 => {
                        let b = 8 * byte + lp - 1;
                        (o.dq.val >> b & 1, o.dq.unk >> b & 1, o.dq_oe >> b & 1 == 1)
                    }
                    _ => (o.dbi.val >> byte & 1, o.dbi.unk >> byte & 1, o.dbi_oe >> byte & 1 == 1),
                }
            };
            // clear the byte's physical outputs, then place every logical lane at its shifted position
            clear_byte(&mut q, byte);
            for lp in 0..10usize {
                let (v, u, oe) = lane(lp);
                let ph = shifted(lp, Some(code as usize));
                put_phys(&mut q, byte, k, ph, v, u, oe);
            }
        }
        q
    }
}

fn ecc_in(p: &PinsIn, byte: usize) -> (u64, u64) {
    // ECC[3:0]: DWORD0 bytes 0, 1 = ECC0, ECC1; DWORD1 bytes 0, 1 = ECC2, ECC3 (bytes 2, 3 of a DWORD carry SEV: output only)
    match ecc_index(byte) {
        Some(i) => (p.ecc.val >> i & 1, p.ecc.unk >> i & 1),
        None => (0, 1),
    }
}

fn ecc_index(byte: usize) -> Option<usize> {
    match byte {
        0 | 1 => Some(byte),
        4 | 5 => Some(byte - 2),
        _ => None,
    }
}

fn sev_index(byte: usize) -> Option<usize> {
    match byte {
        2 | 3 => Some(byte - 2),
        6 | 7 => Some(byte - 4),
        _ => None,
    }
}

fn set_ecc(q: &mut PinsIn, byte: usize, v: u64, u: u64) {
    if let Some(i) = ecc_index(byte) {
        q.ecc.val = q.ecc.val & !(1 << i) | v << i;
        q.ecc.unk = q.ecc.unk & !(1 << i) | u << i;
    }
}

fn lane0_out(o: &PinsOut, byte: usize) -> (u64, u64, bool) {
    if let Some(i) = ecc_index(byte) {
        (o.ecc.val >> i & 1, o.ecc.unk >> i & 1, o.ecc_oe >> i & 1 == 1)
    } else if let Some(i) = sev_index(byte) {
        (o.sev.val >> i & 1, o.sev.unk >> i & 1, o.sev_oe >> i & 1 == 1)
    } else {
        (0, 0, false)
    }
}

fn clear_byte(q: &mut PinsOut, byte: usize) {
    let m = 0xffu64 << (8 * byte);
    q.dq.val &= !m;
    q.dq.unk &= !m;
    q.dq_oe &= !m;
    q.dbi.val &= !(1 << byte);
    q.dbi.unk &= !(1 << byte);
    q.dbi_oe &= !(1 << byte);
    if let Some(i) = ecc_index(byte) {
        q.ecc.val &= !(1 << i);
        q.ecc.unk &= !(1 << i);
        q.ecc_oe &= !(1 << i);
    }
    if let Some(i) = sev_index(byte) {
        q.sev.val &= !(1 << i);
        q.sev.unk &= !(1 << i);
        q.sev_oe &= !(1 << i);
    }
}

fn put_phys(q: &mut PinsOut, byte: usize, k: usize, ph: usize, v: u64, u: u64, oe: bool) {
    let oe = oe as u64;
    match ph {
        0 => {
            if let Some(i) = ecc_index(byte) {
                q.ecc.val |= v << i;
                q.ecc.unk |= u << i;
                q.ecc_oe |= oe << i;
            } else if let Some(i) = sev_index(byte) {
                q.sev.val |= v << i;
                q.sev.unk |= u << i;
                q.sev_oe |= oe << i;
            }
        }
        1..=8 => {
            let b = 8 * byte + ph - 1;
            q.dq.val |= v << b;
            q.dq.unk |= u << b;
            q.dq_oe |= oe << b;
        }
        9 => {
            q.dbi.val |= v << byte;
            q.dbi.unk |= u << byte;
            q.dbi_oe |= oe << byte;
        }
        _ => {
            q.rd.val = q.rd.val & !(1 << k) | v << k;
            q.rd.unk = q.rd.unk & !(1 << k) | u << k;
            q.rd_oe = q.rd_oe & !(1 << k) | oe << k;
        }
    }
}
