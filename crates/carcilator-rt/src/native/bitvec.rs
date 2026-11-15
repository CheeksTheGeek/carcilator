// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Four-state bit vectors with LRM operator semantics.
//!
//! A vector of `w` bits is two planes of `u64` limbs: `val` and `unk`. Per bit
//! `(val, unk)`: `(0,0)` is 0, `(1,0)` is 1, `(0,1)` is X, `(1,1)` is Z. Bits at and above `w`
//! are always zero in both planes. A vector carries no signedness: operators that depend on it
//! take a `signed` flag, because signedness belongs to the IR types.
//!
//! The semantics follow IEEE 1800-2023 clause 11 and are checked against the `V3Number`
//! golden vectors (`tests/golden.rs`); where `V3Number` is Verilator-specific the row is skipped
//! and listed in that test. Operators that propagate unknowns do so as the LRM says: arithmetic
//! with any X/Z operand bit is all-X; bitwise operators work per bit; Z reads as X.

use std::cmp::Ordering;

/// One four-state bit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bit {
    Zero,
    One,
    X,
    Z,
}

impl Bit {
    pub fn is_unknown(self) -> bool {
        matches!(self, Bit::X | Bit::Z)
    }
    pub fn from_char(c: char) -> Option<Bit> {
        match c {
            '0' => Some(Bit::Zero),
            '1' => Some(Bit::One),
            'x' | 'X' => Some(Bit::X),
            'z' | 'Z' | '?' => Some(Bit::Z),
            _ => None,
        }
    }
    pub fn to_char(self) -> char {
        match self {
            Bit::Zero => '0',
            Bit::One => '1',
            Bit::X => 'x',
            Bit::Z => 'z',
        }
    }
}

/// A four-state vector. See the module docs.
#[derive(PartialEq, Eq, Hash, Debug)]
pub struct BitVec {
    w: u32,
    val: Limbs,
    unk: Limbs,
}

/// A copy of limb storage. The derived path (`SmallVec::from(&[u64])`, a `Cloned` iterator
/// extended into the vector) was a fifth of the time of OpenTitan's event-driven code; up to the
/// inline capacity the limbs are pushed directly.
#[inline(always)]
fn clone_limbs(l: &Limbs) -> Limbs {
    match l.as_slice() {
        [] => Limbs::new(),
        [a] => {
            let mut s = Limbs::new();
            s.push(*a);
            s
        }
        [a, b] => {
            let mut s = Limbs::new();
            s.push(*a);
            s.push(*b);
            s
        }
        o => {
            let mut s = Limbs::new();
            s.extend_from_slice(o);
            s
        }
    }
}

impl Clone for BitVec {
    #[inline]
    fn clone(&self) -> Self {
        BitVec {
            w: self.w,
            val: clone_limbs(&self.val),
            unk: clone_limbs(&self.unk),
        }
    }

    #[inline]
    fn clone_from(&mut self, o: &Self) {
        self.w = o.w;
        self.val.clear();
        self.val.extend_from_slice(&o.val);
        self.unk.clear();
        self.unk.extend_from_slice(&o.unk);
    }
}

/// Limb storage: up to 320 bits live inline (no allocation per value; 128 bits until lane v8-xspec4: the 142-bit
/// words of an instruction cache allocated twice per operation).
type Limbs = smallvec::SmallVec<[u64; 5]>;

fn limbs(w: u32) -> usize {
    (w as usize).div_ceil(64).max(1)
}

/// `n` zero limbs: up to the inline capacity a store of the inline words (`smallvec![0; n]` goes through the
/// generic `from_elem`, a fifth of the time of VeeR-EL2's wide four-state units).
#[inline(always)]
fn zero_limbs(n: usize) -> Limbs {
    if n <= 5 {
        Limbs::from_buf([0u64; 5]).tap_len(n)
    } else {
        smallvec::smallvec![0; n]
    }
}

trait TapLen {
    fn tap_len(self, n: usize) -> Self;
}
impl TapLen for Limbs {
    /// The same inline buffer with `n` of its words in use.
    #[inline(always)]
    fn tap_len(mut self, n: usize) -> Self {
        // SAFETY: the buffer holds 4 initialised words and `n <= 4`
        unsafe { self.set_len(n) };
        self
    }
}

