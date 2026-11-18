// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Four-state values as plane arithmetic at the value's own width (lane v8-xform).
//!
//! [`Qn<T, W>`] is a value of `W` bits held as two planes of the storage type `T` (`u8`, `u16`,
//! `u32`, `u64`, `u128`, or [`L<K>`], `K` 64-bit limbs, above 128 bits): per bit `(v, u)`: `(0,0)` is
//! 0, `(1,0)` is 1, `(0,1)` is X, `(1,1)` is Z; the bits of both planes at and above `W` are
//! zero. The width and the operator are known when the generated code is compiled (const
//! generics, `#[inline(always)]` methods), so an operation is the straight-line plane formula of
//! the LRM table (11.4.x, Table 11-*) at the width of the value: no run-time operator, no `u128`
//! for a 1-bit value, no allocation, no `BitVec`.
//!
//! The semantics are those of [`super::quad::Q`] and [`super::ops`] on `BitVec`, bit for bit
//! (`tests/qp_diff.rs` compares every operator over random four-state operands at widths 1, 7, 32,
//! 33, 64, 65, 128 and 200, and the conversions between widths). Operands of a binary operation
//! have the same type: the generated code extends them first (`ext`/`sext`), as `ops::bin`
//! does, and fits the result (`fit4`/`fit2`).

#![allow(clippy::should_implement_trait, clippy::needless_range_loop)]

use super::bitvec::{Bit, BitVec};
use super::ops::{self, Bop, Uop};

/// A plane: an unsigned integer of `BITS` bits (`u8`..`u128` or [`L`]).
pub trait Pl: Copy + PartialEq + Eq + core::fmt::Debug {
    /// Number of 64-bit limbs of the storage.
    const LIMBS: usize;
    /// Bits of the storage.
    const BITS: u32;
    fn zero() -> Self;
    /// Limb `i` (0 beyond the storage).
    fn limb(&self, i: usize) -> u64;
    /// Set limb `i` to `x` (a limb beyond the storage is dropped).
    fn set_limb(&mut self, i: usize, x: u64);
    /// The plane whose limb `i` is `f(i)` (limbs beyond the storage are dropped).
    fn from_limbs(f: impl Fn(usize) -> u64) -> Self;
    /// The plane whose limbs 0 and 1 are `a` and `b` (the rest zero, limbs beyond the storage dropped): [`Pl::from_limbs`] for a
    /// caller that has both limbs at hand, without a closure (a closure that the optimiser leaves out of line costs a call per limb).
    #[inline(always)]
    fn from_two(a: u64, b: u64) -> Self {
        Self::from_limbs(move |i| {
            if i == 0 {
                a
            } else if i == 1 {
                b
            } else {
                0
            }
        })
    }
    fn and(self, o: Self) -> Self;
    fn or(self, o: Self) -> Self;
    fn xor(self, o: Self) -> Self;
    fn not(self) -> Self;
    /// `self << n`, zero when `n >= BITS`.
    fn shl(self, n: u32) -> Self;
    /// `self >> n`, zero when `n >= BITS`.
    fn shr(self, n: u32) -> Self;
    fn add(self, o: Self) -> Self;
    fn sub(self, o: Self) -> Self;
    fn mul(self, o: Self) -> Self;
    fn is_zero(self) -> bool;
    /// Unsigned `self < o`.
    fn ult(self, o: Self) -> bool;
    fn count_ones(self) -> u32;
    /// Unsigned quotient and remainder (the divisor is not zero).
    fn udivrem(self, o: Self) -> (Self, Self);
    /// The low `w` bits set (`w <= BITS`).
    fn mask(w: u32) -> Self;
    #[inline(always)]
    fn one() -> Self {
        Self::from_limbs(|i| u64::from(i == 0))
    }
    /// Bit `i` (false at and above `BITS`).
    #[inline(always)]
    fn bit(self, i: u32) -> bool {
        self.shr(i).limb(0) & 1 != 0
    }
    #[inline(always)]
    fn andn(self, o: Self) -> Self {
        self.and(o.not())
    }
    /// Convert to another plane type: zero-extended or truncated.
    #[inline(always)]
    fn cvt<U: Pl>(self) -> U {
        if U::LIMBS <= 2 {
            U::from_two(self.limb(0), self.limb(1))
        } else {
            U::from_limbs(|i| self.limb(i))
        }
    }
}

macro_rules! pl_int {
    ($t:ty, $limbs:expr) => {
        impl Pl for $t {
            const LIMBS: usize = $limbs;
            const BITS: u32 = <$t>::BITS;
            #[inline(always)]
            fn zero() -> Self {
                0
            }
            #[inline(always)]
            fn limb(&self, i: usize) -> u64 {
                if i == 0 {
                    *self as u64
                } else if i == 1 && <$t>::BITS > 64 {
                    ((*self as u128) >> 64) as u64
                } else {
                    0
                }
            }
            #[inline(always)]
            fn set_limb(&mut self, i: usize, x: u64) {
                if i == 0 {
                    *self = if <$t>::BITS > 64 {
                        (*self & !(u64::MAX as $t)) | (x as $t)
                    } else {
                        x as $t
                    };
                } else if i == 1 && <$t>::BITS > 64 {
                    *self = (*self & (u64::MAX as $t)) | (((x as u128) << 64) as $t);
                }
            }
            #[inline(always)]
            fn from_limbs(f: impl Fn(usize) -> u64) -> Self {
                let lo = f(0) as $t;
                if <$t>::BITS > 64 {
                    lo | (((f(1) as u128) << 64) as $t)
                } else {
                    lo
                }
            }
            #[inline(always)]
            fn from_two(a: u64, b: u64) -> Self {
                let lo = a as $t;
                if <$t>::BITS > 64 {
                    lo | (((b as u128) << 64) as $t)
                } else {
                    let _ = b;
                    lo
                }
            }
            #[inline(always)]
            fn and(self, o: Self) -> Self {
                self & o
            }
            #[inline(always)]
            fn or(self, o: Self) -> Self {
                self | o
            }
            #[inline(always)]
            fn xor(self, o: Self) -> Self {
                self ^ o
            }
            #[inline(always)]
            fn not(self) -> Self {
                !self
            }
            #[inline(always)]
            fn shl(self, n: u32) -> Self {
                if n >= <$t>::BITS { 0 } else { self << n }
            }
            #[inline(always)]
            fn shr(self, n: u32) -> Self {
                if n >= <$t>::BITS { 0 } else { self >> n }
            }
            #[inline(always)]
            fn add(self, o: Self) -> Self {
                self.wrapping_add(o)
            }
            #[inline(always)]
            fn sub(self, o: Self) -> Self {
                self.wrapping_sub(o)
            }
            #[inline(always)]
            fn mul(self, o: Self) -> Self {
                self.wrapping_mul(o)
            }
            #[inline(always)]
            fn is_zero(self) -> bool {
                self == 0
            }
            #[inline(always)]
            fn ult(self, o: Self) -> bool {
                self < o
            }
            #[inline(always)]
            fn count_ones(self) -> u32 {
                <$t>::count_ones(self)
            }
            #[inline(always)]
            fn udivrem(self, o: Self) -> (Self, Self) {
                (self / o, self % o)
            }
            #[inline(always)]
            fn mask(w: u32) -> Self {
                if w >= <$t>::BITS {
                    !0
                } else {
                    ((1 as $t) << w) - 1
                }
            }
        }
    };
}
pl_int!(u8, 1);
pl_int!(u16, 1);
pl_int!(u32, 1);
pl_int!(u64, 1);
pl_int!(u128, 2);

/// `K` 64-bit limbs, least significant first: a plane of more than 128 bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct L<const K: usize>(pub [u64; K]);

