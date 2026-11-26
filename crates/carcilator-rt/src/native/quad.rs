// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Two-plane (value, unknown) four-state values of at most 128 bits held in registers.
//!
//! [`Q`] is a `Copy` counterpart of [`BitVec`] for the generated code of the typed emitter
//! (`carc-codegen-native` `fast.rs`): per bit `(v, u)`: `(0,0)` is 0, `(1,0)` is 1, `(0,1)` is X,
//! `(1,1)` is Z; bits at and above the width are zero in both planes. Every operation here equals
//! the corresponding [`ops`] function on [`BitVec`] bit for bit (including the canonical form of
//! the unknown bits: bitwise operators turn Z into X, a resize keeps Z); `tests/quad_diff.rs`
//! compares them over random four-state operands. Operations that are not worth a register
//! version (division, modulus, power) convert to [`BitVec`] and back, so they are exact too.

use super::bitvec::{Bit, BitVec};
use super::ops::{self, Bop, Uop};

/// A four-state value of `w <= 128` bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Q {
    pub w: u32,
    pub v: u128,
    pub u: u128,
}

/// Mask of the low `w` bits.
#[inline(always)]
const fn mk(w: u32) -> u128 {
    if w >= 128 { !0 } else { (1u128 << w) - 1 }
}

/// `x << n`, zero when `n` is 128 or more.
#[inline(always)]
const fn shl_z(x: u128, n: u32) -> u128 {
    if n >= 128 { 0 } else { x << n }
}

impl Q {
    /// From planes; bits at and above `w` are dropped.
    #[inline(always)]
    pub const fn new(w: u32, v: u128, u: u128) -> Q {
        let m = mk(w);
        Q {
            w,
            v: v & m,
            u: u & m,
        }
    }
    /// A known value.
    #[inline(always)]
    pub const fn int(w: u32, x: u128) -> Q {
        Q::new(w, x, 0)
    }
    /// Every bit X.
    #[inline(always)]
    pub const fn all_x(w: u32) -> Q {
        Q { w, v: 0, u: mk(w) }
    }
    #[inline(always)]
    fn bit1(b: Bit) -> Q {
        match b {
            Bit::Zero => Q { w: 1, v: 0, u: 0 },
            Bit::One => Q { w: 1, v: 1, u: 0 },
            _ => Q { w: 1, v: 0, u: 1 },
        }
    }
    /// From a vector of at most 128 bits.
    #[inline]
    pub fn from_bv(b: &BitVec) -> Q {
        let (v, u) = (b.val_plane(), b.unk_plane());
        let hi = |p: &[u64]| p.get(1).copied().unwrap_or(0) as u128;
        Q {
            w: b.width(),
            v: v[0] as u128 | (hi(v) << 64),
            u: u[0] as u128 | (hi(u) << 64),
        }
    }
    /// As a vector.
    #[inline]
    pub fn to_bv(self) -> BitVec {
        BitVec::from_planes(
            self.w,
            &[self.v as u64, (self.v >> 64) as u64],
            &[self.u as u64, (self.u >> 64) as u64],
        )
    }
    /// The value of a two-state type of width `w`: truncated or zero-extended, X/Z read as 0
    /// (`ops::fit` with `four_state = false`).
    #[inline(always)]
    pub const fn to_int(self, w: u32) -> u128 {
        (self.v & !self.u) & mk(w)
    }
    /// `ops::fit`.
    #[inline(always)]
    pub fn fit(self, w: u32, four: bool) -> Q {
        let r = self.resize(w);
        if !four && r.u != 0 {
            Q {
                w,
                v: r.v & !r.u,
                u: 0,
            }
        } else {
            r
        }
    }
    /// Truncate or zero-extend.
    #[inline(always)]
    pub const fn resize(self, w: u32) -> Q {
        Q::new(w, self.v, self.u)
    }
    /// `BitVec::sext`: extend repeating the MSB (also X and Z).
    #[inline(always)]
    pub const fn sext(self, w: u32) -> Q {
        if w > self.w && self.w > 0 {
            let m = self.w - 1;
            let extra = mk(w) & !mk(self.w);
            let (fv, fu) = ((self.v >> m) & 1, (self.u >> m) & 1);
            Q {
                w,
                v: self.v | if fv == 1 { extra } else { 0 },
                u: self.u | if fu == 1 { extra } else { 0 },
            }
        } else {
            self.resize(w)
        }
    }
    #[inline(always)]
    pub const fn extend(self, w: u32, signed: bool) -> Q {
        if signed { self.sext(w) } else { self.resize(w) }
    }
    /// Bit `i`; out of range reads X.
    pub fn bit(self, i: u32) -> Bit {
        if i >= self.w {
            return Bit::X;
        }
        match ((self.v >> i) & 1, (self.u >> i) & 1) {
            (0, 0) => Bit::Zero,
            (1, 0) => Bit::One,
            (0, _) => Bit::X,
            _ => Bit::Z,
        }
    }
    /// Any X or Z bit.
    #[inline(always)]
    pub const fn has_unknown(self) -> bool {
        self.u != 0
    }
    /// `BitVec::truth`: One if any bit is 1, Zero if all bits are 0, else X.
    #[inline(always)]
    pub fn truth(self) -> Bit {
        if self.v & !self.u != 0 {
            Bit::One
        } else if self.u != 0 {
            Bit::X
        } else {
            Bit::Zero
        }
    }
    /// Does a branch on this value take the true side (`truth() == One`)?
    #[inline(always)]
    pub const fn is_one(self) -> bool {
        self.v & !self.u != 0
    }

    // ---- unary ----------------------------------------------------------------------------

    #[inline(always)]
    pub const fn not(self) -> Q {
        Q {
            w: self.w,
            v: !self.v & !self.u & mk(self.w),
            u: self.u,
        }
    }
    #[inline(always)]
    fn neg(self) -> Q {
        if self.u != 0 {
            Q::all_x(self.w)
        } else {
            Q::new(self.w, (!self.v).wrapping_add(1), 0)
        }
    }
    #[inline(always)]
    fn red_and(self) -> Q {
        let any_zero = self.w > 0 && (!self.v & !self.u) & mk(self.w) != 0;
        Q::bit1(if any_zero {
            Bit::Zero
        } else if self.u != 0 {
            Bit::X
        } else {
            Bit::One
        })
    }
    #[inline(always)]
    fn red_xor(self) -> Q {
        if self.u != 0 {
            return Q::bit1(Bit::X);
        }
        Q::bit1(if self.v.count_ones() % 2 == 1 {
            Bit::One
        } else {
            Bit::Zero
        })
    }
    #[inline(always)]
    fn log_not(self) -> Q {
        Q::bit1(match self.truth() {
            Bit::One => Bit::Zero,
            Bit::Zero => Bit::One,
            _ => Bit::X,
        })
    }
    /// `ops::un`.
    #[inline(always)]
    pub fn un(op: Uop, a: Q, w: u32, four: bool) -> Q {
        let r = match op {
            Uop::Neg => a.neg(),
            Uop::Not => a.not(),
            Uop::RedAnd => a.red_and(),
            Uop::RedOr => Q::bit1(a.truth()),
            Uop::RedXor => a.red_xor(),
            Uop::RedNand => a.red_and().not(),
            Uop::RedNor => Q::bit1(a.truth()).not(),
            Uop::RedXnor => a.red_xor().not(),
            Uop::LogNot => a.log_not(),
        };
        r.fit(w, four)
    }

    // ---- binary ---------------------------------------------------------------------------