impl BitVec {
    /// A width-0 value with no storage: the initial content of a generated SSA local that is
    /// always assigned before it is read. It allocates nothing and must never be read.
    pub const fn placeholder() -> Self {
        BitVec {
            w: 0,
            val: smallvec::SmallVec::new_const(),
            unk: smallvec::SmallVec::new_const(),
        }
    }
    /// All zeros.
    pub fn zero(w: u32) -> Self {
        BitVec {
            w,
            val: zero_limbs(limbs(w)),
            unk: zero_limbs(limbs(w)),
        }
    }
    /// Every bit the same.
    pub fn splat(w: u32, b: Bit) -> Self {
        let mut r = BitVec::zero(w);
        let (v, u) = match b {
            Bit::Zero => (0, 0),
            Bit::One => (!0, 0),
            Bit::X => (0, !0),
            Bit::Z => (!0, !0),
        };
        for i in 0..r.val.len() {
            r.val[i] = v;
            r.unk[i] = u;
        }
        r.mask();
        r
    }
    pub fn all_x(w: u32) -> Self {
        Self::splat(w, Bit::X)
    }
    pub fn all_z(w: u32) -> Self {
        Self::splat(w, Bit::Z)
    }
    pub fn ones(w: u32) -> Self {
        Self::splat(w, Bit::One)
    }
    /// From the low `w` bits of `x`.
    pub fn from_u64(w: u32, x: u64) -> Self {
        let mut r = BitVec::zero(w);
        r.val[0] = x;
        r.mask();
        r
    }
    /// From a signed value, sign-extended to `w`.
    pub fn from_i64(w: u32, x: i64) -> Self {
        let mut r = BitVec::zero(w);
        let fill = if x < 0 { !0 } else { 0 };
        for l in r.val.iter_mut() {
            *l = fill;
        }
        r.val[0] = x as u64;
        r.mask();
        r
    }
    /// `zero(w)` without the generic `smallvec![0; n]` for the inline sizes (start-up table).
    pub(super) fn zero_init(w: u32) -> Self {
        if w <= 128 {
            let mut val = Limbs::new();
            let mut unk = Limbs::new();
            val.push(0);
            unk.push(0);
            if w > 64 {
                val.push(0);
                unk.push(0);
            }
            BitVec { w, val, unk }
        } else {
            BitVec::zero(w)
        }
    }
    /// A two-state value of at most 64 bits (start-up table): `from_planes(w, &[v], &[0])`.
    pub(super) fn small_val(w: u32, v: u64) -> Self {
        debug_assert!(w <= 64);
        let mut val = Limbs::new();
        let mut unk = Limbs::new();
        val.push(v);
        unk.push(0);
        let mut r = BitVec { w, val, unk };
        r.mask();
        r
    }
    /// `from_planes` of planes that already have `max(1, ceil(w / 64))` limbs each (the
    /// start-up table, `ops::init_bitvecs`): the limbs are copied, not built zero first.
    pub(super) fn from_exact_planes(w: u32, val: &[u64], unk: &[u64]) -> Self {
        debug_assert!(val.len() == limbs(w) && unk.len() == limbs(w));
        let mut r = BitVec {
            w,
            val: Limbs::from_slice(val),
            unk: Limbs::from_slice(unk),
        };
        r.mask();
        r
    }
    /// From planes (value, unknown); extra limbs are dropped, missing ones are zero.
    pub fn from_planes(w: u32, val: &[u64], unk: &[u64]) -> Self {
        let n = limbs(w);
        let mut r = BitVec::zero(w);
        let (nv, nu) = (val.len().min(n), unk.len().min(n));
        r.val[..nv].copy_from_slice(&val[..nv]);
        r.unk[..nu].copy_from_slice(&unk[..nu]);
        r.mask();
        r
    }
    /// Parse a string of `0 1 x z` characters, MSB first.
    pub fn from_bit_str(s: &str) -> Option<Self> {
        let n = s.chars().count() as u32;
        let mut r = BitVec::zero(n);
        for (i, c) in s.chars().enumerate() {
            r.set_bit(n - 1 - i as u32, Bit::from_char(c)?);
        }
        Some(r)
    }

    fn mask(&mut self) {
        let n = self.val.len();
        let rem = self.w % 64;
        if self.w == 0 {
            self.val[0] = 0;
            self.unk[0] = 0;
        } else if rem != 0 {
            let m = (1u64 << rem) - 1;
            self.val[n - 1] &= m;
            self.unk[n - 1] &= m;
        }
    }

    /// Overwrite limb `k` of both planes (bits past the width are cleared). `k` must be in range.
    #[inline]
    pub fn set_limb(&mut self, k: usize, val: u64, unk: u64) {
        let n = self.val.len();
        let rem = self.w % 64;
        let m = if k + 1 == n && rem != 0 {
            (1u64 << rem) - 1
        } else {
            !0
        };
        self.val[k] = val & m;
        self.unk[k] = unk & m;
    }

    pub fn width(&self) -> u32 {
        self.w
    }
    #[inline]
    pub fn val_plane(&self) -> &[u64] {
        &self.val
    }
    #[inline]
    pub fn unk_plane(&self) -> &[u64] {
        &self.unk
    }
    /// Any X or Z bit.
    pub fn has_unknown(&self) -> bool {
        self.unk.iter().any(|&l| l != 0)
    }
    /// Known and zero.
    pub fn is_zero(&self) -> bool {
        !self.has_unknown() && self.val.iter().all(|&l| l == 0)
    }
    /// Known and non-zero.
    pub fn is_nonzero_known(&self) -> bool {
        !self.has_unknown() && self.val.iter().any(|&l| l != 0)
    }
    /// Bit `i`; out of range reads X.
    pub fn bit(&self, i: u32) -> Bit {
        if i >= self.w {
            return Bit::X;
        }
        let (w, b) = ((i / 64) as usize, i % 64);
        match ((self.val[w] >> b) & 1, (self.unk[w] >> b) & 1) {
            (0, 0) => Bit::Zero,
            (1, 0) => Bit::One,
            (0, _) => Bit::X,
            _ => Bit::Z,
        }
    }
    /// Set bit `i` (ignored when out of range).
    pub fn set_bit(&mut self, i: u32, b: Bit) {
        if i >= self.w {
            return;
        }
        let (w, s) = ((i / 64) as usize, i % 64);
        let (v, u) = match b {
            Bit::Zero => (0, 0),
            Bit::One => (1, 0),
            Bit::X => (0, 1),
            Bit::Z => (1, 1),
        };
        self.val[w] = (self.val[w] & !(1 << s)) | (v << s);
        self.unk[w] = (self.unk[w] & !(1 << s)) | (u << s);
    }
    /// The most significant bit (X for a zero-width vector).
    pub fn msb(&self) -> Bit {
        if self.w == 0 {
            Bit::X
        } else {
            self.bit(self.w - 1)
        }
    }
    /// Value as `u64` when known and it fits.
    pub fn to_u64(&self) -> Option<u64> {
        if self.has_unknown() || self.val.iter().skip(1).any(|&l| l != 0) {
            None
        } else {
            Some(self.val[0])
        }
    }
    /// Low 64 bits of the value plane, ignoring unknowns.
    pub fn low_u64(&self) -> u64 {
        self.val[0] & !self.unk[0]
    }
    /// MSB-first `01xz` string.
    pub fn to_bit_string(&self) -> String {
        (0..self.w).rev().map(|i| self.bit(i).to_char()).collect()
    }

    // ---- resizing and selection ----------------------------------------------------------

