// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Interconnect redundancy remapping (JESD235D §6.8, Tables 39, 40, 43): the lane repair registers (the LANE_REPAIR WDR of §13.2.3.19 Table 103)
//! and the mapping between physical micro-bumps and logical lanes for the row bus, the column bus and the data bytes.

use crate::pins::Bits;

/// "No repair" code of every field.
pub const NO_REPAIR: u8 = 0xf;

/// The lane repair registers (shadow or hard): one 4-bit code per AWORD bus and per DWORD byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneRepair {
    /// AWORD_RA: 0-6 = R0-R6, F none.
    pub aword_ra: u8,
    /// AWORD_CA: 0-8 = C0-C8, F none.
    pub aword_ca: u8,
    /// codes of DWORD d byte b: 0 = DM, 1-8 = DQ0-DQ7, 9 = DBI (mode 2), E = intact byte of a mode 2 pair, F none.
    pub dword: [[u8; 4]; 4],
}

impl Default for LaneRepair {
    fn default() -> Self {
        LaneRepair { aword_ra: NO_REPAIR, aword_ca: NO_REPAIR, dword: [[NO_REPAIR; 4]; 4] }
    }
}

impl LaneRepair {
    /// The 72-bit WDR value (Table 103): DWORD3[71:56], DWORD2[55:40], AWORD_RA[39:36], AWORD_CA[35:32], DWORD1[31:16], DWORD0[15:0].
    pub fn to_wdr(&self) -> u128 {
        let dw = |d: usize| -> u128 { (0..4).fold(0u128, |a, b| a | (self.dword[d][b] as u128 & 15) << (4 * b)) };
        dw(0) | dw(1) << 16 | (self.aword_ca as u128 & 15) << 32 | (self.aword_ra as u128 & 15) << 36 | dw(2) << 40 | dw(3) << 56
    }

    pub fn from_wdr(v: u128) -> LaneRepair {
        let dw = |sh: u32| -> [u8; 4] { std::array::from_fn(|b| (v >> (sh + 4 * b as u32) & 15) as u8) };
        LaneRepair {
            aword_ca: (v >> 32 & 15) as u8,
            aword_ra: (v >> 36 & 15) as u8,
            dword: [dw(0), dw(16), dw(40), dw(56)],
        }
    }

    pub fn is_none(&self) -> bool {
        *self == LaneRepair::default()
    }
}

/// Physical index of the broken lane of the row bus: the physical order is R6 R0 R1 R2 R3 R4 R5 RR (Table 39). None = no repair.
pub fn row_broken(code: u8) -> Option<usize> {
    match code {
        0..=5 => Some(code as usize + 1),
        6 => Some(0),
        _ => None,
    }
}

/// Physical index of the broken lane of the column bus: C8 C0 .. C7 RC (Table 40).
pub fn col_broken(code: u8) -> Option<usize> {
    match code {
        0..=7 => Some(code as usize + 1),
        8 => Some(0),
        _ => None,
    }
}

/// Logical lane `j` sits at physical position `j` below the broken one and `j + 1` from it on.
pub fn shifted(j: usize, broken: Option<usize>) -> usize {
    match broken {
        Some(b) if j >= b => j + 1,
        _ => j,
    }
}

/// Gather the logical lanes of a bus from the physical pins. `phys` bit i = physical position i (the redundant pin last); `order` maps the
/// logical lane list to pin bit positions of the bus register. Returns the logical bus as a register whose bit i is the pin R_i / C_i.
fn gather(pins: u128, n_logical: usize, broken: Option<usize>, logical_to_pin: &[u32], physical_to_pin: &[u32]) -> u128 {
    let mut out = 0u128;
    for (j, &lp) in logical_to_pin.iter().enumerate().take(n_logical) {
        let ph = shifted(j, broken);
        let pin_bit = physical_to_pin[ph];
        out |= (pins >> pin_bit & 1) << lp;
    }
    out
}

// Row: logical order R6 R0..R5 (index 0..6), physical positions R6 R0..R5 RR; register bits 0..6 = R0..R6, bit 7 = RR.
const ROW_L2PIN: [u32; 7] = [6, 0, 1, 2, 3, 4, 5];
const ROW_P2PIN: [u32; 8] = [6, 0, 1, 2, 3, 4, 5, 7];
// Column: logical C8 C0..C7 (0..8), physical + RC; register bits 0..8 = C0..C8, bit 9 = RC.
const COL_L2PIN: [u32; 9] = [8, 0, 1, 2, 3, 4, 5, 6, 7];
const COL_P2PIN: [u32; 10] = [8, 0, 1, 2, 3, 4, 5, 6, 7, 9];

/// Remapped lanes of a channel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Remap {
    pub regs: LaneRepair,
}