impl<const K: usize> Pl for L<K> {
    const LIMBS: usize = K;
    const BITS: u32 = 64 * K as u32;
    #[inline(always)]
    fn zero() -> Self {
        L([0; K])
    }
    #[inline(always)]
    fn limb(&self, i: usize) -> u64 {
        if i < K { self.0[i] } else { 0 }
    }
    #[inline(always)]
    fn set_limb(&mut self, i: usize, x: u64) {
        if i < K {
            self.0[i] = x;
        }
    }
    #[inline(always)]
    fn from_limbs(f: impl Fn(usize) -> u64) -> Self {
        // a plain loop: `core::array::from_fn` stays an out-of-line call for the larger arrays
        let mut a = [0u64; K];
        for i in 0..K {
            a[i] = f(i);
        }
        L(a)
    }
    #[inline(always)]
    fn and(mut self, o: Self) -> Self {
        for i in 0..K {
            self.0[i] &= o.0[i];
        }
        self
    }
    #[inline(always)]
    fn or(mut self, o: Self) -> Self {
        for i in 0..K {
            self.0[i] |= o.0[i];
        }
        self
    }
    #[inline(always)]
    fn xor(mut self, o: Self) -> Self {
        for i in 0..K {
            self.0[i] ^= o.0[i];
        }
        self
    }
    #[inline(always)]
    fn not(mut self) -> Self {
        for i in 0..K {
            self.0[i] = !self.0[i];
        }
        self
    }
    #[inline(always)]
    fn shl(self, n: u32) -> Self {
        if n >= Self::BITS {
            return Self::zero();
        }
        let (ws, bs) = ((n / 64) as usize, n % 64);
        let mut r = [0u64; K];
        for i in ws..K {
            let s = i - ws;
            let mut x = self.0[s] << bs;
            if bs > 0 && s > 0 {
                x |= self.0[s - 1] >> (64 - bs);
            }
            r[i] = x;
        }
        L(r)
    }
    #[inline(always)]
    fn shr(self, n: u32) -> Self {
        if n >= Self::BITS {
            return Self::zero();
        }
        let (ws, bs) = ((n / 64) as usize, n % 64);
        let mut r = [0u64; K];
        for i in 0..K - ws {
            let s = i + ws;
            let mut x = self.0[s] >> bs;
            if bs > 0 && s + 1 < K {
                x |= self.0[s + 1] << (64 - bs);
            }
            r[i] = x;
        }
        L(r)
    }
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        let mut r = [0u64; K];
        let mut c = false;
        for i in 0..K {
            let (s1, c1) = self.0[i].overflowing_add(o.0[i]);
            let (s2, c2) = s1.overflowing_add(u64::from(c));
            r[i] = s2;
            c = c1 | c2;
        }
        L(r)
    }
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        let mut r = [0u64; K];
        let mut b = false;
        for i in 0..K {
            let (s1, b1) = self.0[i].overflowing_sub(o.0[i]);
            let (s2, b2) = s1.overflowing_sub(u64::from(b));
            r[i] = s2;
            b = b1 | b2;
        }
        L(r)
    }
    #[inline(always)]
    fn mul(self, o: Self) -> Self {
        let mut r = [0u64; K];
        for i in 0..K {
            let mut carry = 0u128;
            for j in 0..K - i {
                let t = u128::from(self.0[i]) * u128::from(o.0[j]) + u128::from(r[i + j]) + carry;
                r[i + j] = t as u64;
                carry = t >> 64;
            }
        }
        L(r)
    }
    #[inline(always)]
    fn is_zero(self) -> bool {
        let mut a = 0u64;
        for i in 0..K {
            a |= self.0[i];
        }
        a == 0
    }
    #[inline(always)]
    fn ult(self, o: Self) -> bool {
        for i in (0..K).rev() {
            if self.0[i] != o.0[i] {
                return self.0[i] < o.0[i];
            }
        }
        false
    }
    #[inline(always)]
    fn count_ones(self) -> u32 {
        let mut n = 0;
        for i in 0..K {
            n += self.0[i].count_ones();
        }
        n
    }
    fn udivrem(self, o: Self) -> (Self, Self) {
        // shift and subtract; a remainder that overflows the plane is above any divisor
        let (mut q, mut r) = ([0u64; K], Self::zero());
        for i in (0..Self::BITS).rev() {
            let top = r.bit(Self::BITS - 1);
            r = r.shl(1);
            r.0[0] |= (self.0[(i / 64) as usize] >> (i % 64)) & 1;
            if top || !r.ult(o) {
                r = r.sub(o);
                q[(i / 64) as usize] |= 1 << (i % 64);
            }
        }
        (L(q), r)
    }
    #[inline(always)]
    fn mask(w: u32) -> Self {
        let mut r = [0u64; K];
        for (i, x) in r.iter_mut().enumerate() {
            let lo = 64 * i as u32;
            *x = if w >= lo + 64 {
                !0
            } else if w <= lo {
                0
            } else {
                (1u64 << (w - lo)) - 1
            };
        }
        L(r)
    }
}

/// An all-zero plane for the folded unknown-plane reads of the tier-S ceiling build (`carc-codegen-native::ceil`, lane v10-light): a
/// load from it is the constant zero, so the operators of a hot unit fold to their value forms.
pub static ZEROS: [u64; 1024] = [0; 1024];

/// A one-bit value.
pub type B1 = Qn<u8, 1>;

/// A four-state value of `W` bits in two planes of the storage type `T` (see the module doc).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Qn<T: Pl, const W: u32> {
    pub v: T,
    pub u: T,
}

/// The one-bit result of a four-state predicate: 0, 1 or X.
#[inline(always)]
fn bit1(v: bool, u: bool) -> B1 {
    B1 {
        v: u8::from(v),
        u: u8::from(u),
    }
}

impl<T: Pl, const W: u32> Qn<T, W> {
    /// The mask of the low `W` bits.
    #[inline(always)]
    pub fn m() -> T {
        T::mask(W)
    }
    /// From planes; the bits at and above `W` are dropped.
    #[inline(always)]
    pub fn new(v: T, u: T) -> Self {
        let m = Self::m();
        Qn {
            v: v.and(m),
            u: u.and(m),
        }
    }
    /// From planes already masked to `W` bits (constants).
    #[inline(always)]
    pub const fn raw(v: T, u: T) -> Self {
        Qn { v, u }
    }
    /// A known value.
    #[inline(always)]
    pub fn known(v: T) -> Self {
        Self::new(v, T::zero())
    }
    /// Every bit X.
    #[inline(always)]
    pub fn all_x() -> Self {
        Qn {
            v: T::zero(),
            u: Self::m(),
        }
    }
    /// Every bit zero.
    #[inline(always)]
    pub fn zero() -> Self {
        Qn {
            v: T::zero(),
            u: T::zero(),
        }
    }

    // ---- conversions ------------------------------------------------------------------------

    /// Zero-extended or truncated to the type `Qn<U, W2>` (a Z stays Z).
    #[inline(always)]
    pub fn ext<U: Pl, const W2: u32>(self) -> Qn<U, W2> {
        Qn::<U, W2>::new(self.v.cvt::<U>(), self.u.cvt::<U>())
    }
    /// Sign-extended (the MSB, also X and Z, repeats) or truncated.
    #[inline(always)]
    pub fn sext<U: Pl, const W2: u32>(self) -> Qn<U, W2> {
        let r = self.ext::<U, W2>();
        if W2 > W && W > 0 {
            let extra = Qn::<U, W2>::m().andn(U::mask(W));
            let fv = self.v.bit(W - 1);
            let fu = self.u.bit(W - 1);
            Qn {
                v: if fv { r.v.or(extra) } else { r.v },
                u: if fu { r.u.or(extra) } else { r.u },
            }
        } else {
            r
        }
    }
    /// `ops::fit` of a four-state type: width only.
    #[inline(always)]
    pub fn fit4<U: Pl, const W2: u32>(self) -> Qn<U, W2> {
        self.ext::<U, W2>()
    }
    /// `ops::fit` of a two-state type: width, X and Z read as 0.
    #[inline(always)]
    pub fn fit2<U: Pl, const W2: u32>(self) -> Qn<U, W2> {
        let r = self.ext::<U, W2>();
        Qn {
            v: r.v.andn(r.u),
            u: U::zero(),
        }
    }
    /// `ops::sext` of a four-state type.
    #[inline(always)]
    pub fn sext_fit4<U: Pl, const W2: u32>(self) -> Qn<U, W2> {
        self.sext::<U, W2>()
    }
    /// `ops::sext` of a two-state type.
    #[inline(always)]
    pub fn sext_fit2<U: Pl, const W2: u32>(self) -> Qn<U, W2> {
        let r = self.sext::<U, W2>();
        Qn {
            v: r.v.andn(r.u),
            u: U::zero(),
        }
    }
    /// The value plane of a two-state reading (X and Z as 0): the native two-state value.
    #[inline(always)]
    pub fn known_v(self) -> T {
        self.v.andn(self.u)
    }
    /// Any X or Z bit?
    #[inline(always)]
    pub fn has_unknown(self) -> bool {
        !self.u.is_zero()
    }
    /// `BitVec::truth`: One if any bit is 1, Zero if all bits are 0, else X.
    #[inline(always)]
    pub fn truth(self) -> Bit {
        if !self.v.andn(self.u).is_zero() {
            Bit::One
        } else if !self.u.is_zero() {
            Bit::X
        } else {
            Bit::Zero
        }
    }
    /// Does a branch on this value take the true side?
    #[inline(always)]
    pub fn is_one(self) -> bool {
        !self.v.andn(self.u).is_zero()
    }
    /// Is every bit a known 0 (the value `truth()` calls `Bit::Zero`)?
    #[inline(always)]
    pub fn is_zero_known(self) -> bool {
        self.v.or(self.u).is_zero()
    }
    /// The vector (for the operations and the formatting that stay on `BitVec`).
    pub fn to_bv(self) -> BitVec {
        let k = W.div_ceil(64).max(1) as usize;
        if k <= 2 {
            // no heap vector for the narrow values of the dynamic bodies
            let v = [self.v.limb(0), self.v.limb(1)];
            let u = [self.u.limb(0), self.u.limb(1)];
            return BitVec::from_planes(W, &v[..k], &u[..k]);
        }
        let v: Vec<u64> = (0..k).map(|i| self.v.limb(i)).collect();
        let u: Vec<u64> = (0..k).map(|i| self.u.limb(i)).collect();
        BitVec::from_planes(W, &v, &u)
    }
    /// From a vector of `W` bits (a vector of another width is fitted).
    pub fn from_bv(b: &BitVec) -> Self {
        let (v, u) = (b.val_plane(), b.unk_plane());
        Self::new(
            T::from_limbs(|i| v.get(i).copied().unwrap_or(0)),
            T::from_limbs(|i| u.get(i).copied().unwrap_or(0)),
        )
    }
    /// From the packed field of a native two-plane variable of at most 64 bits: the value
    /// plane in the low `W` bits, the unknown plane above them.
    #[inline(always)]
    pub fn from_packed<P: Pl>(p: P) -> Self {
        Self::new(p.cvt::<T>(), p.shr(W).cvt::<T>())
    }
    /// From the limbs of a wide two-plane field (`2K` limbs: the value limbs, then the unknown limbs).
    #[inline(always)]
    pub fn from_field(f: &[u64]) -> Self {
        let k = W.div_ceil(64) as usize;
        Qn {
            v: T::from_limbs(|i| if i < k { f[i] } else { 0 }),
            u: T::from_limbs(|i| if i < k { f[k + i] } else { 0 }),
        }
    }
    /// From the two planes of a split wide variable (`K` limbs each): [`Qn::from_field`] without the packed copy.
    #[inline(always)]
    pub fn from_planes(v: &[u64], u: &[u64]) -> Self {
        let k = W.div_ceil(64) as usize;
        Qn {
            v: T::from_limbs(|i| if i < k { v[i] } else { 0 }),
            u: T::from_limbs(|i| if i < k { u[i] } else { 0 }),
        }
    }
    /// Store into the two planes of a split wide variable; whether the unknown plane is not zero.
    #[inline(always)]
    pub fn to_planes(self, v: &mut [u64], u: &mut [u64]) -> bool {
        let k = W.div_ceil(64) as usize;
        for i in 0..k {
            v[i] = self.v.limb(i);
            u[i] = self.u.limb(i);
        }
        !self.u.is_zero()
    }
    /// [`Qn::to_planes`] of the value plane only: the unknown plane of the variable is known to be zero and stays so (the folded
    /// stores of the tier-S ceiling build, `carc-codegen-native::ceil`, lane v10-light2). Returns `false`.
    #[inline(always)]
    pub fn to_planes_v(self, v: &mut [u64]) -> bool {
        let k = W.div_ceil(64) as usize;
        for i in 0..k {
            v[i] = self.v.limb(i);
        }
        false
    }
    /// Store into a wide two-plane field (see [`Qn::from_field`]).
    #[inline(always)]
    pub fn to_field(self, f: &mut [u64]) {
        let k = W.div_ceil(64) as usize;
        for i in 0..k {
            f[i] = self.v.limb(i);
            f[k + i] = self.u.limb(i);
        }
    }