    /// Truncate or zero-extend to `w`.
    pub fn resize(&self, w: u32) -> BitVec {
        let mut r = BitVec::zero(w);
        let n = r.val.len().min(self.val.len());
        r.val[..n].copy_from_slice(&self.val[..n]);
        r.unk[..n].copy_from_slice(&self.unk[..n]);
        r.mask();
        r
    }
    /// Extend to `w` repeating the MSB (also X and Z); truncates when narrower.
    pub fn sext(&self, w: u32) -> BitVec {
        let mut r = self.resize(w);
        if w > self.w && self.w > 0 {
            let (v, u) = match self.msb() {
                Bit::Zero => (false, false),
                Bit::One => (true, false),
                Bit::X => (false, true),
                Bit::Z => (true, true),
            };
            // Limb-wise fill of the new bits `[self.w, w)` (a loop per bit before).
            let first = (self.w / 64) as usize;
            for l in first..r.val.len() {
                let lo = (64 * l as u32).max(self.w) - 64 * l as u32;
                let m = !0u64 << lo;
                if v {
                    r.val[l] |= m;
                }
                if u {
                    r.unk[l] |= m;
                }
            }
            r.mask();
        }
        r
    }
    /// Zero-extend, or extend with X/Z when the MSB is X/Z (the `V3Number::opExtendXZ` rule is
    /// the same as sign-extension, so this is `sext`).
    pub fn extend(&self, w: u32, signed: bool) -> BitVec {
        if signed { self.sext(w) } else { self.resize(w) }
    }
    /// Bits `[lsb +: width]`; bits outside the source read X.
    pub fn sel(&self, lsb: i64, width: u32) -> BitVec {
        let mut r = BitVec::zero(width);
        if width > 0 && lsb >= 0 && lsb as u64 + width as u64 <= self.w as u64 {
            // In range: limb-wise shifted copy (an extract of a wide vector cost a loop per bit). Over the
            // limb slices: the `SmallVec` index of the old loop stayed a call per limb access in a build of
            // 100k-bit assertion windows (v9-calperf: 26 % of Caliptra's instructions were this loop).
            let lsb = lsb as usize;
            let (sv, su) = (self.val.as_slice(), self.unk.as_slice());
            let n = sv.len();
            let (q, sh) = (lsb / 64, (lsb % 64) as u32);
            let (rv, ru) = (r.val.as_mut_slice(), r.unk.as_mut_slice());
            if sh == 0 {
                let m = rv.len();
                rv.copy_from_slice(&sv[q..q + m]);
                ru.copy_from_slice(&su[q..q + m]);
            } else {
                for i in 0..rv.len() {
                    let l = q + i;
                    let (mut v, mut u) = (sv[l] >> sh, su[l] >> sh);
                    if l + 1 < n {
                        v |= sv[l + 1] << (64 - sh);
                        u |= su[l + 1] << (64 - sh);
                    }
                    rv[i] = v;
                    ru[i] = u;
                }
            }
            r.mask();
            return r;
        }
        for i in 0..width {
            // Saturating: a dynamic offset taken from a wide value can be near i64::MAX.
            let src = lsb.saturating_add(i as i64);
            let b = if src < 0 {
                Bit::X
            } else {
                self.bit(src.min(u32::MAX as i64) as u32)
            };
            r.set_bit(i, b);
        }
        r
    }
    /// Is `self.sel(lsb, other.width())` equal to `other`? Builds nothing.
    pub fn sel_eq(&self, lsb: i64, other: &BitVec) -> bool {
        let width = other.w;
        if width > 0 && lsb >= 0 && lsb as u64 + width as u64 <= self.w as u64 {
            let (s, sh) = ((lsb / 64) as usize, (lsb % 64) as u32);
            let (sv, su) = (self.val.as_slice(), self.unk.as_slice());
            let (ov, ou) = (other.val.as_slice(), other.unk.as_slice());
            let n = ov.len();
            let rem = width % 64;
            let nl = sv.len();
            for i in 0..n {
                let m = if i + 1 == n && rem != 0 {
                    (1u64 << rem) - 1
                } else {
                    !0
                };
                // the 64 bits of `self` starting at bit `lsb + 64 * i`
                let (mut v, mut u) = (sv[s + i] >> sh, su[s + i] >> sh);
                if sh > 0 && s + i + 1 < nl {
                    v |= sv[s + i + 1] << (64 - sh);
                    u |= su[s + i + 1] << (64 - sh);
                }
                if (v ^ ov[i]) & m != 0 || (u ^ ou[i]) & m != 0 {
                    return false;
                }
            }
            return true;
        }
        (0..width).all(|i| {
            let src = lsb.saturating_add(i as i64);
            let b = if src < 0 {
                Bit::X
            } else {
                self.bit(src.min(u32::MAX as i64) as u32)
            };
            b == other.bit(i)
        })
    }