    #[inline(always)]
    fn and(self, o: Q) -> Q {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        let a0 = !a.v & !a.u;
        let b0 = !b.v & !b.u;
        let one = a.v & !a.u & b.v & !b.u;
        let zero = a0 | b0;
        Q::new(w, one, !(one | zero))
    }
    #[inline(always)]
    fn or(self, o: Q) -> Q {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        let one = (a.v & !a.u) | (b.v & !b.u);
        let zero = !a.v & !a.u & !b.v & !b.u;
        Q::new(w, one, !(one | zero))
    }
    #[inline(always)]
    fn xor(self, o: Q) -> Q {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        let u = a.u | b.u;
        Q::new(w, (a.v ^ b.v) & !u, u)
    }
    #[inline(always)]
    fn eq(self, o: Q) -> Q {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        let known = !a.u & !b.u;
        if (a.v ^ b.v) & known != 0 {
            Q::bit1(Bit::Zero)
        } else if a.u | b.u != 0 {
            Q::bit1(Bit::X)
        } else {
            Q::bit1(Bit::One)
        }
    }
    #[inline(always)]
    fn case_eq(self, o: Q) -> Q {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        Q::bit1(if a == b { Bit::One } else { Bit::Zero })
    }
    fn wild_eq(self, o: Q) -> Q {
        let w = self.w.max(o.w);
        let (a, b) = (self.resize(w), o.resize(w));
        let rel = !b.u & mk(w);
        let bad_x = rel & a.u;
        let bad_d = rel & !a.u & (a.v ^ b.v);
        // one known mismatch anywhere is 0 (as for `==`, 11.4.6); else an X/Z left bit against a non-wildcard is X
        Q::bit1(if bad_d != 0 {
            Bit::Zero
        } else if bad_x != 0 {
            Bit::X
        } else {
            Bit::One
        })
    }
    /// Known-value ordering of two vectors of equal width: -1, 0, 1.
    #[inline(always)]
    fn rel(self, o: Q, signed: bool, f: impl Fn(i8) -> bool) -> Q {
        if self.u != 0 || o.u != 0 {
            return Q::bit1(Bit::X);
        }
        let w = self.w.max(o.w);
        let (a, b) = (self.extend(w, signed), o.extend(w, signed));
        let c = if signed && w > 0 {
            let sh = 128 - w;
            let (x, y) = (((a.v << sh) as i128) >> sh, ((b.v << sh) as i128) >> sh);
            (x > y) as i8 - (x < y) as i8
        } else {
            (a.v > b.v) as i8 - (a.v < b.v) as i8
        };
        Q::bit1(if f(c) { Bit::One } else { Bit::Zero })
    }
    #[inline(always)]
    fn log_and(self, o: Q) -> Q {
        Q::bit1(match (self.truth(), o.truth()) {
            (Bit::Zero, _) | (_, Bit::Zero) => Bit::Zero,
            (Bit::One, Bit::One) => Bit::One,
            _ => Bit::X,
        })
    }
    #[inline(always)]
    fn log_or(self, o: Q) -> Q {
        Q::bit1(match (self.truth(), o.truth()) {
            (Bit::One, _) | (_, Bit::One) => Bit::One,
            (Bit::Zero, Bit::Zero) => Bit::Zero,
            _ => Bit::X,
        })
    }
    /// Shift amount: `None` when unknown, `u32::MAX as usize` when it does not fit.
    #[inline(always)]
    fn amount(o: Q) -> Option<usize> {
        if o.u != 0 {
            None
        } else if o.v > u128::from(u32::MAX) {
            Some(usize::MAX)
        } else {
            Some(o.v as usize)
        }
    }
    #[inline(always)]
    fn shl(self, n: Q) -> Q {
        let Some(n) = Q::amount(n) else {
            return Q::all_x(self.w);
        };
        if n < self.w as usize {
            Q::new(self.w, self.v << n, self.u << n)
        } else {
            Q::new(self.w, 0, 0)
        }
    }
    #[inline(always)]
    fn shr(self, n: Q) -> Q {
        let Some(n) = Q::amount(n) else {
            return Q::all_x(self.w);
        };
        if n < self.w as usize {
            Q::new(self.w, self.v >> n, self.u >> n)
        } else {
            Q::new(self.w, 0, 0)
        }
    }
    #[inline(always)]
    fn shrs(self, n: Q, signed: bool) -> Q {
        if !signed {
            return self.shr(n);
        }
        let Some(n) = Q::amount(n) else {
            return Q::all_x(self.w);
        };
        let (fv, fu) = if self.w == 0 {
            (0, 1)
        } else {
            ((self.v >> (self.w - 1)) & 1, (self.u >> (self.w - 1)) & 1)
        };
        let m = mk(self.w);
        let n = n.min(self.w as usize);
        let low = mk(self.w - n as u32);
        let top = m & !low;
        let (sv, su) = if n >= 128 {
            (0, 0)
        } else {
            (self.v >> n, self.u >> n)
        };
        Q::new(
            self.w,
            (sv & low) | if fv == 1 { top } else { 0 },
            (su & low) | if fu == 1 { top } else { 0 },
        )
    }
    /// `ops::bin`.
    #[inline(always)]
    pub fn bin(op: Bop, a: Q, sa: bool, b: Q, sb: bool, w: u32, four: bool) -> Q {
        let signed = sa && sb;
        let shift_or_pow = matches!(op, Bop::Shl | Bop::Shr | Bop::AShr | Bop::Pow);
        let logical = matches!(op, Bop::LogAnd | Bop::LogOr | Bop::LogImpl | Bop::LogEquiv);
        let (x, y) = if !shift_or_pow && !logical {
            let m = a.w.max(b.w);
            (a.extend(m, sa && signed), b.extend(m, sb && signed))
        } else {
            (a, b)
        };
        let r = match op {
            Bop::Add => {
                let w = x.w.max(y.w);
                if x.u | y.u != 0 {
                    Q::all_x(w)
                } else {
                    Q::new(w, x.v.wrapping_add(y.v), 0)
                }
            }
            Bop::Sub => {
                let w = x.w.max(y.w);
                if x.u | y.u != 0 {
                    Q::all_x(w)
                } else {
                    Q::new(w, x.v.wrapping_sub(y.v), 0)
                }
            }
            Bop::Mul => {
                let w = x.w.max(y.w);
                if x.u | y.u != 0 {
                    Q::all_x(w)
                } else {
                    Q::new(w, x.v.wrapping_mul(y.v), 0)
                }
            }
            Bop::Div | Bop::Mod | Bop::Pow => {
                return Q::from_bv(&ops::bin(op, &a.to_bv(), sa, &b.to_bv(), sb, w, four));
            }
            Bop::And => x.and(y),
            Bop::Or => x.or(y),
            Bop::Xor => x.xor(y),
            Bop::Xnor => x.xor(y).not(),
            Bop::Shl => x.shl(y),
            Bop::Shr => x.shr(y),
            Bop::AShr => x.shrs(y, sa),
            Bop::Eq => x.eq(y),
            Bop::Ne => x.eq(y).log_not(),
            Bop::CaseEq => x.case_eq(y),
            Bop::CaseNe => x.case_eq(y).log_not(),
            Bop::WildEq => x.wild_eq(y),
            Bop::WildNe => x.wild_eq(y).log_not(),
            Bop::Lt => x.rel(y, signed, |c| c < 0),
            Bop::Le => x.rel(y, signed, |c| c <= 0),
            Bop::Gt => x.rel(y, signed, |c| c > 0),
            Bop::Ge => x.rel(y, signed, |c| c >= 0),
            Bop::LogAnd => x.log_and(y),
            Bop::LogOr => x.log_or(y),
            Bop::LogImpl => x.log_not().log_or(y),
            Bop::LogEquiv => {
                let (p, q) = (x.log_not().log_or(y), y.log_not().log_or(x));
                p.log_and(q)
            }
        };
        r.fit(w, four)
    }

    // ---- selection, concatenation, conditional ---------------------------------------------

    /// `BitVec::sel`: bits `[lsb +: width]`; bits outside the source read X.
    #[inline]
    pub fn sel(self, lsb: i64, width: u32) -> Q {
        if width == 0 {
            return Q::new(0, 0, 0);
        }
        if lsb >= 0 && (lsb as u64) + u64::from(width) <= u64::from(self.w) {
            return Q::new(width, self.v >> lsb, self.u >> lsb);
        }
        let (mut v, mut u) = (0u128, 0u128);
        for i in 0..width {
            let src = lsb.saturating_add(i64::from(i));
            let b = if src < 0 {
                Bit::X
            } else {
                self.bit(src.min(i64::from(u32::MAX)) as u32)
            };
            let (bv, bu) = match b {
                Bit::Zero => (0, 0),
                Bit::One => (1, 0),
                Bit::X => (0, 1),
                Bit::Z => (1, 1),
            };
            v |= bv << i;
            u |= bu << i;
        }
        Q::new(width, v, u)
    }
    /// `ops::extract`.
    #[inline]
    pub fn extract(self, lsb: Option<i64>, width: u32, w: u32, four: bool) -> Q {
        match lsb {
            Some(l) => self.sel(l, width).fit(w, four),
            None => Q::all_x(width).fit(w, four),
        }
    }
    /// `BitVec::set_slice` (out-of-range bits are dropped).
    #[inline]
    pub fn set_slice(self, lsb: i64, src: Q) -> Q {
        if src.w == 0 {
            return self;
        }
        if lsb >= 0 && (lsb as u64) + u64::from(src.w) <= u64::from(self.w) {
            let m = mk(src.w) << lsb;
            return Q {
                w: self.w,
                v: (self.v & !m) | (src.v << lsb),
                u: (self.u & !m) | (src.u << lsb),
            };
        }
        let (mut v, mut u) = (self.v, self.u);
        for i in 0..src.w {
            let d = lsb.saturating_add(i64::from(i));
            if d >= 0 && d < i64::from(self.w) {
                let m = 1u128 << d;
                v = (v & !m) | (((src.v >> i) & 1) << d);
                u = (u & !m) | (((src.u >> i) & 1) << d);
            }
        }
        Q { w: self.w, v, u }
    }
    /// `ops::concat`: the first part is the most significant.
    #[inline]
    pub fn concat(parts: &[Q], w: u32, four: bool) -> Q {
        let (mut v, mut u, mut at) = (0u128, 0u128, 0u32);
        for p in parts.iter().rev() {
            v |= shl_z(p.v, at);
            u |= shl_z(p.u, at);
            at += p.w;
        }
        Q::new(at, v, u).fit(w, four)
    }
    /// `ops::replicate`.
    #[inline]
    pub fn replicate(self, n: u32, w: u32, four: bool) -> Q {
        let (mut v, mut u) = (0u128, 0u128);
        for k in 0..n {
            v |= shl_z(self.v, k * self.w);
            u |= shl_z(self.u, k * self.w);
        }
        Q::new(self.w * n, v, u).fit(w, four)
    }
    /// `ops::sext`.
    #[inline(always)]
    pub fn sext_fit(self, w: u32, four: bool) -> Q {
        self.sext(w).fit(w, four)
    }
    /// `ops::mux` (the known-selector arms return the operand unchanged).
    #[inline]
    pub fn mux(c: Q, a: Q, b: Q, w: u32, four: bool) -> Q {
        match c.truth() {
            Bit::One => a,
            Bit::Zero => b,
            _ => {
                let m = a.w.max(b.w);
                let (x, y) = (a.resize(m), b.resize(m));
                let u = ((x.v ^ y.v) | (x.u ^ y.u) | x.u) & mk(m);
                Q::new(m, x.v & !u, u).fit(w, four)
            }
        }
    }
    /// `ops::index`.
    #[inline]
    pub fn index(self, signed: bool) -> Option<i64> {
        if self.u != 0 {
            return None;
        }
        if signed && self.w > 0 && (self.v >> (self.w - 1)) & 1 == 1 {
            let mag = (!self.v).wrapping_add(1) & mk(self.w);
            return if mag <= 1 << 63 {
                Some((mag as i64).wrapping_neg())
            } else {
                None
            };
        }
        i64::try_from(self.v).ok()
    }
    /// `ops::case_match` (`mode`: 0 case, 1 casez, 2 casex, 3 inside).
    #[inline]
    pub fn case_match(mode: u8, v: Q, item: Q) -> bool {
        let w = v.w.max(item.w);
        let (a, b) = (v.resize(w), item.resize(w));
        let m = mk(w);
        let diff = ((a.v ^ b.v) | (a.u ^ b.u)) & m;
        match mode {
            0 => diff == 0,
            1 => diff & !(a.v & a.u) & !(b.v & b.u) == 0,
            2 => diff & !a.u & !b.u == 0,
            _ => !b.u & m & (a.u | (a.v ^ b.v)) == 0,
        }
    }
    /// `ops::case_range`.
    pub fn case_range(v: Q, lo: Q, hi: Q, signed: bool) -> bool {
        ops::case_range(&v.to_bv(), &lo.to_bv(), &hi.to_bv(), signed)
    }
}