    // ---- unary ------------------------------------------------------------------------------

    /// `~a`: Z reads as X.
    #[inline(always)]
    pub fn not(self) -> Self {
        Qn {
            v: self.v.not().andn(self.u).and(Self::m()),
            u: self.u,
        }
    }
    /// `-a`: all X when any bit is unknown.
    #[inline(always)]
    pub fn neg(self) -> Self {
        if !self.u.is_zero() {
            Self::all_x()
        } else {
            Self::new(self.v.not().add(T::one()), T::zero())
        }
    }
    #[inline(always)]
    pub fn red_and(self) -> B1 {
        let any_zero = W > 0 && !self.v.not().andn(self.u).and(Self::m()).is_zero();
        let unk = !self.u.is_zero();
        bit1(!any_zero & !unk, !any_zero & unk)
    }
    #[inline(always)]
    pub fn red_or(self) -> B1 {
        let one = self.is_one();
        let unk = !self.u.is_zero();
        bit1(one, !one & unk)
    }
    #[inline(always)]
    pub fn red_xor(self) -> B1 {
        let unk = !self.u.is_zero();
        bit1(!unk && self.v.count_ones() % 2 == 1, unk)
    }
    #[inline(always)]
    pub fn log_not(self) -> B1 {
        let one = self.is_one();
        let unk = !self.u.is_zero();
        bit1(!one & !unk, !one & unk)
    }

    // ---- binary (both operands of the type) -------------------------------------------------

    #[inline(always)]
    pub fn and(self, b: Self) -> Self {
        // lane v9-xplane: plane-closed, no complement and no mask (both operands hold zero planes at and above `W`): the result is 1
        // where both bits are known 1, X where an operand bit is unknown and neither is a known 0 (`v | u` clear), else 0 or
        // 1 as known (an X is `(0, 1)` in the result whatever the operand was: a Z reads as X)
        let u = self.u.or(b.u);
        Qn {
            v: self.v.and(b.v).andn(u),
            u: u.and(self.v.or(self.u)).and(b.v.or(b.u)),
        }
    }
    #[inline(always)]
    pub fn or(self, b: Self) -> Self {
        // lane v9-xplane: 1 where an operand bit is a known 1, X where an operand bit is unknown and none is a known 1, else 0
        let one = self.v.andn(self.u).or(b.v.andn(b.u));
        Qn {
            v: one,
            u: self.u.or(b.u).andn(one),
        }
    }
    #[inline(always)]
    pub fn xor(self, b: Self) -> Self {
        let u = self.u.or(b.u);
        Qn {
            v: self.v.xor(b.v).andn(u),
            u,
        }
    }
    #[inline(always)]
    pub fn xnor(self, b: Self) -> Self {
        self.xor(b).not()
    }
    #[inline(always)]
    pub fn add(self, b: Self) -> Self {
        if !self.u.or(b.u).is_zero() {
            Self::all_x()
        } else {
            Self::new(self.v.add(b.v), T::zero())
        }
    }
    #[inline(always)]
    pub fn sub(self, b: Self) -> Self {
        if !self.u.or(b.u).is_zero() {
            Self::all_x()
        } else {
            Self::new(self.v.sub(b.v), T::zero())
        }
    }
    #[inline(always)]
    pub fn mul(self, b: Self) -> Self {
        if !self.u.or(b.u).is_zero() {
            Self::all_x()
        } else {
            Self::new(self.v.mul(b.v), T::zero())
        }
    }
    /// `a / b`, truncating toward zero (`signed`: two's complement operands); a division by zero is all X.
    #[inline(always)]
    pub fn div(self, b: Self, signed: bool) -> Self {
        self.divmod(b, signed, false)
    }
    /// `a % b`, with the sign of the dividend; a modulus by zero is all X.
    #[inline(always)]
    pub fn rem(self, b: Self, signed: bool) -> Self {
        self.divmod(b, signed, true)
    }
    #[inline(always)]
    fn divmod(self, b: Self, signed: bool, want_rem: bool) -> Self {
        if !self.u.or(b.u).is_zero() || b.v.is_zero() {
            return Self::all_x();
        }
        let neg = |x: T| x.not().add(T::one()).and(Self::m());
        let (an, bn) = (signed && self.sign(), signed && b.sign());
        let ua = if an { neg(self.v) } else { self.v };
        let ub = if bn { neg(b.v) } else { b.v };
        let (q, r) = ua.udivrem(ub);
        let v = if want_rem {
            if an { neg(r) } else { r }
        } else if an != bn {
            neg(q)
        } else {
            q
        };
        Self::new(v, T::zero())
    }
    /// `a == b`.
    #[inline(always)]
    pub fn eq(self, b: Self) -> B1 {
        let known = self.u.or(b.u).not();
        let mismatch = !self.v.xor(b.v).and(known).is_zero();
        let unk = !self.u.or(b.u).is_zero();
        bit1(!mismatch && !unk, !mismatch && unk)
    }
    #[inline(always)]
    pub fn ne(self, b: Self) -> B1 {
        self.eq(b).log_not()
    }
    /// `a === b`.
    #[inline(always)]
    pub fn case_eq(self, b: Self) -> B1 {
        bit1(self == b, false)
    }
    #[inline(always)]
    pub fn case_ne(self, b: Self) -> B1 {
        bit1(self != b, false)
    }
    /// `a ==? b`: X and Z bits of `b` are wildcards.
    #[inline(always)]
    pub fn wild_eq(self, b: Self) -> B1 {
        let rel = b.u.not().and(Self::m());
        let bad_x = rel.and(self.u);
        let bad_d = rel.andn(self.u).and(self.v.xor(b.v));
        // As for `==` (11.4.6: "compared as for the logical equality"): one known mismatch anywhere
        // gives 0 whatever the other bits are; otherwise an X/Z left bit against a non-wildcard gives X.
        if !bad_d.is_zero() {
            return bit1(false, false);
        }
        bit1(bad_x.is_zero(), !bad_x.is_zero())
    }
    #[inline(always)]
    pub fn wild_ne(self, b: Self) -> B1 {
        self.wild_eq(b).log_not()
    }
    /// Sign bit (the MSB of the value plane).
    #[inline(always)]
    fn sign(self) -> bool {
        W > 0 && self.v.bit(W - 1)
    }
    /// Known-value `a < b` (unsigned): X when an operand has an unknown bit.
    #[inline(always)]
    pub fn lt(self, b: Self) -> B1 {
        let unk = !self.u.or(b.u).is_zero();
        bit1(!unk && self.v.ult(b.v), unk)
    }
    #[inline(always)]
    pub fn le(self, b: Self) -> B1 {
        let unk = !self.u.or(b.u).is_zero();
        bit1(!unk && !b.v.ult(self.v), unk)
    }
    #[inline(always)]
    pub fn gt(self, b: Self) -> B1 {
        let unk = !self.u.or(b.u).is_zero();
        bit1(!unk && b.v.ult(self.v), unk)
    }
    #[inline(always)]
    pub fn ge(self, b: Self) -> B1 {
        let unk = !self.u.or(b.u).is_zero();
        bit1(!unk && !self.v.ult(b.v), unk)
    }
    /// Signed `a < b` (both operands signed, sign-extended to this type's width).
    #[inline(always)]
    fn lt_known_s(self, b: Self) -> bool {
        let (sa, sb) = (self.sign(), b.sign());
        if sa != sb { sa } else { self.v.ult(b.v) }
    }
    #[inline(always)]
    pub fn lt_s(self, b: Self) -> B1 {
        let unk = !self.u.or(b.u).is_zero();
        bit1(!unk && self.lt_known_s(b), unk)
    }
    #[inline(always)]
    pub fn le_s(self, b: Self) -> B1 {
        let unk = !self.u.or(b.u).is_zero();
        bit1(!unk && !b.lt_known_s(self), unk)
    }
    #[inline(always)]
    pub fn gt_s(self, b: Self) -> B1 {
        let unk = !self.u.or(b.u).is_zero();
        bit1(!unk && b.lt_known_s(self), unk)
    }
    #[inline(always)]
    pub fn ge_s(self, b: Self) -> B1 {
        let unk = !self.u.or(b.u).is_zero();
        bit1(!unk && !self.lt_known_s(b), unk)
    }
    /// The truth of a whole vector as `(one, unknown)`.
    #[inline(always)]
    fn tv(self) -> (bool, bool) {
        let one = self.is_one();
        (one, !one & !self.u.is_zero())
    }
    /// `a && b` (the operands need not have the same type: use [`Qn::tr`]).
    #[inline(always)]
    pub fn log_and<U: Pl, const W2: u32>(self, b: Qn<U, W2>) -> B1 {
        let ((ao, au), (bo, bu)) = (self.tv(), b.tv());
        // (non-short-circuit `&` / `|` on the flags: the operands are data-dependent X/known mixes, a branch per test mispredicts)
        let zero = (!ao & !au) | (!bo & !bu);
        let one = ao & bo;
        bit1(one, !zero & !one)
    }
    #[inline(always)]
    pub fn log_or<U: Pl, const W2: u32>(self, b: Qn<U, W2>) -> B1 {
        let ((ao, au), (bo, bu)) = (self.tv(), b.tv());
        let one = ao | bo;
        bit1(one, !one & (au | bu))
    }
    /// `a -> b`.
    #[inline(always)]
    pub fn log_impl<U: Pl, const W2: u32>(self, b: Qn<U, W2>) -> B1 {
        self.log_not().log_or(b)
    }
    /// `a <-> b`.
    #[inline(always)]
    pub fn log_equiv<U: Pl, const W2: u32>(self, b: Qn<U, W2>) -> B1 {
        let p = self.log_not().log_or(b);
        let q = b.log_not().log_or(self);
        p.log_and(q)
    }

