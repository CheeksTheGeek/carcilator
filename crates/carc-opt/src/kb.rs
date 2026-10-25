// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Known-bits lattice (per-bit: known 0, known 1, known *binary* i.e. not X/Z, or unknown).
//!
//! Verilator counterpart: `V3Const` `bitMask`/`isZero`/`isAllOnes` reasoning and `V3DfgPeephole`'s
//! use of `V3Number` masks. Departure: Verilator's masks are 2-state because `V3Unknown` removed
//! X before `V3Const` runs. CIR is four-state until emission, so besides `zero`/`one` we track
//! `bin`, the bits that are guaranteed not to be X or Z. `x & 1 == x` is only valid where `x` is
//! binary (`z & 1` is `x`), and that is exactly what `bin` records.

use carc_interp::BitVec;

/// Known-bits facts for one value of width `w`.
#[derive(Clone, Debug, PartialEq)]
pub struct Kb {
    pub w: u32,
    /// Bits known to be 0.
    pub zero: Vec<u64>,
    /// Bits known to be 1.
    pub one: Vec<u64>,
    /// Bits known not to be X or Z (superset of `zero | one`).
    pub bin: Vec<u64>,
}

fn nl(w: u32) -> usize {
    (w as usize).div_ceil(64).max(1)
}

fn mask(w: u32) -> Vec<u64> {
    let mut m = vec![u64::MAX; nl(w)];
    let r = w % 64;
    if r != 0 {
        *m.last_mut().expect("limb") = (1u64 << r) - 1;
    }
    if w == 0 {
        m[0] = 0;
    }
    m
}

fn get(p: &[u64], i: u32) -> bool {
    p.get((i / 64) as usize)
        .is_some_and(|l| (l >> (i % 64)) & 1 == 1)
}

fn set(p: &mut [u64], i: u32, v: bool) {
    let l = &mut p[(i / 64) as usize];
    if v {
        *l |= 1 << (i % 64);
    } else {
        *l &= !(1 << (i % 64));
    }
}

impl Kb {
    /// Nothing known.
    pub fn unknown(w: u32) -> Kb {
        Kb {
            w,
            zero: vec![0; nl(w)],
            one: vec![0; nl(w)],
            bin: vec![0; nl(w)],
        }
    }

    /// Every bit is binary but otherwise unknown.
    pub fn binary(w: u32) -> Kb {
        Kb {
            bin: mask(w),
            ..Kb::unknown(w)
        }
    }

    /// Facts of a constant.
    pub fn from_bitvec(b: &BitVec) -> Kb {
        let w = b.width();
        let m = mask(w);
        let (v, u) = (b.val_plane(), b.unk_plane());
        let mut k = Kb::unknown(w);
        #[allow(clippy::needless_range_loop)]
        for i in 0..nl(w) {
            let (vi, ui) = (
                v.get(i).copied().unwrap_or(0),
                u.get(i).copied().unwrap_or(0),
            );
            k.zero[i] = !vi & !ui & m[i];
            k.one[i] = vi & !ui & m[i];
            k.bin[i] = !ui & m[i];
        }
        k
    }

    /// Every bit is known and binary.
    pub fn all_known(&self) -> bool {
        let m = mask(self.w);
        (0..m.len()).all(|i| (self.zero[i] | self.one[i]) == m[i])
    }

    /// Every bit is binary.
    pub fn all_bin(&self) -> bool {
        let m = mask(self.w);
        (0..m.len()).all(|i| self.bin[i] == m[i])
    }

    /// Every bit is known zero.
    pub fn is_zero(&self) -> bool {
        let m = mask(self.w);
        (0..m.len()).all(|i| self.zero[i] == m[i])
    }

    /// Every bit is known one.
    pub fn is_ones(&self) -> bool {
        let m = mask(self.w);
        (0..m.len()).all(|i| self.one[i] == m[i])
    }

    /// The constant value when every bit is known.
    pub fn to_bitvec(&self) -> BitVec {
        BitVec::from_planes(self.w, &self.one, &vec![0; self.one.len()])
    }

    /// Re-establish invariants: `bin` covers known bits, nothing above `w`.
    pub fn normalize(mut self) -> Kb {
        let m = mask(self.w);
        #[allow(clippy::needless_range_loop)]
        for i in 0..m.len() {
            self.zero[i] &= m[i];
            self.one[i] &= m[i];
            self.bin[i] = (self.bin[i] | self.zero[i] | self.one[i]) & m[i];
        }
        self
    }

    /// Bits `[lsb, lsb+w)`; bits at or above `self.w` are unknown (`oob_zero`: known 0 instead).
    pub fn slice(&self, lsb: u32, w: u32, oob_zero: bool) -> Kb {
        let mut r = Kb::unknown(w);
        for i in 0..w {
            let s = lsb + i;
            if s < self.w {
                set(&mut r.zero, i, get(&self.zero, s));
                set(&mut r.one, i, get(&self.one, s));
                set(&mut r.bin, i, get(&self.bin, s));
            } else if oob_zero {
                set(&mut r.zero, i, true);
            }
        }
        r.normalize()
    }