// ---- wide two-plane native fields (more than 64 bits) -------------------------------------------
//
// A four-state variable of `w > 64` bits that the static units hold is `[u64; 2K]` (`K = ceil(w / 64)`):
// the `K` limbs of the value plane, then the `K` limbs of the unknown plane, both masked to `w`
// (`carc-codegen-native` `fast::qf_phys`).

/// The `BitVec` of a wide two-plane field `f` (`2K` limbs) of logical width `w`.
#[inline]
pub fn bvq_wide(w: u32, f: &[u64]) -> BitVec {
    let k = f.len() / 2;
    BitVec::from_planes(w, &f[..k], &f[k..])
}

/// The wide two-plane field of a `BitVec` (fitted to `w`, X and Z kept).
#[inline]
pub fn ubq_wide<const N: usize>(b: &BitVec, w: u32) -> [u64; N] {
    let mut r = [0u64; N];
    stq_wide(&mut r, b, w);
    r
}

/// Store `b` (fitted to `w` bits, X and Z kept) into the wide two-plane field `f`.
#[inline]
pub fn stq_wide(f: &mut [u64], b: &BitVec, w: u32) {
    let k = f.len() / 2;
    let (v, u) = (b.val_plane(), b.unk_plane());
    let fits = b.width() == w;
    let r;
    let (v, u) = if fits {
        (v, u)
    } else {
        r = b.resize(w);
        (r.val_plane(), r.unk_plane())
    };
    let n = v.len().min(k);
    f[..n].copy_from_slice(&v[..n]);
    f[n..k].fill(0);
    f[k..k + n].copy_from_slice(&u[..n]);
    f[k + n..].fill(0);
}

/// The first `K` limbs of `a` (the value plane of a wide two-plane array element read in place by a fast body).
#[inline(always)]
pub fn w_head<const K: usize>(a: &[u64]) -> [u64; K] {
    let mut r = [0u64; K];
    let mut i = 0;
    while i < K {
        r[i] = a[i];
        i += 1;
    }
    r
}

/// The packed wide two-plane field (`2K` limbs: the value limbs, then the unknown limbs) of the two planes of a
/// split variable (`qv<N>`, `qx<N>`: `K` limbs each).
#[inline(always)]
pub fn qpack<const N: usize>(v: &[u64], u: &[u64]) -> [u64; N] {
    let k = N / 2;
    assert!(v.len() >= k && u.len() >= k);
    // not zeroed first (lane v9-calperf2: the `[0; N]` was a libc `memset` of the whole field before the two copies); the
    // one limb past the planes of an odd `N` is written
    let mut r = core::mem::MaybeUninit::<[u64; N]>::uninit();
    let p = r.as_mut_ptr().cast::<u64>();
    // SAFETY: both sources hold at least `k` limbs (asserted) and `r` holds `2k` (or `2k + 1`); the buffers are distinct; every
    // limb of `r` is written before `assume_init`.
    // A direct constant-size copy: `copy_from_slice` stays an out-of-line call (and a libc `memcpy`) in the big
    // generated cluster functions (Vortex: ~100 G of 404 G instructions).
    unsafe {
        core::ptr::copy_nonoverlapping(v.as_ptr(), p, k);
        core::ptr::copy_nonoverlapping(u.as_ptr(), p.add(k), k);
        if N > 2 * k {
            p.add(2 * k).write(0);
        }
        r.assume_init()
    }
}

/// [`qpack`] into `dst` (`2K` limbs, or `2K + 1`): the planes copied straight to where the packed field lives, no temporary.
#[inline(always)]
pub fn qpack_into(dst: &mut [u64], v: &[u64], u: &[u64]) {
    let k = v.len();
    assert!(u.len() == k && dst.len() >= 2 * k);
    // SAFETY: `dst` holds `2k` limbs, `v` and `u` hold `k` each (asserted); the buffers are distinct (`&mut`).
    unsafe {
        core::ptr::copy_nonoverlapping(v.as_ptr(), dst.as_mut_ptr(), k);
        core::ptr::copy_nonoverlapping(u.as_ptr(), dst.as_mut_ptr().add(k), k);
    }
    dst[2 * k..].fill(0);
}

/// Split the packed wide field `t` (`2K` limbs) into the planes `v` and `u` (`K` limbs each): the inverse of
/// [`qpack`], with the same constant-size copies.
#[inline(always)]
pub fn qunpack(t: &[u64], v: &mut [u64], u: &mut [u64]) {
    let k = v.len();
    assert!(u.len() == k && t.len() >= 2 * k);
    // SAFETY: `t` holds `2k` limbs, `v` and `u` hold `k` each (asserted); the buffers are distinct (`&mut`).
    unsafe {
        core::ptr::copy_nonoverlapping(t.as_ptr(), v.as_mut_ptr(), k);
        core::ptr::copy_nonoverlapping(t.as_ptr().add(k), u.as_mut_ptr(), k);
    }
}

/// Do the planes `v`, `u` (`K` limbs each) differ from the packed field `n` (`2K` limbs: value limbs, then unknown limbs)?
/// The compare of `ne_all(&qpack(v, u), &n)` without building the packed copy (lane v9-calperf2).
///
/// Up to 1024 bits per plane it is the XOR-OR fold over the limbs (a constant `k` after inlining: unrolled and
/// vectorised), not two libc `bcmp` calls (v9-vtx: Vortex saxpy made 70 M `bcmp` calls of 64 bytes from here, 53 % of
/// its libc compares at ~19 cycles each). `ne_pl_bcmp` is the old form (`CARC_NO_NE_PL_INLINE=1` at generation).
#[inline(always)]
pub fn ne_pl(v: &[u64], u: &[u64], n: &[u64]) -> bool {
    let k = v.len();
    assert!(u.len() == k && n.len() == 2 * k);
    if k > 16 {
        return v != &n[..k] || u != &n[k..];
    }
    let mut d = 0u64;
    for i in 0..k {
        d |= (v[i] ^ n[i]) | (u[i] ^ n[k + i]);
    }
    d != 0
}

/// The slice-compare form of [`ne_pl`] (two `bcmp` calls).
#[inline]
pub fn ne_pl_bcmp(v: &[u64], u: &[u64], n: &[u64]) -> bool {
    let k = v.len();
    assert!(u.len() == k && n.len() == 2 * k);
    v != &n[..k] || u != &n[k..]
}

/// Set (`on`) or clear bit `b` of the X-present bitmap `xb` and keep the count `xn` of set bits (lane
/// v8-xsplitB): the bit of a two-plane variable is set exactly when its unknown plane is non-zero.
#[inline(always)]
pub fn xb_put<const N: usize>(xb: &mut [u8; N], xn: &mut u64, b: usize, on: bool) {
    let (w, m) = (b >> 3, 1u8 << (b & 7));
    let was = xb[w] & m != 0;
    if on != was {
        xb[w] ^= m;
        if on {
            *xn += 1;
        } else {
            *xn -= 1;
        }
    }
}

/// The `k`-th 8-byte word of the X-present bitmap as a `u64` (one load: a cluster guard tests many variables of
/// the same word with one mask; `N` is a multiple of 8).
#[inline(always)]
pub fn xbw<const N: usize>(xb: &[u8; N], k: usize) -> u64 {
    // (a `copy_from_slice` here was an out-of-line call and a libc `memcpy` per word: 11 % of the instructions of
    // VeeR-EL2; the bound check is a constant at every call site)
    assert!(8 * k + 8 <= N);
    // SAFETY: the 8 bytes are inside the array (checked above); the read is unaligned-safe.
    u64::from_le(unsafe { core::ptr::read_unaligned(xb.as_ptr().add(8 * k) as *const u64) })
}

/// Flip bit `b` of the X-present bitmap with one 8-byte read-modify-write (`N` is a multiple of 8): the next `u64` load of the word
/// ([`xbw`]) then forwards from the store buffer.
#[inline(always)]
pub fn xb_flip_word<const N: usize>(xb: &mut [u8; N], b: usize) {
    let k = b >> 6;
    assert!(8 * k + 8 <= N);
    // SAFETY: the 8 bytes are inside the array (checked above); the access is unaligned-safe.
    unsafe {
        let p = xb.as_mut_ptr().add(8 * k) as *mut u64;
        let w = u64::from_le(core::ptr::read_unaligned(p)) ^ (1u64 << (b & 63));
        core::ptr::write_unaligned(p, w.to_le());
    }
}

/// Set or clear bit `b` of the shadow-X bitmap `nb` (the unknown plane of a non-blocking shadow is non-zero).
#[inline(always)]
pub fn nb_put<const N: usize>(nb: &mut [u8; N], b: usize, on: bool) {
    let (w, m) = (b >> 3, 1u8 << (b & 7));
    if on {
        nb[w] |= m;
    } else {
        nb[w] &= !m;
    }
}