    // ---- shifts (the amount `n` has any type) -----------------------------------------------

    /// The shift amount: `None` when unknown, `u64::MAX` when it does not fit 32 bits.
    #[inline(always)]
    fn amount(self) -> Option<u64> {
        if !self.u.is_zero() {
            None
        } else if !self.v.shr(32).is_zero() {
            Some(u64::MAX)
        } else {
            Some(self.v.limb(0))
        }
    }
    #[inline(always)]
    pub fn shl<U: Pl, const W2: u32>(self, n: Qn<U, W2>) -> Self {
        let Some(n) = n.amount() else {
            return Self::all_x();
        };
        if n < u64::from(W) {
            Self::new(self.v.shl(n as u32), self.u.shl(n as u32))
        } else {
            Self::zero()
        }
    }
    #[inline(always)]
    pub fn shr<U: Pl, const W2: u32>(self, n: Qn<U, W2>) -> Self {
        let Some(n) = n.amount() else {
            return Self::all_x();
        };
        if n < u64::from(W) {
            Self::new(self.v.shr(n as u32), self.u.shr(n as u32))
        } else {
            Self::zero()
        }
    }
    /// `a >>> n` of a signed operand: the MSB (also X and Z) repeats.
    #[inline(always)]
    pub fn shrs<U: Pl, const W2: u32>(self, n: Qn<U, W2>) -> Self {
        let Some(n) = n.amount() else {
            return Self::all_x();
        };
        let n = n.min(u64::from(W)) as u32;
        let (fv, fu) = if W == 0 {
            (false, true)
        } else {
            (self.v.bit(W - 1), self.u.bit(W - 1))
        };
        let top = Self::m().andn(T::mask(W - n));
        let low = T::mask(W - n);
        Qn {
            v: self.v.shr(n).and(low).or(if fv { top } else { T::zero() }),
            u: self.u.shr(n).and(low).or(if fu { top } else { T::zero() }),
        }
    }

    // ---- selection, concatenation, conditional --------------------------------------------