    /// `*dst = self.sel(lsb, dst.width())`, reusing `dst`'s storage.
    pub fn sel_into(&self, lsb: i64, dst: &mut BitVec) {
        let width = dst.w;
        if width > 0 && lsb >= 0 && lsb as u64 + width as u64 <= self.w as u64 {
            // In range: the limb-wise shifted copy of `sel`, into `dst`'s own storage.
            let lsb = lsb as usize;
            let n = self.val.len();
            for i in 0..dst.val.len() {
                let o = lsb + 64 * i;
                let (l, sh) = (o / 64, (o % 64) as u32);
                let mut v = self.val[l] >> sh;
                let mut u = self.unk[l] >> sh;
                if sh > 0 && l + 1 < n {
                    v |= self.val[l + 1] << (64 - sh);
                    u |= self.unk[l + 1] << (64 - sh);
                }
                dst.val[i] = v;
                dst.unk[i] = u;
            }
            dst.mask();
        } else {
            *dst = self.sel(lsb, width);
        }
    }
    /// Overwrite bits `[lsb +: src.width()]` with `src`; out-of-range bits are dropped.
    pub fn set_slice(&mut self, lsb: i64, src: &BitVec) {
        if src.w > 0 && lsb >= 0 && lsb as u64 + src.w as u64 <= self.w as u64 {
            // In range: limb-wise masked merge of every source limb.
            let lsb = lsb as usize;
            for i in 0..src.val.len() {
                let bits = (src.w as usize - 64 * i).min(64);
                let m = if bits == 64 {
                    !0u64
                } else {
                    (1u64 << bits) - 1
                };
                let (sv, su) = (src.val[i] & m, src.unk[i] & m);
                let p = lsb + 64 * i;
                let (l, sh) = (p / 64, (p % 64) as u32);
                self.val[l] = (self.val[l] & !(m << sh)) | (sv << sh);
                self.unk[l] = (self.unk[l] & !(m << sh)) | (su << sh);
                if sh > 0 && sh as usize + bits > 64 {
                    let (mh, vh, uh) = (m >> (64 - sh), sv >> (64 - sh), su >> (64 - sh));
                    self.val[l + 1] = (self.val[l + 1] & !mh) | vh;
                    self.unk[l + 1] = (self.unk[l + 1] & !mh) | uh;
                }
            }
            return;
        }
        for i in 0..src.w {
            let d = lsb.saturating_add(i as i64);
            if d >= 0 && d < self.w as i64 {
                self.set_bit(d as u32, src.bit(i));
            }
        }
    }
    /// Bit by bit (all four states kept): `held` where `mask` is 1, `self` elsewhere (the forced
    /// bits of a partly forced variable are put back after a write).
    pub fn merge_masked(&self, held: &BitVec, mask: &BitVec) -> BitVec {
        let mut r = self.clone();
        for i in 0..r.val.len() {
            let m = mask.val.get(i).copied().unwrap_or(0);
            let (hv, hu) = (
                held.val.get(i).copied().unwrap_or(0),
                held.unk.get(i).copied().unwrap_or(0),
            );
            r.val[i] = (r.val[i] & !m) | (hv & m);
            r.unk[i] = (r.unk[i] & !m) | (hu & m);
        }
        r.mask();
        r
    }
    /// `self & !other` on the value plane (masks).
    pub fn and_not_mask(&self, other: &BitVec) -> BitVec {
        let mut r = self.clone();
        for i in 0..r.val.len() {
            r.val[i] &= !other.val.get(i).copied().unwrap_or(0);
            r.unk[i] = 0;
        }
        r.mask();
        r
    }
    /// `self | other` on the value plane (masks).
    pub fn or_mask(&self, other: &BitVec) -> BitVec {
        let mut r = self.clone();
        for i in 0..r.val.len() {
            r.val[i] |= other.val.get(i).copied().unwrap_or(0);
            r.unk[i] = 0;
        }
        r.mask();
        r
    }
    /// `{parts...}`, first element most significant.
    pub fn concat(parts: &[&BitVec]) -> BitVec {
        let w: u32 = parts.iter().map(|p| p.w).sum();
        let mut r = BitVec::zero(w);
        let mut at = 0i64;
        for p in parts.iter().rev() {
            r.set_slice(at, p);
            at += p.w as i64;
        }
        r
    }
    /// `{n{self}}`.
    pub fn repl(&self, n: u32) -> BitVec {
        let mut r = BitVec::zero(self.w * n);
        for k in 0..n {
            r.set_slice((k * self.w) as i64, self);
        }
        r
    }

    // ---- bitwise ------------------------------------------------------------------------

    /// `~a`: Z reads as X.
    pub fn not(&self) -> BitVec {
        let mut r = self.clone();
        for i in 0..r.val.len() {
            r.val[i] = !self.val[i] | self.unk[i];
            r.val[i] &= !self.unk[i];
        }
        r.mask();
        r
    }
    fn zip(&self, o: &BitVec, f: impl Fn(u64, u64, u64, u64) -> (u64, u64)) -> BitVec {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        let mut r = BitVec::zero(w);
        for i in 0..r.val.len() {
            let (v, u) = f(a.val[i], a.unk[i], b.val[i], b.unk[i]);
            r.val[i] = v & !u;
            r.unk[i] = u;
        }
        r.mask();
        r
    }
    pub fn and(&self, o: &BitVec) -> BitVec {
        self.zip(o, |av, au, bv, bu| {
            let a0 = !av & !au;
            let b0 = !bv & !bu;
            let one = av & !au & bv & !bu;
            let zero = a0 | b0;
            (one, !(one | zero))
        })
    }
    pub fn or(&self, o: &BitVec) -> BitVec {
        self.zip(o, |av, au, bv, bu| {
            let one = (av & !au) | (bv & !bu);
            let zero = !av & !au & !bv & !bu;
            (one, !(one | zero))
        })
    }
    pub fn xor(&self, o: &BitVec) -> BitVec {
        self.zip(o, |av, au, bv, bu| {
            let u = au | bu;
            (av ^ bv, u)
        })
    }
    pub fn xnor(&self, o: &BitVec) -> BitVec {
        self.xor(o).not()
    }

    // ---- reductions and logic -----------------------------------------------------------

    fn any_one(&self) -> bool {
        self.val.iter().zip(&self.unk).any(|(&v, &u)| v & !u != 0)
    }
    fn all_known_ones(&self) -> bool {
        let n = self.val.len();
        for i in 0..n {
            let full = if i == n - 1 && !self.w.is_multiple_of(64) {
                (1u64 << (self.w % 64)) - 1
            } else {
                !0
            };
            if self.w == 0 {
                return true;
            }
            if self.val[i] & !self.unk[i] != full {
                return false;
            }
        }
        true
    }
    fn any_zero_bit(&self) -> bool {
        let n = self.val.len();
        for i in 0..n {
            let full = if i == n - 1 && !self.w.is_multiple_of(64) {
                (1u64 << (self.w % 64)) - 1
            } else {
                !0
            };
            if self.w > 0 && (!self.val[i] & !self.unk[i]) & full != 0 {
                return true;
            }
        }
        false
    }
    fn bit1(b: Bit) -> BitVec {
        let mut r = BitVec::zero(1);
        r.set_bit(0, b);
        r
    }
    /// Truth value of the vector: One if any bit is 1, Zero if all bits are 0, else X.
    pub fn truth(&self) -> Bit {
        if self.any_one() {
            Bit::One
        } else if self.has_unknown() {
            Bit::X
        } else {
            Bit::Zero
        }
    }
    /// `&a`
    pub fn red_and(&self) -> BitVec {
        Self::bit1(if self.any_zero_bit() {
            Bit::Zero
        } else if self.has_unknown() {
            Bit::X
        } else {
            Bit::One
        })
    }
    /// `|a`
    pub fn red_or(&self) -> BitVec {
        Self::bit1(self.truth())
    }
    /// `^a`
    pub fn red_xor(&self) -> BitVec {
        if self.has_unknown() {
            return Self::bit1(Bit::X);
        }
        let ones: u32 = self.val.iter().map(|l| l.count_ones()).sum();
        Self::bit1(if !ones.is_multiple_of(2) {
            Bit::One
        } else {
            Bit::Zero
        })
    }
    /// `!a`
    pub fn log_not(&self) -> BitVec {
        Self::bit1(match self.truth() {
            Bit::One => Bit::Zero,
            Bit::Zero => Bit::One,
            _ => Bit::X,
        })
    }
    /// `a && b`
    pub fn log_and(&self, o: &BitVec) -> BitVec {
        let (a, b) = (self.truth(), o.truth());
        Self::bit1(match (a, b) {
            (Bit::Zero, _) | (_, Bit::Zero) => Bit::Zero,
            (Bit::One, Bit::One) => Bit::One,
            _ => Bit::X,
        })
    }
    /// `a || b`
    pub fn log_or(&self, o: &BitVec) -> BitVec {
        let (a, b) = (self.truth(), o.truth());
        Self::bit1(match (a, b) {
            (Bit::One, _) | (_, Bit::One) => Bit::One,
            (Bit::Zero, Bit::Zero) => Bit::Zero,
            _ => Bit::X,
        })
    }
    /// `a -> b`
    pub fn log_if(&self, o: &BitVec) -> BitVec {
        self.log_not().log_or(o)
    }
    /// `a <-> b`
    pub fn log_eq(&self, o: &BitVec) -> BitVec {
        self.log_if(o).log_and(&o.log_if(self))
    }