/// Read an unknown plane (or shadow plane) on a path the bitmap gates. A volatile load, inlined: the optimiser may
/// not turn `if bit { plane } else { 0 }` into an unconditional load of the cold line, and (unlike the out-of-line
/// `#[cold]` call this was) it costs no call, return or taken branch.
#[inline(always)]
pub fn xld<T: Copy>(p: &T) -> T {
    if core::mem::size_of::<T>() > 16
        && core::mem::size_of::<T>().is_multiple_of(8)
        && core::mem::align_of::<T>() >= 8
    {
        // a plane of more than 128 bits (`[u64; K]`): a volatile read of the aggregate is a call of `memcpy`; read it limb by limb
        let mut out = core::mem::MaybeUninit::<T>::uninit();
        let n = core::mem::size_of::<T>() / 8;
        let src = core::ptr::from_ref(p).cast::<u64>();
        let dst = out.as_mut_ptr().cast::<u64>();
        for i in 0..n {
            // SAFETY: `p` is a valid reference to `n` limbs (size and alignment checked above); `out` has room for `n`.
            unsafe { dst.add(i).write(core::ptr::read_volatile(src.add(i))) };
        }
        // SAFETY: all `n` limbs of `out` were written.
        return unsafe { out.assume_init() };
    }
    // SAFETY: `p` is a valid, aligned reference.
    unsafe { core::ptr::read_volatile(p) }
}

/// `*p` (read like [`xld`]) differs from `*o`: for a plane of more than 128 bits an inline limb loop, not the `bcmp` call that `!=` on
/// `[u64; K]` becomes.
#[inline(always)]
pub fn xne<T: Copy + PartialEq>(p: &T, o: &T) -> bool {
    if core::mem::size_of::<T>() > 16
        && core::mem::size_of::<T>().is_multiple_of(8)
        && core::mem::align_of::<T>() >= 8
    {
        let n = core::mem::size_of::<T>() / 8;
        let (a, b) = (
            core::ptr::from_ref(p).cast::<u64>(),
            core::ptr::from_ref(o).cast::<u64>(),
        );
        let mut d = 0u64;
        for i in 0..n {
            // SAFETY: both are valid references to `n` limbs (size and alignment checked above).
            d |= unsafe { core::ptr::read_volatile(a.add(i)) ^ *b.add(i) };
        }
        return d != 0;
    }
    xld(p) != *o
}

/// `b`, hinted as the common outcome (the guard of a cluster that is X-live, `CARC_XLIVE_HINT`).
#[inline(always)]
pub fn xh(b: bool) -> bool {
    if b {
        true
    } else {
        core::hint::cold_path();
        false
    }
}

/// The index `i` of an array of `len` words, known to be inside it (the generator's tables are built from the arrays): the bounds check
/// and its panic path fold away (the shared clocked arms, lane v9-armeh).
#[inline(always)]
pub fn ix(len: usize, i: u32) -> usize {
    let i = i as usize;
    // SAFETY: the tables of the shared arms hold the indices of the unshared text, which the bounds check of the generated source accepts.
    unsafe { core::hint::assert_unchecked(i < len) };
    i
}

/// `mask` when `ch` is not zero, else 0, as a conditional move (an unpredictable change test).
#[inline(always)]
pub fn msel(ch: u64, mask: u64) -> u64 {
    core::hint::select_unpredictable(ch != 0, mask, 0)
}

/// `b`, hinted as the rare outcome: the code of the `true` side is laid out away from the hot path, so the
/// common outcome of an X-present test is a fall-through (a taken branch per test site breaks instruction
/// prefetch and overflowed the branch predictor on EL2).
#[inline(always)]
pub fn xl(b: bool) -> bool {
    if b {
        core::hint::cold_path();
        true
    } else {
        false
    }
}

/// The unknown plane `p` when `bit`, else a static zero of the same type, by a pointer select (no branch). Read it
/// with [`xld`] (volatile: the optimiser may not turn the select of pointers into a select of loads, which would
/// touch the unknown plane's cache line when the bit is clear). `T` is at most 16 bytes.
#[inline(always)]
pub fn xsel<T: Copy>(bit: bool, p: &T) -> &T {
    #[repr(align(16))]
    struct Zero([u8; 16]);
    static ZERO: Zero = Zero([0; 16]);
    const { assert!(core::mem::size_of::<T>() <= 16 && core::mem::align_of::<T>() <= 16) };
    // SAFETY: `ZERO` is 16 aligned zero bytes, a valid value of every plain integer type of at most 16 bytes.
    let z = unsafe { &*(ZERO.0.as_ptr() as *const T) };
    if bit { p } else { z }
}

/// Clear bit `b` of the X-present bitmap; true when it was set (the caller then zeroes the unknown plane).
#[inline(always)]
pub fn xb_clr<const N: usize>(xb: &mut [u8; N], xn: &mut u64, b: usize) -> bool {
    let (w, m) = (b >> 3, 1u8 << (b & 7));
    if xb[w] & m == 0 {
        return false;
    }
    // the rare side: keeps the common path a fall-through (every fast store site has this test; a taken branch
    // per site overflowed the branch predictor on EL2)
    core::hint::cold_path();
    xb[w] ^= m;
    *xn -= 1;
    true
}

/// The X-present bit `b` of a split variable after a partial store into it: `unk` says the stored value has an
/// unknown bit (the plane is then not zero); otherwise the bit can only fall when it was set, and the plane is scanned
/// then.
#[inline(always)]
pub fn xb_after_put<const N: usize>(
    xb: &mut [u8; N],
    xn: &mut u64,
    b: usize,
    qx: &[u64],
    unk: bool,
) {
    if unk {
        xb_put(xb, xn, b, true);
    } else if xb[b >> 3] & (1u8 << (b & 7)) != 0 {
        xb_put(xb, xn, b, plane_nz(qx));
    }
}

/// Does a plane hold a non-zero limb?
#[inline(always)]
pub fn plane_nz(p: &[u64]) -> bool {
    p.iter().any(|x| *x != 0)
}

/// The check behind `CARC_XB_CHECK=1` (generation time), part one: the bit of each entry (`nz[i]`: is the unknown
/// plane of the variable on that bit non-zero; scalars only) equals it, panics with `what` otherwise.
pub fn xb_verify_bits<const N: usize>(xb: &[u8; N], nz: &[(usize, bool)], what: &str) {
    for (b, z) in nz {
        let set = xb[b >> 3] & (1u8 << (b & 7)) != 0;
        assert!(
            set == *z,
            "xb invariant ({what}): bit {b} is {set}, unknown plane non-zero is {z}"
        );
    }
}

/// [`xb_verify_bits`] for a two-plane array (lane v8-xarr): the bit of each entry is set whenever the array has an
/// unknown bit (`nz[i]`); a set bit over an array with none is allowed (the clearing is a lazy rescan).
pub fn xb_verify_sup<const N: usize>(xb: &[u8; N], nz: &[(usize, bool)], what: &str) {
    for (b, z) in nz {
        let set = xb[b >> 3] & (1u8 << (b & 7)) != 0;
        assert!(
            set || !*z,
            "xb array invariant ({what}): bit {b} is clear but an element has an unknown bit"
        );
    }
}