    /// Bit `i`; out of range reads X.
    pub fn bit_at(self, i: u32) -> Bit {
        if i >= W {
            return Bit::X;
        }
        match (self.v.bit(i), self.u.bit(i)) {
            (false, false) => Bit::Zero,
            (true, false) => Bit::One,
            (false, true) => Bit::X,
            (true, true) => Bit::Z,
        }
    }
    /// `BitVec::sel`: bits `[lsb +: W2]`; the bits outside the source read X.
    #[inline(always)]
    pub fn sel<U: Pl, const W2: u32>(&self, lsb: i64) -> Qn<U, W2> {
        if W2 == 0 {
            return Qn::<U, W2>::zero();
        }
        if lsb >= 0 && (lsb as u64) + u64::from(W2) <= u64::from(W) {
            let l = lsb as u32;
            if T::LIMBS > 2 {
                // a wide source: the limbs of the result by word shifts, not a shift of every limb of the source
                // (the 25 limbs of OpenTitan's keccak state for a one-bit select; lane v9-otfast)
                // lane v10-qops: two limb reads (the second clamped to the last limb) and a funnel shift per result limb, no `sh == 0` branch
                // and no per-limb range test (`q + i` is inside the source for the limbs the select covers, `i < nl`)
                let (q, sh) = ((l / 64) as usize, l % 64);
                let nl = (W2 as usize).div_ceil(64);
                let g = |p: &T, i: usize| -> u64 {
                    if i >= nl {
                        return 0;
                    }
                    let (lo, hi) = (p.limb(q + i), p.limb((q + i + 1).min(T::LIMBS - 1)));
                    (((u128::from(hi) << 64) | u128::from(lo)) >> sh) as u64
                };
                return Qn::<U, W2>::new(
                    U::from_limbs(|i| g(&self.v, i)),
                    U::from_limbs(|i| g(&self.u, i)),
                );
            }
            Qn::<U, W2>::new(self.v.shr(l).cvt::<U>(), self.u.shr(l).cvt::<U>())
        } else {
            self.sel_slow::<U, W2>(lsb)
        }
    }
    #[cold]
    #[inline(never)]
    fn sel_slow<U: Pl, const W2: u32>(&self, lsb: i64) -> Qn<U, W2> {
        let (mut v, mut u) = (U::zero(), U::zero());
        for i in 0..W2 {
            let src = lsb.saturating_add(i64::from(i));
            let b = if src < 0 {
                Bit::X
            } else {
                self.bit_at(src.min(i64::from(u32::MAX)) as u32)
            };
            let (bv, bu) = match b {
                Bit::Zero => (false, false),
                Bit::One => (true, false),
                Bit::X => (false, true),
                Bit::Z => (true, true),
            };
            if bv {
                v = v.or(U::one().shl(i));
            }
            if bu {
                u = u.or(U::one().shl(i));
            }
        }
        Qn::<U, W2>::new(v, u)
    }
    /// `ops::extract` before the fit: `lsb` is the index of the select (`None`: unknown).
    #[inline(always)]
    pub fn extract<U: Pl, const W2: u32>(&self, lsb: Option<i64>) -> Qn<U, W2> {
        match lsb {
            Some(l) => self.sel::<U, W2>(l),
            None => Qn::<U, W2>::all_x(),
        }
    }
    /// `BitVec::set_slice`: the bits `[lsb +: WP]` become `src` (bits outside are dropped).
    #[inline(always)]
    pub fn set_slice<P: Pl, const WP: u32>(self, lsb: i64, src: Qn<P, WP>) -> Self {
        if WP == 0 {
            return self;
        }
        if lsb >= 0 && (lsb as u64) + u64::from(WP) <= u64::from(W) {
            let l = lsb as u32;
            if T::LIMBS > 2 {
                let mut r = self;
                r.set_slice_in(lsb, src);
                return r;
            }
            let m = P::mask(WP).cvt::<T>().shl(l);
            Qn {
                v: self.v.andn(m).or(src.v.cvt::<T>().shl(l)),
                u: self.u.andn(m).or(src.u.cvt::<T>().shl(l)),
            }
        } else {
            self.set_slice_slow(lsb, src)
        }
    }
    /// [`Qn::set_slice`] in place: a wide destination (limbs above 2) merges the limbs the source covers and copies nothing (a 1600-bit
    /// local written one bit at a time was two 400-byte copies per bit; lane v9-otfast).
    #[inline(always)]
    pub fn set_slice_in<P: Pl, const WP: u32>(&mut self, lsb: i64, src: Qn<P, WP>) {
        if T::LIMBS > 2 && WP != 0 && lsb >= 0 && (lsb as u64) + u64::from(WP) <= u64::from(W) {
            let l = lsb as u32;
            let (q, sh) = ((l / 64) as usize, l % 64);
            for j in 0..WP.div_ceil(64) as usize {
                let bits = (WP as usize - 64 * j).min(64);
                let m = if bits == 64 {
                    !0u64
                } else {
                    (1u64 << bits) - 1
                };
                let (sv, su) = (src.v.limb(j) & m, src.u.limb(j) & m);
                let (a, b) = (q + j, q + j + 1);
                self.v
                    .set_limb(a, (self.v.limb(a) & !(m << sh)) | (sv << sh));
                self.u
                    .set_limb(a, (self.u.limb(a) & !(m << sh)) | (su << sh));
                if sh > 0 && sh as usize + bits > 64 {
                    let (mh, vh, uh) = (m >> (64 - sh), sv >> (64 - sh), su >> (64 - sh));
                    self.v.set_limb(b, (self.v.limb(b) & !mh) | vh);
                    self.u.set_limb(b, (self.u.limb(b) & !mh) | uh);
                }
            }
        } else {
            *self = self.set_slice(lsb, src);
        }
    }
    #[cold]
    #[inline(never)]
    fn set_slice_slow<P: Pl, const WP: u32>(self, lsb: i64, src: Qn<P, WP>) -> Self {
        let (mut v, mut u) = (self.v, self.u);
        for i in 0..WP {
            let d = lsb.saturating_add(i64::from(i));
            if d >= 0 && d < i64::from(W) {
                let m = T::one().shl(d as u32);
                v = v.andn(m);
                u = u.andn(m);
                if src.v.bit(i) {
                    v = v.or(m);
                }
                if src.u.bit(i) {
                    u = u.or(m);
                }
            }
        }
        Qn { v, u }
    }
    /// Concatenation: `self | p << off` (the parts of a `{a, b, ..}` are put in turn, from `b` up).
    #[inline(always)]
    pub fn put<P: Pl, const WP: u32>(self, p: Qn<P, WP>, off: u32) -> Self {
        Qn {
            v: self.v.or(p.v.cvt::<T>().shl(off)),
            u: self.u.or(p.u.cvt::<T>().shl(off)),
        }
    }
    /// `{N{a}}` as a value of this type.
    #[inline(always)]
    pub fn rep<P: Pl, const WP: u32>(a: Qn<P, WP>, n: u32) -> Self {
        // Binary doubling: the block `a` is repeated 1, 2, 4, .. times and the blocks the bits of `n` select are
        // placed in turn (log2 n shifts of each plane, not n; `{71{b}}` was 71 shifts of both planes). The result
        // is the one of placing `a` at `k * WP` for `k` in `0..n`.
        if WP == 0 || n == 0 {
            return Self::zero();
        }
        if WP == 1 {
            // `{n{b}}` of one bit: every bit of each plane is that plane's bit (an all-ones or all-zeros limb), cut
            // to the `n` bits of the result (the common case: a 1-bit select enable widened to a data word)
            let (bv, bu) = (a.v.limb(0) & 1, a.u.limb(0) & 1);
            let m = T::mask(n.min(W));
            return Qn {
                v: T::from_limbs(|_| 0u64.wrapping_sub(bv)).and(m),
                u: T::from_limbs(|_| 0u64.wrapping_sub(bu)).and(m),
            };
        }
        let (mut bv, mut bu) = (a.v.cvt::<T>(), a.u.cvt::<T>());
        let (mut rv, mut ru) = (T::zero(), T::zero());
        let (mut off, mut blk, mut m) = (0u32, WP, n);
        loop {
            if m & 1 != 0 {
                rv = rv.or(bv.shl(off));
                ru = ru.or(bu.shl(off));
                off = off.saturating_add(blk);
            }
            m >>= 1;
            if m == 0 {
                break;
            }
            bv = bv.or(bv.shl(blk));
            bu = bu.or(bu.shl(blk));
            blk = blk.saturating_mul(2);
        }
        Qn { v: rv, u: ru }
    }
    /// `c ? a : b` (the arms have the result type); an unknown condition merges per bit (11.4.11).
    #[inline(always)]
    pub fn mux<C: Pl, const WC: u32>(c: Qn<C, WC>, a: Self, b: Self) -> Self {
        // a known select (the common case) picks an arm by a conditional move per plane, not a data-dependent branch; an unknown one
        // takes the branches of the merge (a persistent X goes the same way every time)
        let one = c.is_one();
        if c.u.is_zero() {
            Qn {
                v: if one { a.v } else { b.v },
                u: if one { a.u } else { b.u },
            }
        } else if one {
            a
        } else {
            let u = a.v.xor(b.v).or(a.u.xor(b.u)).or(a.u).and(Self::m());
            Qn { v: a.v.andn(u), u }
        }
    }
    /// `ops::index`: the value as an index, `None` when it has unknown bits or does not fit.
    #[inline(always)]
    pub fn index(self, signed: bool) -> Option<i64> {
        if !self.u.is_zero() {
            return None;
        }
        if signed && self.sign() {
            let mag = self.v.not().add(T::one()).and(Self::m());
            if !mag.shr(64).is_zero() {
                return None;
            }
            let lo = mag.limb(0);
            return if lo <= 1 << 63 {
                Some((lo as i64).wrapping_neg())
            } else {
                None
            };
        }
        if !self.v.shr(63).is_zero() {
            return None;
        }
        Some(self.v.limb(0) as i64)
    }
    /// `ops::case_match` (`MODE`: 0 case, 1 casez, 2 casex, 3 inside).
    #[inline(always)]
    pub fn case_match<const MODE: u8>(self, item: Self) -> bool {
        let diff = self.v.xor(item.v).or(self.u.xor(item.u)).and(Self::m());
        match MODE {
            0 => diff.is_zero(),
            1 => diff
                .andn(self.v.and(self.u))
                .andn(item.v.and(item.u))
                .is_zero(),
            2 => diff.andn(self.u).andn(item.u).is_zero(),
            _ => item
                .u
                .not()
                .and(Self::m())
                .and(self.u.or(self.v.xor(item.v)))
                .is_zero(),
        }
    }
    /// `$countones`: the bits that are 1 (X and Z do not count).
    #[inline(always)]
    pub fn ones(self) -> u32 {
        self.v.andn(self.u).count_ones()
    }
    /// The value of a fully known operand of at most 128 bits (`None` when a bit is X or Z or the value is wider).
    #[inline(always)]
    fn known_u128(self) -> Option<u128> {
        if W == 0 || W > 128 || !self.u.is_zero() {
            return None;
        }
        Some(u128::from(self.v.limb(0)) | (u128::from(self.v.limb(1)) << 64))
    }
    /// A known value of at most 128 bits as a `WR`-bit result.
    #[inline(always)]
    fn from_u128<R: Pl, const WR: u32>(r: u128) -> Qn<R, WR> {
        Qn::<R, WR>::new(
            R::from_limbs(|i| match i {
                0 => r as u64,
                1 => (r >> 64) as u64,
                _ => 0,
            }),
            R::zero(),
        )
    }
    /// Operators without a plane formula (power): known operands of at most 128 bits take `ops::bin_known_fit` in machine words
    /// (what `ops::bin` does on the vectors, without building them); everything else is `ops::bin` on the vectors.
    /// `CARC_NO_QKNOWN=1` (generation time) emits [`Qn::bin_bv_general`] instead.
    #[inline]
    pub fn bin_bv<U: Pl, const W2: u32, R: Pl, const WR: u32>(
        op: Bop,
        a: Self,
        sa: bool,
        b: Qn<U, W2>,
        sb: bool,
        four: bool,
    ) -> Qn<R, WR> {
        if WR != 0
            && let (Some(x), Some(y)) = (a.known_u128(), b.known_u128())
            && let Some(r) = ops::bin_known_fit(op, (x, W, sa), (y, W2, sb), WR)
        {
            return Self::from_u128::<R, WR>(r);
        }
        Self::bin_bv_general::<U, W2, R, WR>(op, a, sa, b, sb, four)
    }
    /// [`Qn::bin_bv`] without the machine-word path.
    #[inline(never)]
    pub fn bin_bv_general<U: Pl, const W2: u32, R: Pl, const WR: u32>(
        op: Bop,
        a: Self,
        sa: bool,
        b: Qn<U, W2>,
        sb: bool,
        four: bool,
    ) -> Qn<R, WR> {
        Qn::<R, WR>::from_bv(&ops::bin(op, &a.to_bv(), sa, &b.to_bv(), sb, WR, four))
    }
    /// `ops::un` on the vector (a known operand of at most 128 bits in machine words).
    #[inline]
    pub fn un_bv<R: Pl, const WR: u32>(op: Uop, a: Self, four: bool) -> Qn<R, WR> {
        if WR != 0
            && let Some(x) = a.known_u128()
        {
            return Self::from_u128::<R, WR>(ops::un_known_fit(op, x, W, WR));
        }
        Qn::<R, WR>::from_bv(&ops::un(op, &a.to_bv(), WR, four))
    }
    /// A case range item `lo <= self <= hi` (LRM 12.5.4 `inside` ranges): true only when the three operands are known
    /// and the value lies in the range (a comparison with an X or Z bit is X, never a match). Known operands of at most
    /// 128 bits are compared in machine words. `CARC_NO_QKNOWN=1` (generation time) emits [`Qn::case_range_general`].
    #[inline]
    pub fn case_range<U: Pl, const W2: u32, X: Pl, const W3: u32>(
        self,
        lo: Qn<U, W2>,
        hi: Qn<X, W3>,
        signed: bool,
    ) -> bool {
        if W != 0 && W <= 128 && W2 <= 128 && W3 <= 128 {
            if !(self.u.is_zero() && lo.u.is_zero() && hi.u.is_zero()) {
                return false;
            }
            let g = |v: T| u128::from(v.limb(0)) | (u128::from(v.limb(1)) << 64);
            return ops::range_known(
                g(self.v),
                W,
                u128::from(lo.v.limb(0)) | (u128::from(lo.v.limb(1)) << 64),
                W2,
                u128::from(hi.v.limb(0)) | (u128::from(hi.v.limb(1)) << 64),
                W3,
                signed,
            );
        }
        self.case_range_general(lo, hi, signed)
    }
    /// [`Qn::case_range`] on the vectors.
    #[inline(never)]
    pub fn case_range_general<U: Pl, const W2: u32, X: Pl, const W3: u32>(
        self,
        lo: Qn<U, W2>,
        hi: Qn<X, W3>,
        signed: bool,
    ) -> bool {
        ops::case_range(&self.to_bv(), &lo.to_bv(), &hi.to_bv(), signed)
    }
}