    /// `{parts[0], parts[1], ...}`.
    pub fn concat(parts: &[&Kb]) -> Kb {
        let w: u32 = parts.iter().map(|p| p.w).sum();
        let mut r = Kb::unknown(w);
        let mut off = 0;
        for p in parts.iter().rev() {
            for i in 0..p.w {
                set(&mut r.zero, off + i, get(&p.zero, i));
                set(&mut r.one, off + i, get(&p.one, i));
                set(&mut r.bin, off + i, get(&p.bin, i));
            }
            off += p.w;
        }
        r.normalize()
    }

    /// Zero-extend to `w` (the new bits are known zero).
    pub fn zext(&self, w: u32) -> Kb {
        self.slice(0, w, true)
    }

    /// Sign-extend to `w`.
    pub fn sext(&self, w: u32) -> Kb {
        let mut r = self.slice(0, w.min(self.w), true);
        let mut out = Kb::unknown(w);
        out.zero[..r.zero.len()].copy_from_slice(&r.zero);
        out.one[..r.one.len()].copy_from_slice(&r.one);
        out.bin[..r.bin.len()].copy_from_slice(&r.bin);
        r = out;
        if self.w > 0 {
            let m = self.w - 1;
            let (z, o, b) = (get(&self.zero, m), get(&self.one, m), get(&self.bin, m));
            for i in self.w..w {
                set(&mut r.zero, i, z);
                set(&mut r.one, i, o);
                set(&mut r.bin, i, b);
            }
        }
        r.normalize()
    }

    /// Shift left by a constant.
    pub fn shl(&self, k: u32) -> Kb {
        let mut r = Kb::unknown(self.w);
        for i in 0..self.w {
            if i < k {
                set(&mut r.zero, i, true);
            } else {
                set(&mut r.zero, i, get(&self.zero, i - k));
                set(&mut r.one, i, get(&self.one, i - k));
                set(&mut r.bin, i, get(&self.bin, i - k));
            }
        }
        r.normalize()
    }

    /// Logical shift right by a constant.
    pub fn shr(&self, k: u32) -> Kb {
        let mut r = Kb::unknown(self.w);
        for i in 0..self.w {
            let s = i + k;
            if s >= self.w {
                set(&mut r.zero, i, true);
            } else {
                set(&mut r.zero, i, get(&self.zero, s));
                set(&mut r.one, i, get(&self.one, s));
                set(&mut r.bin, i, get(&self.bin, s));
            }
        }
        r.normalize()
    }

    fn zip(&self, o: &Kb, f: impl Fn(&Kb, &Kb, usize) -> [u64; 3]) -> Kb {
        let mut r = Kb::unknown(self.w);
        for i in 0..r.zero.len() {
            let [z, one, b] = f(self, o, i);
            r.zero[i] = z;
            r.one[i] = one;
            r.bin[i] = b;
        }
        r.normalize()
    }

    /// Bitwise and.
    pub fn and(&self, o: &Kb) -> Kb {
        self.zip(o, |a, b, i| {
            [
                a.zero[i] | b.zero[i],
                a.one[i] & b.one[i],
                (a.bin[i] & b.bin[i]) | a.zero[i] | b.zero[i],
            ]
        })
    }

    /// Bitwise or.
    pub fn or(&self, o: &Kb) -> Kb {
        self.zip(o, |a, b, i| {
            [
                a.zero[i] & b.zero[i],
                a.one[i] | b.one[i],
                (a.bin[i] & b.bin[i]) | a.one[i] | b.one[i],
            ]
        })
    }

    /// Bitwise xor.
    pub fn xor(&self, o: &Kb) -> Kb {
        self.zip(o, |a, b, i| {
            [
                (a.zero[i] & b.zero[i]) | (a.one[i] & b.one[i]),
                (a.zero[i] & b.one[i]) | (a.one[i] & b.zero[i]),
                a.bin[i] & b.bin[i],
            ]
        })
    }

    /// Bitwise not.
    pub fn not(&self) -> Kb {
        Kb {
            w: self.w,
            zero: self.one.clone(),
            one: self.zero.clone(),
            bin: self.bin.clone(),
        }
        .normalize()
    }

    /// Per-bit agreement of two values (what an X-merging mux keeps).
    pub fn merge(&self, o: &Kb) -> Kb {
        self.zip(o, |a, b, i| {
            let z = a.zero[i] & b.zero[i];
            let one = a.one[i] & b.one[i];
            [z, one, z | one]
        })
    }

    /// Like `merge`, but for a *binary* selector: either input may be chosen.
    pub fn merge_bin(&self, o: &Kb) -> Kb {
        self.zip(o, |a, b, i| {
            [
                a.zero[i] & b.zero[i],
                a.one[i] & b.one[i],
                a.bin[i] & b.bin[i],
            ]
        })
    }

    /// Force the two-state invariant: every bit is binary.
    pub fn two_state(mut self) -> Kb {
        self.bin = mask(self.w);
        self
    }
}