/// Part two: the count `xn` is the number of set bits; also a census of the count on stderr every 100 000 checks
/// (how often is any unknown plane live?).
pub fn xb_verify_count<const N: usize>(xb: &[u8; N], xn: u64, what: &str) {
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static LIVE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let c = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if xn != 0 {
        LIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    if c.is_multiple_of(100_000) {
        eprintln!(
            "xb census: {c} checks, {} with xn != 0 (now {xn})",
            LIVE.load(std::sync::atomic::Ordering::Relaxed)
        );
    }
    let cnt: u64 = xb.iter().map(|w| u64::from(w.count_ones())).sum();
    assert!(
        cnt == xn,
        "xb invariant ({what}): count {xn} but {cnt} bits set"
    );
}

/// [`xb_verify`] for the shadow-X bitmap: the bit is set exactly when the shadow's unknown plane is non-zero.
pub fn nb_verify<const N: usize>(nb: &[u8; N], nz: &[(usize, bool)], what: &str) {
    for (b, z) in nz {
        let set = nb[b >> 3] & (1u8 << (b & 7)) != 0;
        assert!(
            set == *z,
            "nb invariant ({what}): bit {b} is {set}, shadow unknown plane non-zero is {z}"
        );
    }
}

/// The initial wide two-plane field: every bit X (value plane 0, unknown plane ones), or Z
/// (both planes ones) when `z`; all zero when `x` is false.
pub fn qf_init<const N: usize>(w: u32, x: bool, z: bool) -> [u64; N] {
    let mut r = [0u64; N];
    if x {
        let k = N / 2;
        let ones = BitVec::ones(w);
        let p = ones.val_plane();
        for i in 0..k.min(p.len()) {
            r[k + i] = p[i];
            if z {
                r[i] = p[i];
            }
        }
    }
    r
}

/// The `Q` of a wide two-plane field of 65..=128 bits (`[v lo, v hi, u lo, u hi]`).
#[inline(always)]
/// The element of a two-plane array of logical width `qw` (`[u64; N]`, value limbs then unknown limbs) that holds
/// `src` at bit `lb` and zero in every other bit: the value of a queued non-blocking store (`qa_mask` is its mask).
pub fn qa_put<const N: usize>(qw: u32, lb: i64, src: &BitVec) -> [u64; N] {
    let mut o = BitVec::zero(qw);
    o.set_slice(lb, src);
    ubq_wide::<N>(&o, qw)
}

/// The mask of the bits `[lb, lb + w)` of both planes of an element of a two-plane array (see `qa_put`).
pub fn qa_mask<const N: usize>(qw: u32, lb: i64, w: u32) -> [u64; N] {
    let ones = BitVec::splat(w, Bit::Z);
    let mut o = BitVec::zero(qw);
    o.set_slice(lb, &ones);
    ubq_wide::<N>(&o, qw)
}

pub fn q_wide(w: u32, f: &[u64]) -> Q {
    Q::new(
        w,
        u128::from(f[0]) | (u128::from(f[1]) << 64),
        u128::from(f[2]) | (u128::from(f[3]) << 64),
    )
}

/// Store a `Q` of at most 128 bits into a wide two-plane field of 65..=128 bits.
#[inline(always)]
pub fn stq_q(f: &mut [u64], q: Q) {
    f[0] = q.v as u64;
    f[1] = (q.v >> 64) as u64;
    f[2] = q.u as u64;
    f[3] = (q.u >> 64) as u64;
}

/// The known `BitVec` of `w` bits whose limbs are `x` (missing limbs are zero).
#[inline]
pub fn bv_known(w: u32, x: &[u64]) -> BitVec {
    BitVec::from_planes(w, x, &[])
}

/// The known `BitVec` of `w <= 128` bits holding `x`.
#[inline]
pub fn bv_int(w: u32, x: u128) -> BitVec {
    BitVec::from_planes(w, &[x as u64, (x >> 64) as u64], &[])
}

/// The limbs of a two-state value of `N * 64` bits or fewer taken from `b` (X and Z read as 0).
#[inline]
pub fn bv_arr<const N: usize>(b: &BitVec) -> [u64; N] {
    let mut r = [0u64; N];
    let (v, u) = (b.val_plane(), b.unk_plane());
    for i in 0..N.min(v.len()) {
        r[i] = v[i] & !u[i];
    }
    r
}

/// Bits `[lsb +: width]` of the wide two-plane field `f` of logical width `w` (`BitVec::sel`: bits
/// outside the variable read X).
pub fn qsel_wide(f: &[u64], w: u32, lsb: i64, width: u32) -> BitVec {
    let k = f.len() / 2;
    if width > 0 && lsb >= 0 && lsb as u64 + u64::from(width) <= u64::from(w) {
        let n = (width as usize).div_ceil(64);
        let (mut v, mut u) = (vec![0u64; n], vec![0u64; n]);
        for i in 0..n {
            let o = lsb as usize + 64 * i;
            let (l, sh) = (o / 64, (o % 64) as u32);
            let (mut a, mut b) = (f[l] >> sh, f[k + l] >> sh);
            if sh > 0 && l + 1 < k {
                a |= f[l + 1] << (64 - sh);
                b |= f[k + l + 1] << (64 - sh);
            }
            v[i] = a;
            u[i] = b;
        }
        return BitVec::from_planes(width, &v, &u);
    }
    bvq_wide(w, f).sel(lsb, width)
}

/// [`bvq_wide`] of the two planes of a split wide variable (`K` limbs each).
#[inline]
pub fn bvq_wide_pl(w: u32, v: &[u64], u: &[u64]) -> BitVec {
    BitVec::from_planes(w, v, u)
}

/// [`qsel_wide`] of the two planes of a split wide variable: only the limbs the select covers are read (lane
/// v8-xslow).
pub fn qsel_wide_pl(v: &[u64], u: &[u64], w: u32, lsb: i64, width: u32) -> BitVec {
    let k = v.len();
    if width > 0 && lsb >= 0 && lsb as u64 + u64::from(width) <= u64::from(w) {
        let n = (width as usize).div_ceil(64);
        // the result is built in place (`set_limb` clears the bits past the width): no limb `Vec` between
        let mut r = BitVec::zero(width);
        let (q, sh) = (lsb as usize / 64, (lsb as usize % 64) as u32);
        for i in 0..n {
            let l = q + i;
            let (mut a, mut b) = (v[l] >> sh, u[l] >> sh);
            if sh > 0 && l + 1 < k {
                a |= v[l + 1] << (64 - sh);
                b |= u[l + 1] << (64 - sh);
            }
            r.set_limb(i, a, b);
        }
        return r;
    }
    bvq_wide_pl(w, v, u).sel(lsb, width)
}

/// [`stq_wide`] into the two planes of a split wide variable; whether the unknown plane is not zero afterwards.
pub fn stq_wide_pl(v: &mut [u64], u: &mut [u64], b: &BitVec, w: u32) -> bool {
    let k = v.len();
    let r;
    let b = if b.width() == w {
        b
    } else {
        r = b.resize(w);
        &r
    };
    let (bv, bu) = (b.val_plane(), b.unk_plane());
    let n = bv.len().min(k);
    v[..n].copy_from_slice(&bv[..n]);
    v[n..].fill(0);
    u[..n].copy_from_slice(&bu[..n]);
    u[n..].fill(0);
    plane_nz(u)
}

/// Store the `BitVec` `b` (its own width) into the bits `[lsb +: width]` of the two planes of a split wide variable
/// of logical width `w`, in place; the bits outside the variable are dropped (LRM 11.5.1). Whether the unknown
/// plane is not zero afterwards.
pub fn qput_wide_pl(v: &mut [u64], u: &mut [u64], w: u32, lsb: i64, b: &BitVec) -> bool {
    let width = b.width();
    if width > 0 && lsb >= 0 && lsb as u64 + u64::from(width) <= u64::from(w) {
        let (l0, sh) = ((lsb as usize) / 64, (lsb as usize % 64) as u32);
        for (plane, src) in [(&mut *v, b.val_plane()), (&mut *u, b.unk_plane())] {
            for (i, x) in src.iter().enumerate().take((width as usize).div_ceil(64)) {
                let wd = (width - 64 * i as u32).min(64);
                let m = if wd == 64 { !0u64 } else { (1u64 << wd) - 1 };
                let x = *x & m;
                let l = l0 + i;
                plane[l] = (plane[l] & !(m << sh)) | (x << sh);
                if sh > 0 && wd + sh > 64 {
                    plane[l + 1] = (plane[l + 1] & !(m >> (64 - sh))) | (x >> (64 - sh));
                }
            }
        }
    } else {
        let mut o = bvq_wide_pl(w, v, u);
        o.set_slice(lsb, b);
        stq_wide_pl(v, u, &o, w);
    }
    plane_nz(u)
}

/// The `Q` of bits `lsb +: width` (at most 128) of the wide two-plane field `f` of logical width
/// `w` (the value limbs, then the unknown limbs), without a `BitVec`. A select outside the field
/// reads X.
#[inline]
pub fn qsel_q(f: &[u64], w: u32, lsb: i64, width: u32) -> Q {
    if width == 0 || width > 128 {
        return Q::all_x(width.max(1));
    }
    if lsb < 0 || lsb as u64 + u64::from(width) > u64::from(w) {
        // partly or wholly outside: the bits outside read X, the others as they are (LRM 11.5.1)
        return Q::from_bv(&bvq_wide(w, f).sel(lsb, width));
    }
    let k = f.len() / 2;
    let get = |base: usize| -> u128 {
        let o = lsb as usize;
        let (l, sh) = (o / 64, (o % 64) as u32);
        let limb = |i: usize| -> u128 { if i < k { u128::from(f[base + i]) } else { 0 } };
        let mut x = limb(l) | (limb(l + 1) << 64);
        if sh > 0 {
            x >>= sh;
            x |= limb(l + 2) << (128 - sh);
        }
        x
    };
    let m = if width == 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    Q::new(width, get(0) & m, get(k) & m)
}

/// Store the `Q` `q` (at most 128 bits) into bits `lsb +: q.w` of the wide two-plane field `f`
/// of logical width `w`, in place: both planes of the selected bits are replaced. A select that
/// is not inside the field drops the write (LRM 11.5.1).
#[inline]
pub fn qput_q(f: &mut [u64], w: u32, lsb: i64, q: Q) {
    let width = q.w;
    if width == 0 || width > 128 {
        return;
    }
    if lsb < 0 || lsb as u64 + u64::from(width) > u64::from(w) {
        // partly outside: the bits inside are written, the others dropped
        let mut o = bvq_wide(w, f);
        o.set_slice(lsb, &q.to_bv());
        stq_wide(f, &o, w);
        return;
    }
    let k = f.len() / 2;
    let m = if width == 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    let put = |f: &mut [u64], base: usize, x: u128| {
        let o = lsb as usize;
        let (l, sh) = (o / 64, (o % 64) as u32);
        // the 192-bit window [l, l + 3) holds the target bits
        let mask = (m << sh, if sh == 0 { 0 } else { m >> (128 - sh) });
        let val = (x << sh, if sh == 0 { 0 } else { x >> (128 - sh) });
        let limbs = [
            (mask.0 as u64, val.0 as u64),
            ((mask.0 >> 64) as u64, (val.0 >> 64) as u64),
            (mask.1 as u64, val.1 as u64),
        ];
        for (i, (mk, v)) in limbs.iter().enumerate() {
            if *mk != 0 && l + i < k {
                let e = &mut f[base + l + i];
                *e = (*e & !mk) | (v & mk);
            }
        }
    };
    put(f, 0, q.v & m);
    put(f, k, q.u & m);
}

/// Per-unit counts of the dual-body entries (`CARC_XSPEC_STATS=1` at generation time): how often
/// the fast body and the four-state body ran, by unit number. Printed with `CARC_RT_STATS`.
pub static XS_STATS: [std::sync::atomic::AtomicU64; 1 << 17] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 1 << 17];

/// Count one run of unit `id` (`id & 0xffff`): its fast (`slow == false`) or four-state body.
pub fn xs_hit(id: usize, slow: bool) {
    XS_STATS[(id & 0xffff) * 2 + usize::from(slow)]
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

static XS_CL: [std::sync::atomic::AtomicU64; 2 * XS_NCL] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2 * XS_NCL];
/// Clusters the `CARC_XCL_STATS` tables hold (a profile build with `CARC_CLUSTER=1` has one per step).
const XS_NCL: usize = 1 << 15;
static XS_CLV: std::sync::Mutex<Option<std::collections::HashMap<(usize, u64), u64>>> =
    std::sync::Mutex::new(None);