    // ---- comparison ---------------------------------------------------------------------

    /// `a == b`: 0 on a known mismatch, else X if any unknown, else 1.
    pub fn eq(&self, o: &BitVec) -> BitVec {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        let mut unknown = false;
        for i in 0..a.val.len() {
            let known = !a.unk[i] & !b.unk[i];
            if (a.val[i] ^ b.val[i]) & known != 0 {
                return Self::bit1(Bit::Zero);
            }
            if a.unk[i] | b.unk[i] != 0 {
                unknown = true;
            }
        }
        Self::bit1(if unknown { Bit::X } else { Bit::One })
    }
    pub fn neq(&self, o: &BitVec) -> BitVec {
        self.eq(o).log_not()
    }
    /// `a === b`: exact four-state equality (the shorter operand is zero-extended).
    pub fn case_eq(&self, o: &BitVec) -> BitVec {
        let w = self.w.max(o.w);
        Self::bit1(if self.resize(w) == o.resize(w) {
            Bit::One
        } else {
            Bit::Zero
        })
    }
    pub fn case_neq(&self, o: &BitVec) -> BitVec {
        self.case_eq(o).log_not()
    }
    /// `a ==? b`: X/Z bits of `b` are wildcards; an X/Z bit of `a` against a known bit of `b`
    /// gives X unless a known mismatch yields 0.
    pub fn wild_eq(&self, o: &BitVec) -> BitVec {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        // As for `==` (11.4.6: "compared as for the logical equality"): one known mismatch anywhere
        // gives 0 whatever the other bits are; otherwise an X/Z left bit against a non-wildcard gives X.
        let mut ambiguous = false;
        for i in 0..w {
            let (x, y) = (a.bit(i), b.bit(i));
            if y.is_unknown() {
                continue;
            }
            if x.is_unknown() {
                ambiguous = true;
            } else if x != y {
                return Self::bit1(Bit::Zero);
            }
        }
        Self::bit1(if ambiguous { Bit::X } else { Bit::One })
    }
    pub fn wild_neq(&self, o: &BitVec) -> BitVec {
        self.wild_eq(o).log_not()
    }
    /// Casez-style match: Z (and `?`) in either operand is a wildcard.
    pub fn casez_match(&self, o: &BitVec) -> bool {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        (0..w).all(|i| {
            let (x, y) = (a.bit(i), b.bit(i));
            x == Bit::Z || y == Bit::Z || x == y
        })
    }
    /// Casex-style match: X and Z in either operand are wildcards.
    pub fn casex_match(&self, o: &BitVec) -> bool {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        (0..w).all(|i| {
            let (x, y) = (a.bit(i), b.bit(i));
            x.is_unknown() || y.is_unknown() || x == y
        })
    }

    fn ucmp(&self, o: &BitVec) -> Ordering {
        if self.w == o.w {
            // equal widths (the long division compares every step): no copies
            for i in (0..self.val.len()).rev() {
                match self.val[i].cmp(&o.val[i]) {
                    Ordering::Equal => {}
                    x => return x,
                }
            }
            return Ordering::Equal;
        }
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        for i in (0..a.val.len()).rev() {
            match a.val[i].cmp(&b.val[i]) {
                Ordering::Equal => {}
                x => return x,
            }
        }
        Ordering::Equal
    }
    fn is_neg(&self) -> bool {
        self.w > 0 && self.bit(self.w - 1) == Bit::One
    }
    /// Known-value comparison honouring signedness; `None` when either has an unknown bit.
    pub fn cmp_known(&self, o: &BitVec, signed: bool) -> Option<Ordering> {
        if self.has_unknown() || o.has_unknown() {
            return None;
        }
        if signed {
            let w = self.w.max(o.w);
            let (a, b) = (self.sext(w), o.sext(w));
            match (a.is_neg(), b.is_neg()) {
                (true, false) => return Some(Ordering::Less),
                (false, true) => return Some(Ordering::Greater),
                _ => {}
            }
            return Some(a.ucmp(&b));
        }
        Some(self.ucmp(o))
    }
    fn rel(&self, o: &BitVec, signed: bool, f: impl Fn(Ordering) -> bool) -> BitVec {
        match self.cmp_known(o, signed) {
            None => Self::bit1(Bit::X),
            Some(c) => Self::bit1(if f(c) { Bit::One } else { Bit::Zero }),
        }
    }
    pub fn lt(&self, o: &BitVec, signed: bool) -> BitVec {
        self.rel(o, signed, |c| c == Ordering::Less)
    }
    pub fn le(&self, o: &BitVec, signed: bool) -> BitVec {
        self.rel(o, signed, |c| c != Ordering::Greater)
    }
    pub fn gt(&self, o: &BitVec, signed: bool) -> BitVec {
        self.rel(o, signed, |c| c == Ordering::Greater)
    }
    pub fn ge(&self, o: &BitVec, signed: bool) -> BitVec {
        self.rel(o, signed, |c| c != Ordering::Less)
    }