/// Four-state gather: apply `gather` to the value and the unknown plane (an unknown redundant pin that is not mapped does not matter).
fn gather4(b: Bits, n: usize, broken: Option<usize>, l2: &[u32], p2: &[u32]) -> Bits {
    Bits { val: gather(b.val, n, broken, l2, p2), unk: gather(b.unk, n, broken, l2, p2) }
}

impl Remap {
    pub fn new(regs: LaneRepair) -> Remap {
        Remap { regs }
    }

    /// Row bus sample: `r` = R[6:0] (bits 0..6), `rr` = RR.
    pub fn row_in(&self, r: &Bits, rr: &Bits, has_r6: bool) -> Bits {
        match row_broken(self.regs.aword_ra) {
            None => *r,
            Some(b) => {
                // a repair of a lane that does not exist on this configuration (R6 without RA14/SID1) is reserved: ignore it
                if !has_r6 && b == 0 {
                    return *r;
                }
                let phys = Bits { val: r.val & 0x7f | (rr.val & 1) << 7, unk: r.unk & 0x7f | (rr.unk & 1) << 7 };
                gather4(phys, 7, Some(b), &ROW_L2PIN, &ROW_P2PIN)
            }
        }
    }

    /// Column bus sample: `c` = C[8:0], `rc` = RC.
    pub fn col_in(&self, c: &Bits, rc: &Bits, has_c8: bool) -> Bits {
        match col_broken(self.regs.aword_ca) {
            None => *c,
            Some(b) => {
                if !has_c8 && b == 0 {
                    return *c;
                }
                let phys = Bits { val: c.val & 0x1ff | (rc.val & 1) << 9, unk: c.unk & 0x1ff | (rc.unk & 1) << 9 };
                gather4(phys, 9, Some(b), &COL_L2PIN, &COL_P2PIN)
            }
        }
    }

    /// Repair mode of byte `g` (0..15): None = no repair, Some((broken physical index 0..9, mode 2)).
    pub fn byte_repair(&self, g: usize) -> Option<(usize, bool)> {
        let (d, b) = (g / 4, g % 4);
        let code = self.regs.dword[d][b];
        if code > 9 {
            return None;
        }
        let partner = self.regs.dword[d][b ^ 1];
        Some((code as usize, partner == 0xe))
    }

    /// Does byte `g`'s RD pin carry its DBI (a mode 2 repair in the pair)?
    pub fn byte_uses_rd(&self, g: usize) -> bool {
        matches!(self.byte_repair(g), Some((_, true)))
    }

    /// Data inputs of byte `g`: the physical byte pins (DM, DQ0-7, DBI, RD) -> logical (dm, dq[7:0], dbi). In a mode 1 repair the logical DBI
    /// reads as a known 0.
    pub fn byte_in(&self, g: usize, dm: Bits, dq: Bits, dbi: Bits, rd: Bits) -> (Bits, u8, u8, Bits) {
        // physical vector: bit 0 DM, 1..8 DQ0..7, 9 DBI, 10 RD
        let mut pv = dm.val & 1 | (dq.val & 0xff) << 1 | (dbi.val & 1) << 9 | (rd.val & 1) << 10;
        let mut pu = dm.unk & 1 | (dq.unk & 0xff) << 1 | (dbi.unk & 1) << 9 | (rd.unk & 1) << 10;
        if let Some((b, mode2)) = self.byte_repair(g) {
            let (mut lv, mut lu) = (0u128, 0u128);
            for j in 0..10usize {
                let ph = shifted(j, Some(b));
                if ph > 10 || (ph == 10 && !mode2) {
                    // logical DBI of a mode 1 repair: lost, reads 0
                    continue;
                }
                lv |= (pv >> ph & 1) << j;
                lu |= (pu >> ph & 1) << j;
            }
            pv = lv;
            pu = lu;
        }
        (Bits { val: pv & 1, unk: pu & 1 }, (pv >> 1) as u8, (pu >> 1) as u8, Bits { val: pv >> 9 & 1, unk: pu >> 9 & 1 })
    }

    /// Data outputs of byte `g`: logical (dm, dq[7:0], dbi) with output enables -> physical positions (DM, DQ0-7, DBI, RD):
    /// returns (value, enable) vectors of 11 bits (bit 0 DM, 1..8 DQ, 9 DBI, 10 RD).
    pub fn byte_out(&self, g: usize, lval: u128, lu: u128, loe: u128) -> (u128, u128, u128) {
        match self.byte_repair(g) {
            None => (lval & 0x3ff, lu & 0x3ff, loe & 0x3ff),
            Some((b, mode2)) => {
                let (mut v, mut u, mut oe) = (0u128, 0u128, 0u128);
                for j in 0..10usize {
                    let ph = shifted(j, Some(b));
                    if ph > 10 || (ph == 10 && !mode2) {
                        continue;
                    }
                    v |= (lval >> j & 1) << ph;
                    u |= (lu >> j & 1) << ph;
                    oe |= (loe >> j & 1) << ph;
                }
                (v, u, oe)
            }
        }
    }
}