type ClSets = std::collections::HashMap<(usize, Vec<u64>), u64>;
static XS_CLSET: std::sync::Mutex<Option<ClSets>> = std::sync::Mutex::new(None);

/// `CARC_XCL_STATS` (generation time): cluster `c` took its fast branch.
pub fn xs_cl_fast(c: usize) {
    XS_CL[(c & (XS_NCL - 1)) * 2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

static XS_CLB: [std::sync::atomic::AtomicU64; XS_NCL] =
    [const { std::sync::atomic::AtomicU64::new(0) }; XS_NCL];

/// `CARC_XCL_STATS`: the fast branch of cluster `c` bailed out to its slow sequence.
pub fn xs_cl_bail(c: usize) {
    XS_CLB[c & (XS_NCL - 1)].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// `CARC_XCL_STATS`: cluster `c` took its guarded slow branch; `items` are the tests of its guard (key of the
/// variable or test, whether it fired): every one that fired is counted against the cluster.
pub fn xs_cl_slow(c: usize, items: &[(u64, bool)]) {
    XS_CL[(c & (XS_NCL - 1)) * 2 + 1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    {
        // lane v9-xfield: the joint set of variables that fired in this slow run (`XCLSET` at exit)
        let key: Vec<u64> = items.iter().filter(|x| x.1).map(|x| x.0).collect();
        let mut g = XS_CLSET.lock().unwrap();
        *g.get_or_insert_with(Default::default)
            .entry((c, key))
            .or_insert(0) += 1;
    }
    let mut g = XS_CLV.lock().unwrap();
    let m = g.get_or_insert_with(Default::default);
    for (k, on) in items {
        if *on {
            *m.entry((c, *k)).or_insert(0) += 1;
        }
    }
}

static XS_NOCHG: [std::sync::atomic::AtomicU64; XS_NCL] =
    [const { std::sync::atomic::AtomicU64::new(0) }; XS_NCL];

/// `CARC_XCL_STATS`: a slow run of cluster `c` ended; `changed` = it set a change flag (an output's value or unknown plane changed).
pub fn xs_cl_chg(c: usize, changed: bool) {
    if !changed {
        XS_NOCHG[c & (XS_NCL - 1)].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

static UM_STAT: [std::sync::atomic::AtomicU64; 2 * XS_NCL] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2 * XS_NCL];

/// `CARC_UMARK_STATS` (generation time, measurement only): step `step` of a cluster with unit marks ran (`ran`) or was skipped.
pub fn um_count(step: usize, ran: bool) {
    UM_STAT[(step & (XS_NCL - 1)) * 2 + usize::from(ran)]
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn xs_cl_dump() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut t: Vec<(usize, u64, u64)> = (0..XS_NCL)
        .map(|c| {
            (
                c,
                XS_CL[2 * c].load(Relaxed),
                XS_CL[2 * c + 1].load(Relaxed),
            )
        })
        .filter(|x| x.1 + x.2 > 0)
        .collect();
    if t.is_empty() {
        return;
    }
    for st in 0..XS_NCL {
        let (k, r) = (
            UM_STAT[2 * st].load(Relaxed),
            UM_STAT[2 * st + 1].load(Relaxed),
        );
        if k + r > 0 {
            eprintln!("UMS step={st} skipped={k} ran={r}");
        }
    }
    let (tf, ts): (u64, u64) = t.iter().fold((0, 0), |a, x| (a.0 + x.1, a.1 + x.2));
    eprintln!("CARC_XCL total clusters={} fast={tf} slow={ts}", t.len());
    let nochg: u64 = (0..XS_NCL).map(|c| XS_NOCHG[c].load(Relaxed)).sum();
    eprintln!("CARC_XCL slow runs that changed no output: {nochg} of {ts}");
    t.sort_by_key(|x| std::cmp::Reverse(x.2));
    // (`CARC_XCL_ALL=1`: every cluster, for the per-run cost accounting)
    let top = if std::env::var_os("CARC_XCL_ALL").is_some() {
        usize::MAX
    } else {
        40
    };
    for (c, f, s) in t.iter().take(top) {
        eprintln!("CARC_XCL cluster={c} fast={f} slow={s}");
    }
    for (c, b) in XS_CLB.iter().enumerate() {
        let b = b.load(Relaxed);
        if b > 0 {
            eprintln!("CARC_XCL bail cluster={c} bails={b}");
        }
    }
    if let Some(m) = XS_CLSET.lock().unwrap().as_ref() {
        for ((c, k), n) in m {
            let ks: Vec<String> = k.iter().map(|x| x.to_string()).collect();
            eprintln!("XCLSET {c} {n} {}", ks.join(","));
        }
    }
    let g = XS_CLV.lock().unwrap();
    if let Some(m) = g.as_ref() {
        let mut v: Vec<(&(usize, u64), &u64)> = m.iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(*x.1));
        for ((c, k), n) in v.iter().take(60) {
            eprintln!("CARC_XCL why cluster={c} key={k} fired={n}");
        }
        // per key over all clusters
        let mut per: std::collections::HashMap<u64, u64> = Default::default();
        for ((_, k), n) in m {
            *per.entry(*k).or_insert(0) += n;
        }
        let mut pv: Vec<(u64, u64)> = per.into_iter().collect();
        pv.sort_by_key(|x| std::cmp::Reverse(x.1));
        for (k, n) in pv.iter().take(40) {
            eprintln!("CARC_XCL key={k} fired_total={n}");
        }
    }
}

/// `CARC_XWAKE` (generation time, measurement only): per selected cluster, why it ran. Counted at the entry of
/// every run against the planes of its inputs at the previous run: which input's value plane changed, which
/// only its unknown plane, and whether any input changed at all (a run without a change is a spurious wake-up).
#[derive(Default)]
struct XwC {
    names: &'static [&'static str],
    last: Vec<(Vec<u8>, Vec<u8>)>,
    runs: u64,
    noin: u64,
    noin_out: u64,
    inchg: u64,
    inchg_out: u64,
    pending_in: bool,
    /// per input: value plane changed, only the unknown plane changed, sole change (value / unknown only)
    v: Vec<[u64; 4]>,
}

static XW: std::sync::Mutex<Option<std::collections::BTreeMap<usize, XwC>>> =
    std::sync::Mutex::new(None);

/// The bytes of a plane (`CARC_XWAKE`).
pub fn xw_raw<T>(x: &T) -> &[u8] {
    // SAFETY: a plain read of `size_of::<T>()` bytes of a live plane (integers and limb arrays, no padding).
    unsafe { std::slice::from_raw_parts(x as *const T as *const u8, std::mem::size_of::<T>()) }
}

/// Entry of a run of cluster `c`: `ins` are the (value plane, unknown plane) bytes of each input.
pub fn xw_enter(c: usize, names: &'static [&'static str], ins: &[(&[u8], &[u8])]) {
    let mut g = XW.lock().unwrap();
    let m = g.get_or_insert_with(|| {
        at_exit_xw();
        Default::default()
    });
    let e = m.entry(c).or_default();
    e.runs += 1;
    if e.last.is_empty() {
        e.names = names;
        e.last = ins.iter().map(|(a, b)| (a.to_vec(), b.to_vec())).collect();
        e.v = vec![[0; 4]; ins.len()];
        e.pending_in = true;
        e.inchg += 1;
        return;
    }
    let mut ch: Vec<(bool, bool)> = Vec::with_capacity(ins.len());
    for (i, (a, b)) in ins.iter().enumerate() {
        let vc = e.last[i].0 != *a;
        let xc = e.last[i].1 != *b;
        if vc {
            e.last[i].0.clear();
            e.last[i].0.extend_from_slice(a);
        }
        if xc {
            e.last[i].1.clear();
            e.last[i].1.extend_from_slice(b);
        }
        ch.push((vc, xc));
    }
    let n = ch.iter().filter(|x| x.0 || x.1).count();
    for (i, (vc, xc)) in ch.iter().enumerate() {
        if *vc {
            e.v[i][0] += 1;
        } else if *xc {
            e.v[i][1] += 1;
        }
        if n == 1 && (*vc || *xc) {
            e.v[i][if *vc { 2 } else { 3 }] += 1;
        }
    }
    e.pending_in = n != 0;
    if n == 0 {
        e.noin += 1;
    } else {
        e.inchg += 1;
    }
}

/// Exit of a run of cluster `c`: did an output (value or unknown plane) change?
pub fn xw_leave(c: usize, changed: bool) {
    let mut g = XW.lock().unwrap();
    let Some(e) = g.as_mut().and_then(|m| m.get_mut(&c)) else {
        return;
    };
    if changed {
        if e.pending_in {
            e.inchg_out += 1;
        } else {
            e.noin_out += 1;
        }
    }
}

fn at_exit_xw() {
    super::kernel::at_exit(xw_dump);
}

fn xw_dump() {
    let g = XW.lock().unwrap();
    let Some(m) = g.as_ref() else {
        return;
    };
    for (c, e) in m {
        eprintln!(
            "XW c={c} runs={} noin={} noin_outchg={} inchg={} inchg_outchg={}",
            e.runs, e.noin, e.noin_out, e.inchg, e.inchg_out
        );
        for (i, v) in e.v.iter().enumerate() {
            if v[0] + v[1] > 0 {
                eprintln!(
                    "XWV c={c} var={} val_changed={} unk_only={} sole_val={} sole_unk={}",
                    e.names[i], v[0], v[1], v[2], v[3]
                );
            }
        }
    }
}

/// `CARC_XUNIT` (generation time, measurement only): per unit and body (fast / four-state) the runs, and the runs in which no
/// input (value or unknown plane) differs from the previous run of the unit (a run that cannot change any output).
#[derive(Default)]
struct XuC {
    last: Vec<(Vec<u8>, Vec<u8>)>,
    /// [fast runs, fast runs with no input changed, four-state runs, four-state runs with no input changed,
    /// four-state runs in which only unknown planes changed]
    n: [u64; 5],
}

static XU: std::sync::Mutex<Option<std::collections::BTreeMap<usize, XuC>>> =
    std::sync::Mutex::new(None);

/// Entry of unit `id` (`slow`: it takes its four-state body): `ins` are the planes of its inputs.
pub fn xu_enter(id: usize, slow: bool, ins: &[(&[u8], &[u8])]) {
    let mut g = XU.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(|| {
        super::kernel::at_exit(xu_dump);
        Default::default()
    });
    let e = m.entry(id).or_default();
    let first = e.last.is_empty();
    if first {
        e.last = ins.iter().map(|(a, b)| (a.to_vec(), b.to_vec())).collect();
    }
    let (mut vch, mut xch) = (first, false);
    if !first {
        for (i, (a, b)) in ins.iter().enumerate() {
            if e.last[i].0 != *a {
                vch = true;
                e.last[i].0.clear();
                e.last[i].0.extend_from_slice(a);
            }
            if e.last[i].1 != *b {
                xch = true;
                e.last[i].1.clear();
                e.last[i].1.extend_from_slice(b);
            }
        }
    }
    let same = !vch && !xch;
    if slow {
        e.n[2] += 1;
        e.n[3] += u64::from(same);
        e.n[4] += u64::from(!vch && xch);
    } else {
        e.n[0] += 1;
        e.n[1] += u64::from(same);
    }
}

fn xu_dump() {
    let g = XU.lock().unwrap_or_else(|e| e.into_inner());
    let Some(m) = g.as_ref() else { return };
    for (id, e) in m {
        if e.n[2] > 0 {
            eprintln!(
                "XU unit={id} fast={} fast_same={} slow={} slow_same={} slow_unk_only={}",
                e.n[0], e.n[1], e.n[2], e.n[3], e.n[4]
            );
        }
    }
}

/// `CARC_XCENSUS` (generation time, measurement only): per bit of the X-present bitmap the samples (one per evaluation) in
/// which it was set, the turns on and the turns off between consecutive samples, and the first and last sample it was set.
#[derive(Default)]
struct XcS {
    samples: u64,
    prev: Vec<u8>,
    on: Vec<u64>,
    off: Vec<u64>,
    set: Vec<u64>,
    first: Vec<u64>,
    last: Vec<u64>,
    names: &'static [&'static str],
    /// number of set bits per sample, summed (the mean X-present population)
    pop: u64,
    /// samples with no bit set
    clean: u64,
}

static XC: std::sync::Mutex<Option<XcS>> = std::sync::Mutex::new(None);

/// One sample of the bitmap (`CARC_XCENSUS`).
pub fn xc_sample(xb: &[u8], names: &'static [&'static str]) {
    let mut g = XC.lock().unwrap_or_else(|e| e.into_inner());
    let c = g.get_or_insert_with(|| {
        super::kernel::at_exit(xc_dump);
        let n = names.len();
        XcS {
            prev: vec![0; xb.len()],
            on: vec![0; n],
            off: vec![0; n],
            set: vec![0; n],
            first: vec![u64::MAX; n],
            last: vec![0; n],
            names,
            ..Default::default()
        }
    });
    c.samples += 1;
    let t = c.samples;
    let mut pop = 0u64;
    for (i, (&now, was)) in xb.iter().zip(c.prev.iter_mut()).enumerate() {
        let ch = now ^ *was;
        if now == 0 && ch == 0 {
            continue;
        }
        pop += u64::from(now.count_ones());
        for k in 0..8 {
            let b = i * 8 + k;
            if b >= c.set.len() {
                break;
            }
            let m = 1u8 << k;
            if now & m != 0 {
                c.set[b] += 1;
                if c.first[b] == u64::MAX {
                    c.first[b] = t;
                }
                c.last[b] = t;
            }
            if ch & m != 0 {
                if now & m != 0 {
                    c.on[b] += 1;
                } else {
                    c.off[b] += 1;
                }
            }
        }
        *was = now;
    }
    c.pop += pop;
    if pop == 0 {
        c.clean += 1;
    }
}