    // ---- arithmetic ---------------------------------------------------------------------

    fn add_raw(&self, o: &BitVec) -> BitVec {
        let mut r = BitVec::zero(self.w);
        let mut c = 0u64;
        for i in 0..r.val.len() {
            let (s1, c1) = self.val[i].overflowing_add(o.val.get(i).copied().unwrap_or(0));
            let (s2, c2) = s1.overflowing_add(c);
            r.val[i] = s2;
            c = (c1 | c2) as u64;
        }
        r.mask();
        r
    }
    fn neg_raw(&self) -> BitVec {
        let mut n = self.clone();
        for l in n.val.iter_mut() {
            *l = !*l;
        }
        n.mask();
        n.add_raw(&BitVec::from_u64(self.w, 1))
    }
    /// Result width is the wider operand; any unknown operand bit makes every bit X.
    pub fn add(&self, o: &BitVec) -> BitVec {
        let w = self.w.max(o.w);
        if self.has_unknown() || o.has_unknown() {
            return BitVec::all_x(w);
        }
        self.resize(w).add_raw(&o.resize(w))
    }
    pub fn sub(&self, o: &BitVec) -> BitVec {
        let w = self.w.max(o.w);
        if self.has_unknown() || o.has_unknown() {
            return BitVec::all_x(w);
        }
        self.resize(w).add_raw(&o.resize(w).neg_raw())
    }
    /// `-a`
    pub fn neg(&self) -> BitVec {
        if self.has_unknown() {
            return BitVec::all_x(self.w);
        }
        self.neg_raw()
    }
    /// Product truncated to the wider operand (identical for signed and unsigned).
    pub fn mul(&self, o: &BitVec) -> BitVec {
        let w = self.w.max(o.w);
        if self.has_unknown() || o.has_unknown() {
            return BitVec::all_x(w);
        }
        let (a, b) = (self.resize(w), o.resize(w));
        let mut r = BitVec::zero(w);
        let n = r.val.len();
        for i in 0..n {
            let mut carry = 0u128;
            for j in 0..n - i {
                let t = a.val[i] as u128 * b.val[j] as u128 + r.val[i + j] as u128 + carry;
                r.val[i + j] = t as u64;
                carry = t >> 64;
            }
        }
        r.mask();
        r
    }
    /// Unsigned long division of known vectors of equal width: (quotient, remainder).
    fn udivrem(a: &BitVec, b: &BitVec) -> (BitVec, BitVec) {
        let w = a.w;
        let mut q = BitVec::zero(w);
        let mut rem = BitVec::zero(w + 1);
        let bb = b.resize(w + 1);
        for i in (0..w).rev() {
            // rem = rem << 1 | a[i]
            let mut carry = (a.val[(i / 64) as usize] >> (i % 64)) & 1;
            for l in rem.val.iter_mut() {
                let nc = *l >> 63;
                *l = (*l << 1) | carry;
                carry = nc;
            }
            rem.mask();
            if rem.ucmp(&bb) != Ordering::Less {
                rem = rem.sub_known(&bb);
                q.val[(i / 64) as usize] |= 1 << (i % 64);
            }
        }
        (q, rem.resize(w))
    }
    fn sub_known(&self, o: &BitVec) -> BitVec {
        self.add_raw(&o.neg_raw())
    }
    fn divmod(&self, o: &BitVec, signed: bool, want_rem: bool) -> BitVec {
        let w = self.w.max(o.w);
        if self.has_unknown() || o.has_unknown() || o.is_zero_ext(w) {
            return BitVec::all_x(w);
        }
        let (a, b) = if signed {
            (self.sext(w), o.sext(w))
        } else {
            (self.resize(w), o.resize(w))
        };
        if (1..=128).contains(&w) {
            // known operands of at most 128 bits: one machine division (the long division below is bit-serial,
            // thousands of instructions per `%` of a testbench counter)
            let get = |x: &BitVec| -> u128 {
                let v = x.val_plane();
                u128::from(v[0]) | (u128::from(v.get(1).copied().unwrap_or(0)) << 64)
            };
            let (x, y) = (get(&a), get(&b));
            let r: u128 = if signed {
                let sh = 128 - w;
                let (sx, sy) = (((x << sh) as i128) >> sh, ((y << sh) as i128) >> sh);
                (if want_rem {
                    sx.wrapping_rem(sy)
                } else {
                    sx.wrapping_div(sy)
                }) as u128
            } else if want_rem {
                x % y
            } else {
                x / y
            };
            return BitVec::from_planes(w, &[r as u64, (r >> 64) as u64], &[0, 0]);
        }
        Self::divmod_long(a, b, w, signed, want_rem)
    }
    /// The bit-serial division of known operands of width `w` (the reference of the machine-division fast path).
    fn divmod_long(a: BitVec, b: BitVec, w: u32, signed: bool, want_rem: bool) -> BitVec {
        let _ = w;
        let (an, bn) = (signed && a.is_neg(), signed && b.is_neg());
        let ua = if an { a.neg_raw() } else { a };
        let ub = if bn { b.neg_raw() } else { b };
        let (q, r) = Self::udivrem(&ua, &ub);
        if want_rem {
            if an { r.neg_raw() } else { r }
        } else if an != bn {
            q.neg_raw()
        } else {
            q
        }
    }
    fn is_zero_ext(&self, _w: u32) -> bool {
        self.val.iter().all(|&l| l == 0)
    }
    /// `a / b`, truncating toward zero; division by zero is all-X.
    pub fn div(&self, o: &BitVec, signed: bool) -> BitVec {
        self.divmod(o, signed, false)
    }
    /// `a % b`, sign of the dividend; modulus by zero is all-X.
    pub fn rem(&self, o: &BitVec, signed: bool) -> BitVec {
        self.divmod(o, signed, true)
    }
    /// `a ** b` (LRM 11.4.3). `lsigned`/`rsigned` give the operands' signedness.
    pub fn pow(&self, o: &BitVec, lsigned: bool, rsigned: bool) -> BitVec {
        let w = self.w;
        if self.has_unknown() || o.has_unknown() {
            return BitVec::all_x(w);
        }
        if o.is_zero() {
            return BitVec::from_u64(w, 1);
        }
        if rsigned && o.is_neg() {
            if self.is_zero() {
                return BitVec::all_x(w);
            }
            if self.ucmp(&BitVec::from_u64(w, 1)) == Ordering::Equal {
                return BitVec::from_u64(w, 1);
            }
            if lsigned && self.all_known_ones() {
                return if o.bit(0) == Bit::One {
                    BitVec::ones(w)
                } else {
                    BitVec::from_u64(w, 1)
                };
            }
            return BitVec::zero(w);
        }
        if self.is_zero() {
            return BitVec::zero(w);
        }
        let mut out = BitVec::from_u64(w, 1);
        let mut p = self.clone();
        for bit in 0..o.w {
            if bit > 0 {
                p = p.mul(&p);
            }
            if o.bit(bit) == Bit::One {
                out = out.mul(&p);
            }
        }
        out
    }

