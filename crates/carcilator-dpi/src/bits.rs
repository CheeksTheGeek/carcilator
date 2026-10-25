// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bit-select and part-select utility functions (`verilated_dpi.cpp:64-183`).
//!
//! Part selects accept widths above 32 bits, an extension both Verilator and this port
//! make to IEEE DPI.

use crate::{svBit, svBitVecVal, svLogic, svLogicVecVal};

#[inline]
fn word(bit: i32) -> usize {
    (bit >> 5) as usize
}
#[inline]
fn bitoff(bit: i32) -> u32 {
    (bit & 31) as u32
}
#[inline]
fn words(bits: i32) -> usize {
    ((bits + 31) >> 5) as usize
}
/// `VL_MASK_I`: low `nbits & 31` bits, or all ones when that is zero.
#[inline]
fn mask(nbits: i32) -> u32 {
    let n = (nbits & 31) as u32;
    if n == 0 { !0 } else { (1u32 << n) - 1 }
}

/// `svGetBitselBit`: bit `bit` of a packed `bit` vector.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetBitselBit(sp: *const svBitVecVal, bit: i32) -> svBit {
    // SAFETY: caller guarantees `sp` covers bit `bit`.
    unsafe { ((*sp.add(word(bit)) >> bitoff(bit)) & 1) as svBit }
}

/// `svGetBitselLogic`: `aval | bval << 1` of the selected bit.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetBitselLogic(sp: *const svLogicVecVal, bit: i32) -> svLogic {
    // SAFETY: caller guarantees `sp` covers bit `bit`.
    let v = unsafe { *sp.add(word(bit)) };
    (((v.aval >> bitoff(bit)) & 1) | (((v.bval >> bitoff(bit)) & 1) << 1)) as svLogic
}

/// `svPutBitselBit`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svPutBitselBit(dp: *mut svBitVecVal, bit: i32, s: svBit) {
    // SAFETY: caller guarantees `dp` covers bit `bit`.
    unsafe {
        let p = dp.add(word(bit));
        *p = (*p & !(1u32 << bitoff(bit))) | ((u32::from(s) & 1) << bitoff(bit));
    }
}

/// `svPutBitselLogic`: `aval` from bit 0 of `s`, `bval` from bit 1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svPutBitselLogic(dp: *mut svLogicVecVal, bit: i32, s: svLogic) {
    let s = u32::from(s);
    // SAFETY: caller guarantees `dp` covers bit `bit`.
    unsafe {
        let p = &mut *dp.add(word(bit));
        p.aval = (p.aval & !(1u32 << bitoff(bit))) | ((s & 1) << bitoff(bit));
        p.bval = (p.bval & !(1u32 << bitoff(bit))) | (((s & 2) >> 1) << bitoff(bit));
    }
}

/// `svGetPartselBit`: `width` bits of `sp` starting at `lsb` into `dp` (unused top bits of
/// the last destination word are zeroed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetPartselBit(
    dp: *mut svBitVecVal,
    sp: *const svBitVecVal,
    lsb: i32,
    width: i32,
) {
    let msb = lsb + width - 1;
    let word_shift = word(lsb);
    // SAFETY: caller guarantees the source covers `[lsb +: width]` and `dp` has room.
    unsafe {
        if bitoff(lsb) == 0 {
            for i in 0..words(width) {
                *dp.add(i) = *sp.add(i + word_shift);
            }
        } else {
            let loffset = (lsb & 31) as u32;
            let nbitsfromlow = 32 - loffset;
            for i in 0..words(msb - lsb + 1) {
                let mut v = *sp.add(i + word_shift) >> loffset;
                let upper = i + word_shift + 1;
                if upper <= word(msb) {
                    v |= *sp.add(upper) << nbitsfromlow;
                }
                *dp.add(i) = v;
            }
        }
        *dp.add(words(width) - 1) &= mask(width);
    }
}