static XCM: std::sync::Mutex<Option<std::collections::HashMap<usize, Vec<u64>>>> =
    std::sync::Mutex::new(None);

static XCW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// `CARC_XCENSUS` (lane v9-xfield): is this sample one whose unknown planes are OR-ed (from `CARC_XC_FROM` on, every
/// `CARC_XC_EVERY`-th sample)?
pub fn xc_want() -> bool {
    static CFG: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    let (from, every) = *CFG.get_or_init(|| {
        let g = |k: &str, d: u64| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        (g("CARC_XC_FROM", 0), g("CARC_XC_EVERY", 1).max(1))
    });
    let n = XCW.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    n >= from && (n - from).is_multiple_of(every)
}

/// `CARC_XCENSUS` (lane v9-xfield): the unknown plane of the variable of bit `b`, OR-ed over the samples from `CARC_XC_FROM` on.
pub fn xc_mask(b: usize, limbs: &[u64]) {
    let mut g = XCM.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(Default::default);
    let e = m.entry(b).or_insert_with(|| vec![0; limbs.len()]);
    for (a, l) in e.iter_mut().zip(limbs) {
        *a |= *l;
    }
}

fn xc_dump() {
    if let Some(m) = XCM.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let g = XC.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = g.as_ref() {
            for (b, l) in m {
                let hex: Vec<String> = l.iter().map(|x| format!("{x:x}")).collect();
                eprintln!("XCMASK {} {}", c.names[*b], hex.join(","));
            }
        }
    }
    let g = XC.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = g.as_ref() else { return };
    eprintln!(
        "XCSUM samples={} clean_samples={} mean_population={:.1}",
        c.samples,
        c.clean,
        c.pop as f64 / c.samples.max(1) as f64
    );
    for b in 0..c.set.len() {
        if c.set[b] > 0 {
            eprintln!(
                "XCVAR set={} on={} off={} first={} last={} name={}",
                c.set[b], c.on[b], c.off[b], c.first[b], c.last[b], c.names[b]
            );
        }
    }
}

/// Print the counts of [`xs_hit`], the most four-state runs first.
static XFC: [std::sync::atomic::AtomicU64; 2 << 17] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2 << 17];

/// `CARC_XFLIP_COUNT` (generation time, measurement only): X-present bit `b` turned on (`on`) or off.
pub fn xflip_count(b: usize, on: bool) {
    XFC[((b & ((1 << 17) - 1)) << 1) | usize::from(on)]
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn xflip_dump() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut t: Vec<(usize, u64, u64)> = (0..1usize << 17)
        .map(|b| (b, XFC[b << 1 | 1].load(Relaxed), XFC[b << 1].load(Relaxed)))
        .filter(|x| x.1 + x.2 > 0)
        .collect();
    if t.is_empty() {
        return;
    }
    let (on, off): (u64, u64) = t.iter().fold((0, 0), |a, x| (a.0 + x.1, a.1 + x.2));
    eprintln!("CARC_XFLIP bits={} on={on} off={off}", t.len());
    t.sort_by_key(|x| std::cmp::Reverse(x.1 + x.2));
    for (b, on, off) in t.iter().take(60) {
        eprintln!("CARC_XFLIP bit={b} on={on} off={off}");
    }
}

pub fn xs_dump() {
    use std::sync::atomic::Ordering::Relaxed;
    xflip_dump();
    xs_cl_dump();
    let mut t: Vec<(usize, u64, u64)> = (0..1usize << 16)
        .map(|i| {
            (
                i,
                XS_STATS[2 * i].load(Relaxed),
                XS_STATS[2 * i + 1].load(Relaxed),
            )
        })
        .filter(|x| x.1 + x.2 > 0)
        .collect();
    let (tf, ts): (u64, u64) = t.iter().fold((0, 0), |a, x| (a.0 + x.1, a.1 + x.2));
    eprintln!(
        "CARC_XSPEC total units={} fast={tf} four_state={ts}",
        t.len()
    );
    t.sort_by_key(|x| std::cmp::Reverse(x.2));
    // (`CARC_XSPEC_ALL=1`: every unit, the input of `tools/xlive_profile.py`)
    let top = if std::env::var_os("CARC_XSPEC_ALL").is_some() {
        usize::MAX
    } else {
        40
    };
    for (n, f, s) in t.iter().take(top) {
        eprintln!("CARC_XSPEC unit={n} fast={f} four_state={s}");
    }
}