    // ---- shifts -------------------------------------------------------------------------

    /// Shift amount as a count, `None` when unknown, `Some(usize::MAX)` when it does not fit.
    fn amount(o: &BitVec) -> Option<usize> {
        if o.has_unknown() {
            return None;
        }
        if o.val.iter().skip(1).any(|&l| l != 0) || o.val[0] > u32::MAX as u64 {
            return Some(usize::MAX);
        }
        Some(o.val[0] as usize)
    }
    /// `a << n`; unknown `n` gives all-X. The shift amount is unsigned.
    pub fn shl(&self, n: &BitVec) -> BitVec {
        let Some(n) = Self::amount(n) else {
            return BitVec::all_x(self.w);
        };
        let mut r = BitVec::zero(self.w);
        if n < self.w as usize {
            // Limb-wise on both planes (a bit loop costs milliseconds on a wide matrix).
            let (ws, bs) = (n / 64, (n % 64) as u32);
            for i in ws..self.val.len() {
                let s = i - ws;
                let (mut v, mut u) = (self.val[s] << bs, self.unk[s] << bs);
                if bs > 0 && s > 0 {
                    v |= self.val[s - 1] >> (64 - bs);
                    u |= self.unk[s - 1] >> (64 - bs);
                }
                r.val[i] = v;
                r.unk[i] = u;
            }
            r.mask();
        }
        r
    }
    /// `a >> n` (logical).
    pub fn shr(&self, n: &BitVec) -> BitVec {
        let Some(n) = Self::amount(n) else {
            return BitVec::all_x(self.w);
        };
        let mut r = BitVec::zero(self.w);
        if n < self.w as usize {
            let (ws, bs) = (n / 64, (n % 64) as u32);
            let len = self.val.len();
            for i in 0..len - ws {
                let s = i + ws;
                let (mut v, mut u) = (self.val[s] >> bs, self.unk[s] >> bs);
                if bs > 0 && s + 1 < len {
                    v |= self.val[s + 1] << (64 - bs);
                    u |= self.unk[s + 1] << (64 - bs);
                }
                r.val[i] = v;
                r.unk[i] = u;
            }
            r.mask();
        }
        r
    }
    /// `a >>> n` replicating the MSB (also X/Z); the caller passes `signed` as the operand's
    /// signedness; an unsigned operand shifts logically.
    pub fn shrs(&self, n: &BitVec, signed: bool) -> BitVec {
        if !signed {
            return self.shr(n);
        }
        let Some(n) = Self::amount(n) else {
            return BitVec::all_x(self.w);
        };
        let fill = self.msb();
        let mut r = BitVec::splat(self.w, fill);
        if n < self.w as usize {
            r.set_slice(0, &self.sel(n as i64, self.w - n as u32));
            for i in (self.w - n as u32)..self.w {
                r.set_bit(i, fill);
            }
        }
        r
    }

    // ---- misc ---------------------------------------------------------------------------

    /// Bufif1: `en` is one bit; where it is not 1 the output is Z.
    pub fn buf_if1(&self, en: &BitVec) -> BitVec {
        match en.bit(0) {
            Bit::One => self.clone(),
            _ => BitVec::all_z(self.w),
        }
    }
    /// `$countones`: bits that are 1.
    pub fn count_ones(&self) -> u32 {
        self.val
            .iter()
            .zip(&self.unk)
            .map(|(&v, &u)| (v & !u).count_ones())
            .sum()
    }
    /// `$countbits`: the bits equal to one of the control values in `set` (bit 0 `'0`, bit 1
    /// `'1`, bit 2 `'x`, bit 3 `'z`).
    pub fn count_bits(&self, set: u8) -> u32 {
        (0..self.w)
            .filter(|&i| {
                let b = match self.bit(i) {
                    Bit::Zero => 0,
                    Bit::One => 1,
                    Bit::X => 2,
                    Bit::Z => 3,
                };
                set >> b & 1 != 0
            })
            .count() as u32
    }
    /// `$onehot`: exactly one bit is 1.
    pub fn onehot(&self) -> bool {
        self.count_ones() == 1
    }
    /// `$onehot0`: at most one bit is 1.
    pub fn onehot0(&self) -> bool {
        self.count_ones() <= 1
    }
    /// `$clog2` of the unsigned value; all-X when it has unknown bits.
    pub fn clog2(&self) -> BitVec {
        if self.has_unknown() {
            return BitVec::all_x(32);
        }
        let mut msb = 0u32;
        let mut pop = 0u32;
        for i in 0..self.w {
            if self.bit(i) == Bit::One {
                msb = i + 1;
                pop += 1;
            }
        }
        BitVec::from_u64(
            32,
            if pop <= 1 { msb.saturating_sub(1) } else { msb } as u64,
        )
    }
    /// Bits of the value plane (unknowns as in `Z=1`), for use as an unsigned index.
    pub fn to_index(&self) -> Option<i64> {
        self.to_u64().and_then(|v| i64::try_from(v).ok())
    }
    /// Signed value when known and it fits an `i64`.
    pub fn to_i64(&self, signed: bool) -> Option<i64> {
        if self.has_unknown() {
            return None;
        }
        if signed && self.is_neg() {
            let m = self.neg_raw();
            let mag = m.to_u64()?;
            return if mag <= 1 << 63 {
                Some((mag as i64).wrapping_neg())
            } else {
                None
            };
        }
        self.to_u64().and_then(|v| i64::try_from(v).ok())
    }
}