// ---- reads and writes of parts of wide two-plane fields ---------------------------------------
//
// A wide two-plane native field (`carc-codegen-native` `fast::qf_phys`) is `[u64; 2K]` (`K = ceil(w /
// 64)`): the `K` limbs of the value plane, then the `K` limbs of the unknown plane, both masked to `w`.

impl<T: Pl, const W: u32> Qn<T, W> {
    /// A known value from the low 128 bits `x`.
    #[inline(always)]
    pub fn known_from_u128(x: u128) -> Self {
        Self::new(
            T::from_limbs(|i| match i {
                0 => x as u64,
                1 => (x >> 64) as u64,
                _ => 0,
            }),
            T::zero(),
        )
    }
    /// A known value from limbs (a two-state value of more bits is truncated, fewer zero-extended).
    #[inline(always)]
    pub fn from_known(a: &[u64]) -> Self {
        Self::new(T::from_limbs(|i| a.get(i).copied().unwrap_or(0)), T::zero())
    }
}

/// Bits `[lsb +: W2]` of the two-plane field `f` of logical width `qw` as a value; the bits outside the
/// field read X (LRM 11.5.1). The select reads only the limbs it covers.
#[inline(always)]
pub fn qsel<U: Pl, const W2: u32>(f: &[u64], qw: u32, lsb: i64) -> Qn<U, W2> {
    if W2 > 0 && lsb >= 0 && lsb as u64 + u64::from(W2) <= u64::from(qw) {
        let k = f.len() / 2;
        if W2 <= WIN_MAX && k * 64 >= qw as usize && f.len() == 2 * k {
            // a field of at most 64 bits: the two-limb window of `qsel_pr` (no per-limb bounds branches; lane v9-vx3)
            return qsel_pr::<U, W2>(&f[..k], &f[k..], qw, lsb);
        }
        let (l, sh) = ((lsb as usize) / 64, (lsb as usize % 64) as u32);
        let get = |base: usize, i: usize| -> u64 {
            let lo = f
                .get(base + l + i)
                .copied()
                .filter(|_| l + i < k)
                .unwrap_or(0)
                >> sh;
            let hi = if sh > 0 && l + i + 1 < k {
                f[base + l + i + 1] << (64 - sh)
            } else {
                0
            };
            lo | hi
        };
        Qn::<U, W2>::new(U::from_limbs(|i| get(0, i)), U::from_limbs(|i| get(k, i)))
    } else {
        qsel_slow::<U, W2>(f, qw, lsb)
    }
}

#[cold]
#[inline(never)]
fn qsel_slow<U: Pl, const W2: u32>(f: &[u64], qw: u32, lsb: i64) -> Qn<U, W2> {
    let k = f.len() / 2;
    let (mut v, mut u) = (U::zero(), U::zero());
    for i in 0..W2 {
        let src = lsb.saturating_add(i64::from(i));
        let (bv, bu) = if src < 0 || src >= i64::from(qw) {
            (false, true)
        } else {
            let (l, s) = ((src as usize) / 64, (src as usize % 64) as u32);
            ((f[l] >> s) & 1 != 0, (f[k + l] >> s) & 1 != 0)
        };
        if bv {
            v = v.or(U::one().shl(i));
        }
        if bu {
            u = u.or(U::one().shl(i));
        }
    }
    Qn::<U, W2>::new(v, u)
}

/// Replace the bits `[lsb +: WP]` of both planes of the field `f` (logical width `qw`) by `q`, in place; a select
/// that is not inside the field drops the write (LRM 11.5.1).
#[inline(always)]
pub fn qput<P: Pl, const WP: u32>(f: &mut [u64], qw: u32, lsb: i64, q: Qn<P, WP>) {
    if WP > 0 && lsb >= 0 && lsb as u64 + u64::from(WP) <= u64::from(qw) {
        let k = f.len() / 2;
        let (l0, sh) = ((lsb as usize) / 64, (lsb as usize % 64) as u32);
        for plane in 0..2 {
            let base = plane * k;
            let src = if plane == 0 { q.v } else { q.u };
            for i in 0..(WP as usize).div_ceil(64) {
                let width = (WP - 64 * i as u32).min(64);
                let m = if width == 64 {
                    !0u64
                } else {
                    (1u64 << width) - 1
                };
                let x = src.limb(i) & m;
                let l = l0 + i;
                let e = &mut f[base + l];
                *e = (*e & !(m << sh)) | (x << sh);
                if sh > 0 && u32::from(width as u8) + sh > 64 {
                    let e = &mut f[base + l + 1];
                    *e = (*e & !(m >> (64 - sh))) | (x >> (64 - sh));
                }
            }
        }
    } else {
        qput_slow::<P, WP>(f, qw, lsb, q);
    }
}

#[cold]
#[inline(never)]
fn qput_slow<P: Pl, const WP: u32>(f: &mut [u64], qw: u32, lsb: i64, q: Qn<P, WP>) {
    let k = f.len() / 2;
    for i in 0..WP {
        let d = lsb.saturating_add(i64::from(i));
        if d >= 0 && d < i64::from(qw) {
            let (l, s) = ((d as usize) / 64, (d as usize % 64) as u32);
            f[l] = (f[l] & !(1u64 << s)) | (u64::from(q.v.bit(i)) << s);
            f[k + l] = (f[k + l] & !(1u64 << s)) | (u64::from(q.u.bit(i)) << s);
        }
    }
}

/// Limb `i` of the select that starts at bit `sh` of limb `l` of the plane `p` (`k` limbs): two limb loads, the second clamped to the last
/// limb (bits taken from past the end are above the field, so above the select too), and a funnel shift.
#[inline(always)]
fn qsel_limb(p: &[u64], l: usize, sh: u32, k: usize, i: usize) -> u64 {
    debug_assert!(l + i < k);
    let (a, b) = (l + i, (l + i + 1).min(k - 1));
    // SAFETY: the caller guarantees `l + i < k` (the first bit of the limb lies inside the field) and `p.len() == k`; `b <= k - 1`.
    let (lo, hi) = unsafe { (*p.get_unchecked(a), *p.get_unchecked(b)) };
    (((u128::from(hi) << 64) | u128::from(lo)) >> sh) as u64
}