/// `svGetPartselLogic`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetPartselLogic(
    dp: *mut svLogicVecVal,
    sp: *const svLogicVecVal,
    lsb: i32,
    width: i32,
) {
    let msb = lsb + width - 1;
    let word_shift = word(lsb);
    // SAFETY: as for svGetPartselBit.
    unsafe {
        if bitoff(lsb) == 0 {
            for i in 0..words(width) {
                *dp.add(i) = *sp.add(i + word_shift);
            }
        } else {
            let loffset = (lsb & 31) as u32;
            let nbitsfromlow = 32 - loffset;
            for i in 0..words(msb - lsb + 1) {
                let lo = *sp.add(i + word_shift);
                let mut v = svLogicVecVal {
                    aval: lo.aval >> loffset,
                    bval: lo.bval >> loffset,
                };
                let upper = i + word_shift + 1;
                if upper <= word(msb) {
                    let hi = *sp.add(upper);
                    v.aval |= hi.aval << nbitsfromlow;
                    v.bval |= hi.bval << nbitsfromlow;
                }
                *dp.add(i) = v;
            }
        }
        let last = &mut *dp.add(words(width) - 1);
        last.aval &= mask(width);
        last.bval &= mask(width);
    }
}

/// Insert the low `width` bits of `s` into `dp` at `lbit` (one source word, at most 32
/// bits wide: `_vl_insert_WI`).
fn insert(dp: *mut u32, s: u32, lbit: i32, width: i32) {
    let hbit = lbit + width - 1;
    let hoffset = bitoff(hbit);
    let loffset = bitoff(lbit);
    // SAFETY: callers pass a destination covering `[lbit +: width]`.
    unsafe {
        if hoffset == 31 && loffset == 0 {
            *dp.add(word(lbit)) = s;
        } else {
            let hword = word(hbit);
            let lword = word(lbit);
            if hword == lword {
                let insmask = mask((hoffset - loffset + 1) as i32) << loffset;
                let p = dp.add(lword);
                *p = (*p & !insmask) | ((s << loffset) & insmask);
            } else {
                let hinsmask = mask(hoffset as i32 + 1);
                let linsmask = mask(31 - loffset as i32 + 1) << loffset;
                let nbitsonright = 32 - loffset;
                let l = dp.add(lword);
                *l = (*l & !linsmask) | ((s << loffset) & linsmask);
                let h = dp.add(hword);
                *h = (*h & !hinsmask) | ((s >> nbitsonright) & hinsmask);
            }
        }
    }
}

/// `svPutPartselBit`: `width` (1..=32) low bits of `s` into `dp[lbit +: width]`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svPutPartselBit(
    dp: *mut svBitVecVal,
    s: svBitVecVal,
    lbit: i32,
    width: i32,
) {
    insert(dp, s, lbit, width);
}

/// `svPutPartselLogic`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svPutPartselLogic(
    dp: *mut svLogicVecVal,
    s: svLogicVecVal,
    lbit: i32,
    width: i32,
) {
    let hbit = lbit + width - 1;
    let hoffset = bitoff(hbit);
    let loffset = bitoff(lbit);
    // SAFETY: caller guarantees `dp` covers `[lbit +: width]`.
    unsafe {
        let apply = |dst: &mut u32, m: u32, v: u32| *dst = (*dst & !m) | (v & m);
        if hoffset == 31 && loffset == 0 {
            let p = &mut *dp.add(word(lbit));
            p.aval = s.aval;
            p.bval = s.bval;
        } else {
            let hword = word(hbit);
            let lword = word(lbit);
            if hword == lword {
                let insmask = mask((hoffset - loffset + 1) as i32) << loffset;
                let p = &mut *dp.add(lword);
                apply(&mut p.aval, insmask, s.aval << loffset);
                apply(&mut p.bval, insmask, s.bval << loffset);
            } else {
                let hinsmask = mask(hoffset as i32 + 1);
                let linsmask = mask(31 - loffset as i32 + 1) << loffset;
                let nbitsonright = 32 - loffset;
                let l = &mut *dp.add(lword);
                apply(&mut l.aval, linsmask, s.aval << loffset);
                apply(&mut l.bval, linsmask, s.bval << loffset);
                let h = &mut *dp.add(hword);
                apply(&mut h.aval, hinsmask, s.aval >> nbitsonright);
                apply(&mut h.bval, hinsmask, s.bval >> nbitsonright);
            }
        }
    }
}

pub(crate) fn force_link() -> usize {
    svGetBitselBit as *const () as usize
        + svGetBitselLogic as *const () as usize
        + svPutBitselBit as *const () as usize
        + svPutBitselLogic as *const () as usize
        + svGetPartselBit as *const () as usize
        + svGetPartselLogic as *const () as usize
        + svPutPartselBit as *const () as usize
        + svPutPartselLogic as *const () as usize
}