/// Attribution state (`CARC_XSPEC_STATS=2` at generation time): which two-plane variable made a dual
/// unit take its four-state body, and how each variable's unknown plane behaved over the run.
#[derive(Default)]
struct XsAttr {
    /// Per variable instance (address of its field): name, observations with a zero / non-zero unknown
    /// plane, the number of zero-to-non-zero transitions, and the last observation.
    vars: std::collections::HashMap<usize, (&'static str, u64, u64, u64, Option<bool>)>,
    /// Per (unit, set of variable instances with a non-zero unknown plane): runs. Empty set = fast body.
    runs: std::collections::HashMap<(&'static str, Vec<usize>), u64>,
    /// Per unit: four-state runs, and those that left an unknown bit in a written variable (`xs_out`).
    outs: std::collections::HashMap<&'static str, (u64, u64)>,
}

static XS_ATTR: std::sync::Mutex<Option<XsAttr>> = std::sync::Mutex::new(None);

/// Attribution entry of a dual unit: `tests` are (field address, variable name, unknown plane non-zero)
/// for every two-plane variable the unit reads. Returns true when the four-state body must run.
pub fn xs_run(unit: &'static str, tests: &[(usize, &'static str, bool)]) -> bool {
    let mut g = XS_ATTR.lock().unwrap_or_else(|e| e.into_inner());
    let a = g.get_or_insert_with(XsAttr::default);
    let mut set: Vec<usize> = Vec::new();
    for &(_addr, name, nz) in tests {
        // keyed by the name (lane v9-xcen): the address of a split variable's test is that of a temporary, shared by many variables
        let addr = name.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        }) as usize;
        let e = a.vars.entry(addr).or_insert((name, 0, 0, 0, None));
        if nz {
            e.2 += 1;
            if e.4 == Some(false) {
                e.3 += 1;
            }
            set.push(addr);
        } else {
            e.1 += 1;
        }
        e.4 = Some(nz);
    }
    set.sort_unstable();
    let slow = !set.is_empty();
    *a.runs.entry((unit, set)).or_insert(0) += 1;
    slow
}

static XDL: std::sync::Mutex<Option<std::collections::HashMap<&'static str, (u64, u64)>>> =
    std::sync::Mutex::new(None);

/// `CARC_XDOM_STATS=1` (lane v9-xdom, measurement only): a lazy dominance test of the fast body of `unit` ran / sent it to its four-state body.
pub fn xdl(unit: &'static str, c: bool) -> bool {
    let mut g = XDL.lock().unwrap_or_else(|e| e.into_inner());
    let e = g
        .get_or_insert_with(Default::default)
        .entry(unit)
        .or_insert((0, 0));
    e.0 += 1;
    if c {
        e.1 += 1;
    }
    c
}

/// `CARC_XSPEC_STATS=3` (lane v9-xdom): after a four-state run of `unit`, did it leave an unknown bit in a variable it writes?
pub fn xs_out(unit: &'static str, unknown: bool) {
    let mut g = XS_ATTR.lock().unwrap_or_else(|e| e.into_inner());
    let a = g.get_or_insert_with(XsAttr::default);
    let e = a.outs.entry(unit).or_insert((0, 0));
    e.0 += 1;
    if unknown {
        e.1 += 1;
    }
}

/// Entry of a unit that has only a four-state body (`CARC_XSPEC_STATS=2`).
pub fn xs_nofast(unit: &'static str, _id: usize) {
    let mut g = XS_ATTR.lock().unwrap_or_else(|e| e.into_inner());
    let a = g.get_or_insert_with(XsAttr::default);
    *a.runs.entry((unit, vec![usize::MAX])).or_insert(0) += 1;
}

/// Print the attribution of [`xs_run`]: `XSVAR` per variable instance, `XSRUN` per unit and variable set.
pub fn xs_attr_dump() {
    if let Some(m) = XDL.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        for (u, (n, b)) in m {
            eprintln!("CARC_XDL unit={u} runs={n} bails={b}");
        }
    }
    let g = XS_ATTR.lock().unwrap_or_else(|e| e.into_inner());
    let Some(a) = g.as_ref() else { return };
    for (addr, (name, z, nz, z2nz, last)) in &a.vars {
        eprintln!(
            "XSVAR addr={addr:x} name={name} zero={z} unknown={nz} zero_to_unknown={z2nz} last_unknown={}",
            last.unwrap_or(false)
        );
    }
    for (unit, (n, x)) in &a.outs {
        eprintln!("XSOUT unit={unit} slow={n} out_unknown={x}");
    }
    for ((unit, set), n) in &a.runs {
        if set.first() == Some(&usize::MAX) {
            eprintln!("XSNOFAST unit={unit} runs={n}");
            continue;
        }
        let s: Vec<String> = set.iter().map(|x| format!("{x:x}")).collect();
        eprintln!("XSRUN unit={unit} vars={} runs={n}", s.join(","));
    }
}

impl Q {
    /// [`Q::un`] as a call (not inlined): the four-state bodies of static units (`CARC_Q_OUTLINE=1` at generation
    /// time selects it: faster to compile, slower to run).
    #[inline(never)]
    pub fn un_c(op: Uop, a: Q, w: u32, four: bool) -> Q {
        Q::un(op, a, w, four)
    }
    /// [`Q::bin`] as a call (not inlined).
    #[inline(never)]
    pub fn bin_c(op: Bop, a: Q, sa: bool, b: Q, sb: bool, w: u32, four: bool) -> Q {
        Q::bin(op, a, sa, b, sb, w, four)
    }
}

#[cfg(test)]
mod limb_select_tests {
    use super::*;

    /// A small xorshift generator (no dependency).
    fn next(s: &mut u64) -> u64 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s
    }

    /// `qsel_q` and `qput_q` equal the `BitVec` route (`bvq_wide`, `sel`, `set_slice`, `stq_wide`)
    /// for every offset and width class, including the limb-straddling ones.
    #[test]
    fn limb_select_and_put_equal_the_bitvec_route() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for &w in &[129u32, 200, 256, 475, 640] {
            let k = w.div_ceil(64) as usize;
            let mask_top = |x: u64| {
                if w % 64 == 0 {
                    x
                } else {
                    x & ((1u64 << (w % 64)) - 1)
                }
            };
            for _ in 0..200 {
                let mut f = vec![0u64; 2 * k];
                for x in f.iter_mut() {
                    *x = next(&mut seed);
                }
                f[k - 1] = mask_top(f[k - 1]);
                f[2 * k - 1] = mask_top(f[2 * k - 1]);
                for &width in &[1u32, 2, 63, 64, 65, 100, 127, 128] {
                    for lsb in [
                        -1i64,
                        0,
                        1,
                        31,
                        63,
                        64,
                        65,
                        100,
                        i64::from(w) - i64::from(width),
                        i64::from(w) - i64::from(width) + 1,
                    ] {
                        let got = qsel_q(&f, w, lsb, width);
                        let want = Q::from_bv(&bvq_wide(w, &f).sel(lsb, width));
                        assert_eq!(
                            (got.w, got.v, got.u),
                            (want.w, want.v, want.u),
                            "sel w={w} lsb={lsb} width={width}"
                        );
                        let q = Q::new(
                            width,
                            (u128::from(next(&mut seed)) << 64 | u128::from(next(&mut seed)))
                                & if width == 128 {
                                    u128::MAX
                                } else {
                                    (1u128 << width) - 1
                                },
                            (u128::from(next(&mut seed)) << 64 | u128::from(next(&mut seed)))
                                & if width == 128 {
                                    u128::MAX
                                } else {
                                    (1u128 << width) - 1
                                },
                        );
                        let mut a = f.clone();
                        qput_q(&mut a, w, lsb, q);
                        let mut b = f.clone();
                        let mut o = bvq_wide(w, &b);
                        o.set_slice(lsb, &q.to_bv());
                        stq_wide(&mut b, &o, w);
                        assert_eq!(a, b, "put w={w} lsb={lsb} width={width}");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod pack_tests {
    use super::*;

    /// `qunpack` splits what `qpack` joins, for the limb counts of the wide two-plane fields.
    #[test]
    fn qpack_and_qunpack_are_inverse() {
        fn go<const K: usize, const N: usize>() {
            let v: [u64; K] = core::array::from_fn(|i| 0x1111_0000_0000_0001 * (i as u64 + 1));
            let u: [u64; K] = core::array::from_fn(|i| !(i as u64) ^ 0xdead);
            let t: [u64; N] = qpack::<N>(&v, &u);
            assert_eq!(&t[..K], &v[..]);
            assert_eq!(&t[K..], &u[..]);
            let (mut v2, mut u2) = ([0u64; K], [0u64; K]);
            qunpack(&t, &mut v2, &mut u2);
            assert_eq!((v2, u2), (v, u));
        }
        go::<3, 6>();
        go::<4, 8>();
        go::<5, 10>();
        go::<9, 18>();
    }
}

/// `CARC_XB_CHECK`: the counter `cx` of a set of bitmap bits (`(byte, mask)`) equals the number of its set bits.
pub fn xb_verify_set<const N: usize>(xb: &[u8; N], bits: &[(usize, u8)], cx: u32, what: &str) {
    let cnt: u32 = bits.iter().map(|(b, m)| (xb[*b] & *m).count_ones()).sum();
    assert!(
        cnt == cx,
        "xb counter invariant ({what}): counter {cx} but {cnt} bits set in the set {bits:?}"
    );
}

#[cfg(test)]
mod ne_pl_tests {
    use super::*;

    /// The inline XOR-OR fold of `ne_pl` agrees with the slice compare (`ne_pl_bcmp`) for every limb count up to the
    /// inline limit and past it, with a difference planted in each limb of each plane (and none).
    #[test]
    fn ne_pl_matches_the_slice_compare_at_every_limb() {
        for k in 1..=20usize {
            let v: Vec<u64> = (0..k)
                .map(|i| 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(i as u64 + 1))
                .collect();
            let u: Vec<u64> = (0..k)
                .map(|i| 0xc2b2_ae3d_27d4_eb4fu64.wrapping_mul(i as u64 + 3))
                .collect();
            let mut n: Vec<u64> = v.iter().chain(u.iter()).copied().collect();
            assert!(!ne_pl(&v, &u, &n) && !ne_pl_bcmp(&v, &u, &n), "k={k} equal");
            for pos in 0..2 * k {
                for bit in [0, 31, 63] {
                    n[pos] ^= 1u64 << bit;
                    assert!(
                        ne_pl(&v, &u, &n) && ne_pl_bcmp(&v, &u, &n),
                        "k={k} pos={pos} bit={bit}"
                    );
                    n[pos] ^= 1u64 << bit;
                }
            }
        }
    }
}