/// [`qsel`] on the two planes of a split wide variable (`v`: the value limbs, `u`: the unknown limbs, `K` each): no
/// packed copy of the variable is made, only the limbs the select covers are read (lane v8-xslow).
///
/// Lane v10-qops: every limb of the result is two limb loads (the second clamped to the last limb) and one 128-bit funnel shift,
/// no per-limb range branches (the first form tested `l + i < k` and `l + i + 1 < k` per limb and plane, and branched on `sh > 0`: with a
/// run-time offset, which is every select whose index is a value, that was 4 data-dependent branches per limb). With a constant offset
/// LLVM folds the window to the same one or two loads and the shift as before.
#[inline(always)]
pub fn qsel_pl<U: Pl, const W2: u32>(v: &[u64], u: &[u64], qw: u32, lsb: i64) -> Qn<U, W2> {
    if W2 > 0 && lsb >= 0 && lsb as u64 + u64::from(W2) <= u64::from(qw) {
        let k = v.len();
        // (the planes hold the `qw` bits: every limb index below is `< k`, checked here once instead of per limb)
        assert!(u.len() == k && k * 64 >= qw as usize);
        let (l, sh) = ((lsb as usize) / 64, (lsb as usize % 64) as u32);
        // the limbs of the result that hold bits of the select: its first bit of limb `i` is `lsb + 64 i < qw`, so `l + i < k`
        let nl = (W2 as usize).div_ceil(64);
        if U::LIMBS <= 2 {
            // one or two limbs: no closure (an out-of-line closure was 26 % of BlackParrot's instructions once a slow sequence
            // held two copies of its units)
            return Qn::<U, W2>::new(
                U::from_two(
                    qsel_limb(v, l, sh, k, 0),
                    if nl > 1 { qsel_limb(v, l, sh, k, 1) } else { 0 },
                ),
                U::from_two(
                    qsel_limb(u, l, sh, k, 0),
                    if nl > 1 { qsel_limb(u, l, sh, k, 1) } else { 0 },
                ),
            );
        }
        Qn::<U, W2>::new(
            U::from_limbs(|i| if i < nl { qsel_limb(v, l, sh, k, i) } else { 0 }),
            U::from_limbs(|i| if i < nl { qsel_limb(u, l, sh, k, i) } else { 0 }),
        )
    } else {
        qsel_pl_slow::<U, W2>(v, u, qw, lsb)
    }
}

#[cold]
#[inline(never)]
fn qsel_pl_slow<U: Pl, const W2: u32>(v: &[u64], u: &[u64], qw: u32, lsb: i64) -> Qn<U, W2> {
    let (mut rv, mut ru) = (U::zero(), U::zero());
    for i in 0..W2 {
        let src = lsb.saturating_add(i64::from(i));
        let (bv, bu) = if src < 0 || src >= i64::from(qw) {
            (false, true)
        } else {
            let (l, s) = ((src as usize) / 64, (src as usize % 64) as u32);
            ((v[l] >> s) & 1 != 0, (u[l] >> s) & 1 != 0)
        };
        if bv {
            rv = rv.or(U::one().shl(i));
        }
        if bu {
            ru = ru.or(U::one().shl(i));
        }
    }
    Qn::<U, W2>::new(rv, ru)
}

/// A nested select of the two planes of a split wide variable: bits `[lsb2 +: W2]` of the value
/// `[lsb1 +: W1]` of the variable. Equal to `qsel_pl::<_, W1>(.., lsb1).extract::<_, W2>(lsb2)`: when both selects
/// lie inside what they select from it is one select at `lsb1 + lsb2`, else the two are made in turn (a bit outside
/// reads X at either level, LRM 11.5.1). `P1` is the plane type of a `W1`-bit value.
#[inline(always)]
pub fn qsel2_pl<P1: Pl, U: Pl, const W1: u32, const W2: u32>(
    v: &[u64],
    u: &[u64],
    qw: u32,
    lsb1: i64,
    lsb2: i64,
) -> Qn<U, W2> {
    let inner_in = lsb1 >= 0 && lsb1 as u64 + u64::from(W1) <= u64::from(qw);
    let outer_in = lsb2 >= 0 && lsb2 as u64 + u64::from(W2) <= u64::from(W1);
    if inner_in && outer_in {
        qsel_pl::<U, W2>(v, u, qw, lsb1 + lsb2)
    } else {
        qsel_pl::<P1, W1>(v, u, qw, lsb1).sel::<U, W2>(lsb2)
    }
}

/// Replace the bits `[lsb +: WP]` of both planes of a split wide variable (`v`, `u`: `K` limbs each, logical width
/// `qw`) by `q`, in place; a select that is not inside the variable drops the write (LRM 11.5.1). Returns whether `q`
/// has an unknown bit among the bits stored (then the unknown plane of the variable is not zero).
///
/// Lane v10-qops: each limb of `q` is merged into two aligned limbs by [`win_wr`] (the second clamped to the last limb, its mask is then
/// zero), not by a branch on "does this limb straddle" per limb and plane; a constant offset folds to the same single-limb merge.
#[inline(always)]
pub fn qput_pl<P: Pl, const WP: u32>(
    v: &mut [u64],
    u: &mut [u64],
    qw: u32,
    lsb: i64,
    q: Qn<P, WP>,
) -> bool {
    if WP > 0 && lsb >= 0 && lsb as u64 + u64::from(WP) <= u64::from(qw) {
        assert!(v.len() == u.len() && v.len() * 64 >= qw as usize);
        let k = v.len();
        let (l0, sh) = ((lsb as usize) >> 6, (lsb & 63) as u32);
        for i in 0..(WP as usize).div_ceil(64) {
            let width = (WP - 64 * i as u32).min(64);
            let low = if width == 64 { !0u64 } else { (1u64 << width) - 1 };
            let l = l0 + i;
            let l1 = (l + 1).min(k - 1);
            let m = u128::from(low) << sh;
            win_wr(v, l, l1, m, u128::from(q.v.limb(i) & low) << sh);
            win_wr(u, l, l1, m, u128::from(q.u.limb(i) & low) << sh);
        }
        !q.u.is_zero()
    } else {
        qput_pl_slow::<P, WP>(v, u, qw, lsb, q)
    }
}

/// [`qput_pl`] on the value plane only (the unknown plane of the variable is known to be zero and stays so; lane v10-light2). A
/// select that is not inside the variable drops the write, as in `qput_pl`. Returns `false`.
#[inline(always)]
pub fn qput_v<P: Pl, const WP: u32>(v: &mut [u64], qw: u32, lsb: i64, q: Qn<P, WP>) -> bool {
    if WP > 0 && lsb >= 0 && lsb as u64 + u64::from(WP) <= u64::from(qw) {
        let (l0, sh) = ((lsb as usize) / 64, (lsb as usize % 64) as u32);
        assert!(v.len() * 64 >= qw as usize);
        for i in 0..(WP as usize).div_ceil(64) {
            let width = (WP - 64 * i as u32).min(64);
            let m = if width == 64 {
                !0u64
            } else {
                (1u64 << width) - 1
            };
            let x = q.v.limb(i) & m;
            let l = l0 + i;
            // SAFETY: as in `qput_pl`.
            unsafe {
                let e = v.get_unchecked_mut(l);
                *e = (*e & !(m << sh)) | (x << sh);
                if sh > 0 && width + sh > 64 {
                    let e = v.get_unchecked_mut(l + 1);
                    *e = (*e & !(m >> (64 - sh))) | (x >> (64 - sh));
                }
            }
        }
    } else {
        for i in 0..WP {
            let d = lsb.saturating_add(i64::from(i));
            if d >= 0 && d < i64::from(qw) {
                let (l, s) = ((d as usize) / 64, (d as usize % 64) as u32);
                v[l] = (v[l] & !(1u64 << s)) | (u64::from(q.v.bit(i)) << s);
            }
        }
    }
    false
}

/// [`qput_pl`] that also returns whether the store changed the unknown plane `u` (a limb of it differs from what it held before): the
/// change flag of a plane-closed unit of a slow sequence (lane v9-xslow). A write that is dropped changes nothing.
#[inline(always)]
pub fn qput_plc<P: Pl, const WP: u32>(
    v: &mut [u64],
    u: &mut [u64],
    qw: u32,
    lsb: i64,
    q: Qn<P, WP>,
) -> (bool, bool) {
    if WP > 0 && lsb >= 0 && lsb as u64 + u64::from(WP) <= u64::from(qw) {
        let (l0, sh) = ((lsb as usize) / 64, (lsb as usize % 64) as u32);
        assert!(v.len() == u.len() && v.len() * 64 >= qw as usize);
        let mut chg = 0u64;
        for plane in 0..2 {
            let f = if plane == 0 { &mut *v } else { &mut *u };
            let src = if plane == 0 { q.v } else { q.u };
            for i in 0..(WP as usize).div_ceil(64) {
                let width = (WP - 64 * i as u32).min(64);
                let m = if width == 64 {
                    !0u64
                } else {
                    (1u64 << width) - 1
                };
                let x = src.limb(i) & m;
                let l = l0 + i;
                // SAFETY: as in `qput_pl`.
                unsafe {
                    let e = f.get_unchecked_mut(l);
                    let n = (*e & !(m << sh)) | (x << sh);
                    if plane == 1 {
                        chg |= n ^ *e;
                    }
                    *e = n;
                    if sh > 0 && width + sh > 64 {
                        let e = f.get_unchecked_mut(l + 1);
                        let n = (*e & !(m >> (64 - sh))) | (x >> (64 - sh));
                        if plane == 1 {
                            chg |= n ^ *e;
                        }
                        *e = n;
                    }
                }
            }
        }
        (!q.u.is_zero(), chg != 0)
    } else {
        qput_plc_slow::<P, WP>(v, u, qw, lsb, q)
    }
}

