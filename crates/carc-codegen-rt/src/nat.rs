// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Two-state scalar helpers for generated code. A value of width `w <= 64` is a `u64` whose bits
//! at and above `w` are zero (the same invariant as `BitVec`); every helper preserves it. The
//! semantics are those of the interpreter's `BitVec` operators on known operands.

/// Mask of the low `w` bits (`1 <= w <= 64`).
#[inline(always)]
pub const fn mask(w: u32) -> u64 {
    if w >= 64 { !0 } else { (1u64 << w) - 1 }
}

/// Sign-extend the `w`-bit value `x` to 64 bits.
#[inline(always)]
pub const fn sx(x: u64, w: u32) -> i64 {
    let s = 64 - w;
    ((x << s) as i64) >> s
}

/// Extend a `wa`-bit operand to `w` bits (`w >= wa`): sign-extend when `signed`, else unchanged.
#[inline(always)]
pub const fn ext(x: u64, wa: u32, w: u32, signed: bool) -> u64 {
    if signed {
        (sx(x, wa) as u64) & mask(w)
    } else {
        x
    }
}

/// `x << n` in `w` bits; amounts of `w` or more give 0.
#[inline(always)]
pub const fn shl(x: u64, n: u64, w: u32) -> u64 {
    if n >= w as u64 { 0 } else { (x << n) & mask(w) }
}

/// `x >> n`, logical (`x` is already masked, so large amounts give 0).
#[inline(always)]
pub const fn shr(x: u64, n: u64) -> u64 {
    if n >= 64 { 0 } else { x >> n }
}

/// `x >>> n` of a signed `w`-bit operand: the MSB replicates.
#[inline(always)]
pub const fn ashr(x: u64, n: u64, w: u32) -> u64 {
    let n = if n > 63 { 63 } else { n };
    ((sx(x, w) >> n) as u64) & mask(w)
}

/// Parity of the set bits (`^x`).
#[inline(always)]
pub const fn parity(x: u64) -> u64 {
    (x.count_ones() & 1) as u64
}

/// `Extract`: `width` bits of the `wa`-bit `x` starting at `l`; bits outside read 0 (two-state).
#[inline(always)]
pub const fn extract(x: u64, l: i64, width: u32) -> u64 {
    let r = if l >= 0 {
        if l >= 64 { 0 } else { x >> l }
    } else if l <= -64 {
        0
    } else {
        x << (-l)
    };
    r & mask(width)
}

/// The `Extract` offset operand as `i64`: signed by its type; an unsigned value too large for
/// `i64` is out of range anyway.
#[inline(always)]
pub const fn index(x: u64, w: u32, signed: bool) -> i64 {
    if signed {
        sx(x, w)
    } else if x > i64::MAX as u64 {
        i64::MAX
    } else {
        x as i64
    }
}

/// Truthiness of a two-state vector as 0/1.
#[inline(always)]
pub const fn b(c: bool) -> u64 {
    c as u64
}