impl std::fmt::Display for BitVec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}'b{}", self.w, self.to_bit_string())
    }
}

#[cfg(test)]
mod sel_tests {
    use super::*;

    fn pattern(w: u32, seed: u64) -> BitVec {
        let mut v = BitVec::zero(w);
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        for i in 0..w {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            v.set_bit(
                i,
                match x % 7 {
                    0 => Bit::X,
                    1 => Bit::Z,
                    2 | 3 => Bit::One,
                    _ => Bit::Zero,
                },
            );
        }
        v
    }

    /// `sel_eq` and `sel_into` agree with `sel` for aligned, unaligned and out-of-range selects.
    #[test]
    fn sel_eq_and_into_match_sel() {
        for (w, seed) in [(5, 1), (64, 2), (130, 3), (300, 4)] {
            let a = pattern(w, seed);
            let b = pattern(w, seed + 10);
            for lsb in [-3i64, 0, 1, 7, 64, 65, 128, w as i64 - 3, w as i64] {
                for width in [1u32, 3, 63, 64, 65, 130] {
                    let s = a.sel(lsb, width);
                    assert!(a.sel_eq(lsb, &s), "w={w} lsb={lsb} width={width}");
                    let other = b.sel(lsb, width);
                    assert_eq!(
                        a.sel_eq(lsb, &other),
                        s == other,
                        "w={w} lsb={lsb} width={width}"
                    );
                    let mut d = BitVec::zero(width);
                    a.sel_into(lsb, &mut d);
                    assert_eq!(d, s, "w={w} lsb={lsb} width={width}");
                }
            }
        }
    }

    /// `sel` and `set_slice` agree with the bit-by-bit definition for every alignment, in range
    /// and partly out of range.
    #[test]
    fn sel_and_set_slice_match_bitwise() {
        for (w, ext) in [
            (1u32, 70u32),
            (5, 5),
            (5, 64),
            (63, 65),
            (64, 130),
            (70, 200),
            (130, 131),
        ] {
            for b in [Bit::Zero, Bit::One, Bit::X, Bit::Z] {
                let mut a = pattern(w, 11);
                a.set_bit(w - 1, b);
                let got = a.sext(ext);
                for i in 0..ext {
                    let want = if i < w { a.bit(i) } else { b };
                    assert_eq!(got.bit(i), want, "sext {w}->{ext} bit {i} msb {b:?}");
                }
            }
        }
        for (w, seed) in [(1, 5), (5, 1), (64, 2), (65, 6), (130, 3), (300, 4)] {
            let a = pattern(w, seed);
            for lsb in [
                -70i64,
                -3,
                0,
                1,
                7,
                63,
                64,
                65,
                100,
                w as i64 - 3,
                w as i64,
                w as i64 + 5,
            ] {
                for width in [1u32, 2, 3, 63, 64, 65, 127, 128, 130, 200] {
                    let mut want = BitVec::zero(width);
                    for i in 0..width {
                        let src = lsb + i as i64;
                        want.set_bit(i, if src < 0 { Bit::X } else { a.bit(src as u32) });
                    }
                    assert_eq!(a.sel(lsb, width), want, "sel w={w} lsb={lsb} width={width}");
                    let src = pattern(width, seed + 99);
                    let mut got = a.clone();
                    got.set_slice(lsb, &src);
                    let mut exp = a.clone();
                    for i in 0..width {
                        let d = lsb + i as i64;
                        if d >= 0 && d < w as i64 {
                            exp.set_bit(d as u32, src.bit(i));
                        }
                    }
                    assert_eq!(got, exp, "set_slice w={w} lsb={lsb} width={width}");
                }
            }
        }
    }

    #[test]
    fn machine_division_matches_the_long_division() {
        let mut st: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            st ^= st << 13;
            st ^= st >> 7;
            st ^= st << 17;
            st
        };
        let mut n = 0;
        for &w in &[1u32, 2, 3, 7, 8, 9, 31, 32, 33, 63, 64, 65, 100, 127, 128] {
            for _ in 0..400 {
                let (mut wa, mut wb) = (w, w);
                // unequal widths too (the result is as wide as the wider operand)
                match next() % 4 {
                    0 if w > 1 => wa = 1 + (next() % u64::from(w - 1)) as u32,
                    1 if w > 1 => wb = 1 + (next() % u64::from(w - 1)) as u32,
                    _ => {}
                }
                let mk = |w: u32, r: u64, r2: u64| {
                    let (lo, hi) = (r, r2);
                    // small values often, so quotients and remainders are not always 0
                    let (lo, hi) = match r % 4 {
                        0 => (lo & 0xff, 0),
                        1 => (lo, 0),
                        _ => (lo, hi),
                    };
                    BitVec::from_planes(w, &[lo, hi], &[0, 0])
                };
                let (a, b) = (mk(wa, next(), next()), mk(wb, next(), next()));
                for signed in [false, true] {
                    for want_rem in [false, true] {
                        let ww = a.w.max(b.w);
                        let want = if b.is_zero_ext(ww) {
                            BitVec::all_x(ww)
                        } else {
                            let (x, y) = if signed {
                                (a.sext(ww), b.sext(ww))
                            } else {
                                (a.resize(ww), b.resize(ww))
                            };
                            BitVec::divmod_long(x, y, ww, signed, want_rem)
                        };
                        assert_eq!(
                            a.divmod(&b, signed, want_rem),
                            want,
                            "w={wa}/{wb} signed={signed} rem={want_rem} a={a:?} b={b:?}"
                        );
                        n += 1;
                    }
                }
            }
        }
        assert!(n > 20_000);
    }
}