#[cold]
#[inline(never)]
fn qput_plc_slow<P: Pl, const WP: u32>(
    v: &mut [u64],
    u: &mut [u64],
    qw: u32,
    lsb: i64,
    q: Qn<P, WP>,
) -> (bool, bool) {
    let before = u.to_vec();
    let r = qput_pl_slow::<P, WP>(v, u, qw, lsb, q);
    (r, before.as_slice() != &*u)
}

#[cold]
#[inline(never)]
fn qput_pl_slow<P: Pl, const WP: u32>(
    v: &mut [u64],
    u: &mut [u64],
    qw: u32,
    lsb: i64,
    q: Qn<P, WP>,
) -> bool {
    // whether a bit that was stored (inside the variable) is unknown
    let mut unk = false;
    for i in 0..WP {
        let d = lsb.saturating_add(i64::from(i));
        if d >= 0 && d < i64::from(qw) {
            let (l, s) = ((d as usize) / 64, (d as usize % 64) as u32);
            v[l] = (v[l] & !(1u64 << s)) | (u64::from(q.v.bit(i)) << s);
            u[l] = (u[l] & !(1u64 << s)) | (u64::from(q.u.bit(i)) << s);
            unk |= q.u.bit(i);
        }
    }
    unk
}

// ---- runtime-offset selects and stores on the planes of a split wide variable (lane v9-xplane) -----------------------
//
// The bodies shared between units (`shs<K>`, `sshare`) read their offsets from a table, so the offset of a part select
// or store is a run-time value: the "does the field straddle two limbs" branches, the second limb and the shifts of
// `qsel_pl` / `qput_pl` are real instructions (about 35 and 55 per access, 61 % of the one-hot encoder bodies that are 8 %
// of BlackParrot 1x1's instructions) and the straddle branch is data dependent. A field of at most 64 bits always lies in
// the 128-bit window of two limbs (the one that holds its first bit and the next, or the last limb twice at the end of the
// variable): two aligned limb loads and one funnel shift per plane for a select; for a store the two limbs are
// read-modified-written, no branch. The accesses stay limb sized and limb aligned: a first form with one unaligned 8-byte
// load at the byte of the first bit failed 7 % more store-to-load forwards (`ls_bad_status2.stli_other`, +61 M of 811 M on
// BlackParrot 1x1 cmark) and gained no cycles at 2.1 % fewer instructions.

/// Largest field (bits) that the two-limb window holds from any starting bit.
const WIN_MAX: u32 = 64;

/// The limb indices of the window of a field that starts at bit `lsb` of a plane of `k >= 1` limbs, and the shift: `lsb < 64 * k`.
#[inline(always)]
fn win(k: usize, lsb: usize) -> (usize, usize, u32) {
    let l = lsb >> 6;
    (l, (l + 1).min(k - 1), (lsb & 63) as u32)
}

/// The `W` bits at bit `sh` of limb `l` (the next limb `l1` continues it).
#[inline(always)]
fn win_rd(p: &[u64], l: usize, l1: usize, sh: u32) -> u64 {
    debug_assert!(l < p.len() && l1 < p.len());
    // SAFETY: `win` gives `l, l1 <= p.len() - 1` for a select inside the plane (the callers assert `p.len() * 64 >= qw` and test
    // `lsb + W <= qw` with `W >= 1`).
    let (lo, hi) = unsafe { (*p.get_unchecked(l), *p.get_unchecked(l1)) };
    (((u128::from(hi) << 64) | u128::from(lo)) >> sh) as u64
}

/// Replace the bits of the window (`m`: their positions, `x`: the new bits at those positions, both over the two limbs).
#[inline(always)]
fn win_wr(p: &mut [u64], l: usize, l1: usize, m: u128, x: u128) -> (u64, u64) {
    debug_assert!(l < p.len() && l1 < p.len());
    // SAFETY: as in `win_rd`. The second limb first: with `l1 == l` (the last limb) its mask and bits are zero, the write leaves
    // the limb as it was, and the write of `l` after it is the one that counts.
    unsafe {
        let e = p.get_unchecked_mut(l1);
        let hi = (*e & !((m >> 64) as u64)) | ((x >> 64) as u64);
        let c1 = hi ^ *e;
        *e = hi;
        let e = p.get_unchecked_mut(l);
        let lo = (*e & !(m as u64)) | (x as u64);
        let c0 = lo ^ *e;
        *e = lo;
        (c0, c1)
    }
}

/// [`qsel_pl`] for an offset that is a run-time value: the same result (a field of at most 64 bits is two limb loads and a
/// funnel shift per plane; anything else is `qsel_pl`).
#[inline(always)]
pub fn qsel_pr<U: Pl, const W2: u32>(v: &[u64], u: &[u64], qw: u32, lsb: i64) -> Qn<U, W2> {
    if W2 > 0 && W2 <= WIN_MAX && lsb >= 0 && lsb as u64 + u64::from(W2) <= u64::from(qw) {
        assert!(u.len() == v.len() && v.len() * 64 >= qw as usize);
        let (l, l1, sh) = win(v.len(), lsb as usize);
        let m = if W2 == 64 { !0u64 } else { (1u64 << W2) - 1 };
        Qn::<U, W2>::raw(
            U::from_two(win_rd(v, l, l1, sh) & m, 0),
            U::from_two(win_rd(u, l, l1, sh) & m, 0),
        )
    } else {
        qsel_pl::<U, W2>(v, u, qw, lsb)
    }
}

/// [`qput_pl`] for an offset that is a run-time value (see [`qsel_pr`]).
#[inline(always)]
pub fn qput_pr<P: Pl, const WP: u32>(
    v: &mut [u64],
    u: &mut [u64],
    qw: u32,
    lsb: i64,
    q: Qn<P, WP>,
) -> bool {
    if WP > 0 && WP <= WIN_MAX && lsb >= 0 && lsb as u64 + u64::from(WP) <= u64::from(qw) {
        assert!(v.len() == u.len() && v.len() * 64 >= qw as usize);
        let (l, l1, sh) = win(v.len(), lsb as usize);
        let low = if WP == 64 { !0u64 } else { (1u64 << WP) - 1 };
        let m = u128::from(low) << sh;
        win_wr(v, l, l1, m, u128::from(q.v.limb(0) & low) << sh);
        win_wr(u, l, l1, m, u128::from(q.u.limb(0) & low) << sh);
        !q.u.is_zero()
    } else {
        qput_pl::<P, WP>(v, u, qw, lsb, q)
    }
}

/// [`qput_plc`] for an offset that is a run-time value (see [`qsel_pr`]).
#[inline(always)]
pub fn qput_prc<P: Pl, const WP: u32>(
    v: &mut [u64],
    u: &mut [u64],
    qw: u32,
    lsb: i64,
    q: Qn<P, WP>,
) -> (bool, bool) {
    if WP > 0 && WP <= WIN_MAX && lsb >= 0 && lsb as u64 + u64::from(WP) <= u64::from(qw) {
        assert!(v.len() == u.len() && v.len() * 64 >= qw as usize);
        let (l, l1, sh) = win(v.len(), lsb as usize);
        let low = if WP == 64 { !0u64 } else { (1u64 << WP) - 1 };
        let m = u128::from(low) << sh;
        win_wr(v, l, l1, m, u128::from(q.v.limb(0) & low) << sh);
        let (c0, c1) = win_wr(u, l, l1, m, u128::from(q.u.limb(0) & low) << sh);
        (!q.u.is_zero(), (c0 | c1) != 0)
    } else {
        qput_plc::<P, WP>(v, u, qw, lsb, q)
    }
}

/// The element of a wide two-plane array (`N = 2K` limbs, logical width `qw`) that holds `q` at bit `lb` and zero in every
/// other bit: the value of a queued non-blocking store (`qa_mask_w` is its mask). `lb` is inside the element.
#[inline(always)]
pub fn qa_put_q<const N: usize, P: Pl, const WP: u32>(qw: u32, lb: i64, q: Qn<P, WP>) -> [u64; N] {
    let mut e = [0u64; N];
    qput(&mut e, qw, lb, q);
    e
}

/// The mask of the bits `[lb, lb + w)` in both planes of an element of a wide two-plane array (see `qa_put_q`).
#[inline(always)]
pub fn qa_mask_w<const N: usize>(qw: u32, lb: i64, w: u32) -> [u64; N] {
    let mut e = [0u64; N];
    let k = N / 2;
    let (lo, hi) = (
        lb.max(0) as usize,
        ((lb + i64::from(w)).min(i64::from(qw)).max(0)) as usize,
    );
    for l in lo / 64..hi.div_ceil(64) {
        let (a, b) = (l * 64, l * 64 + 64);
        let (s, t) = (lo.max(a) - a, hi.min(b) - a);
        let m = if t - s == 64 {
            !0u64
        } else {
            ((1u64 << (t - s)) - 1) << s
        };
        e[l] = m;
        e[k + l] = m;
    }
    e
}
