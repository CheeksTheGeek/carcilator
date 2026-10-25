// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `VL_*` value operations called by emitted code.
//!
//! Ports the arithmetic subset of `include/verilated_funcs.h` (Verilator 5.053
//! rev 1838b6ed0) and `_vl_moddiv_w` (`include/verilated.cpp:705-815`). Narrow values
//! travel as `u32` (`IData`) or `u64` (`QData`); wide values as `[u32]` slices
//! (`WData`). Every function is `#[inline]` so the emitted code compiles to the same
//! machine code as the C++ macros. Nothing here can panic on overflow: shifts are
//! guarded, divisions by zero yield zero and arithmetic wraps, exactly as Verilator's
//! C++ does.
// The word loops mirror the C++ index loops one to one; keep them recognisable.
#![allow(
    clippy::needless_range_loop,
    clippy::assign_op_pattern,
    clippy::manual_memcpy
)]

/// `VL_WORDS_I`.
#[inline(always)]
pub const fn words(bits: u32) -> usize {
    bits.div_ceil(32) as usize
}

/// `VL_MASK_E(bits)`: the mask of the top word of a `bits`-wide value.
#[inline(always)]
pub const fn mask_e(bits: u32) -> u32 {
    let b = bits & 31;
    if b == 0 { u32::MAX } else { (1u32 << b) - 1 }
}

/// `VL_MASK_I(bits)`.
#[inline(always)]
pub const fn mask_i(bits: u32) -> u32 {
    if bits >= 32 {
        u32::MAX
    } else {
        (1u32 << bits) - 1
    }
}

/// `VL_MASK_Q(bits)`.
#[inline(always)]
pub const fn mask_q(bits: u32) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    }
}

/// `VL_EXTENDS_II(32, lbits, x)`: `VL_EXTENDSIGN_I(lbits, x) | x`.
#[inline(always)]
pub const fn extends_i(lbits: u32, x: u32) -> u32 {
    (x & (1u32 << (lbits - 1))).wrapping_neg() | x
}

/// `VL_EXTENDS_QQ(64, lbits, x)`.
#[inline(always)]
pub const fn extends_q(lbits: u32, x: u64) -> u64 {
    (x & (1u64 << (lbits - 1))).wrapping_neg() | x
}

/// Narrow-class operations, instantiated once for `u32` (`_i`) and `u64` (`_q`).
macro_rules! narrow_ops {
    ($t:ty, $st:ty, $bits:expr, $ext:ident, $mask:ident,
     $shl:ident, $shr:ident, $shrs:ident, $div:ident, $moddiv:ident, $divs:ident,
     $moddivs:ident, $muls:ident, $gts:ident, $gtes:ident, $lts:ident, $ltes:ident) => {
        /// `VL_SHIFTL_*`: a shift of the full width or more yields zero.
        #[inline(always)]
        pub fn $shl(l: $t, r: u64) -> $t {
            if r >= $bits { 0 } else { l << r }
        }
        /// `VL_SHIFTR_*`.
        #[inline(always)]
        pub fn $shr(l: $t, r: u64) -> $t {
            if r >= $bits { 0 } else { l >> r }
        }
        /// `VL_SHIFTRS_*`.
        #[inline(always)]
        pub fn $shrs(obits: u32, lbits: u32, l: $t, r: u64) -> $t {
            let sign = (l >> (lbits - 1)).wrapping_neg();
            if r >= $bits {
                return sign & $mask(obits);
            }
            let signext = !($mask(lbits) >> r);
            (l >> r) | (sign & ($mask(obits) & signext))
        }
        /// `VL_DIV_*`: division by zero yields zero.
        #[inline(always)]
        pub fn $div(l: $t, r: $t) -> $t {
            if r == 0 { 0 } else { l / r }
        }
        /// `VL_MODDIV_*`.
        #[inline(always)]
        pub fn $moddiv(l: $t, r: $t) -> $t {
            if r == 0 { 0 } else { l % r }
        }
        /// `VL_DIVS_*`.
        #[inline(always)]
        pub fn $divs(lbits: u32, l: $t, r: $t) -> $t {
            if r == 0 || (l == (1 as $t) << ($bits - 1) && r == <$t>::MAX) {
                return 0;
            }
            ($ext(lbits, l) as $st).wrapping_div($ext(lbits, r) as $st) as $t
        }
        /// `VL_MODDIVS_*`.
        #[inline(always)]
        pub fn $moddivs(lbits: u32, l: $t, r: $t) -> $t {
            if r == 0 || (l == (1 as $t) << ($bits - 1) && r == <$t>::MAX) {
                return 0;
            }
            ($ext(lbits, l) as $st).wrapping_rem($ext(lbits, r) as $st) as $t
        }
        /// `VL_MULS_*`.
        #[inline(always)]
        pub fn $muls(lbits: u32, l: $t, r: $t) -> $t {
            $ext(lbits, l).wrapping_mul($ext(lbits, r))
        }
        /// `VL_GTS_*`.
        #[inline(always)]
        pub fn $gts(lbits: u32, l: $t, r: $t) -> bool {
            (extends_q(lbits, l as u64) as i64) > (extends_q(lbits, r as u64) as i64)
        }
        /// `VL_GTES_*`.
        #[inline(always)]
        pub fn $gtes(lbits: u32, l: $t, r: $t) -> bool {
            (extends_q(lbits, l as u64) as i64) >= (extends_q(lbits, r as u64) as i64)
        }
        /// `VL_LTS_*`.
        #[inline(always)]
        pub fn $lts(lbits: u32, l: $t, r: $t) -> bool {
            (extends_q(lbits, l as u64) as i64) < (extends_q(lbits, r as u64) as i64)
        }
        /// `VL_LTES_*`.
        #[inline(always)]
        pub fn $ltes(lbits: u32, l: $t, r: $t) -> bool {
            (extends_q(lbits, l as u64) as i64) <= (extends_q(lbits, r as u64) as i64)
        }
    };
}

narrow_ops!(
    u32, i32, 32, extends_i, mask_i, shiftl_i, shiftr_i, shiftrs_i, div_i, moddiv_i, divs_i,
    moddivs_i, muls_i, gts_i, gtes_i, lts_i, ltes_i
);
narrow_ops!(
    u64, i64, 64, extends_q, mask_q, shiftl_q, shiftr_q, shiftrs_q, div_q, moddiv_q, divs_q,
    moddivs_q, muls_q, gts_q, gtes_q, lts_q, ltes_q
);

/// `VL_REDXOR_*` on a narrow value.
#[inline(always)]
pub fn redxor_q(l: u64) -> bool {
    l.count_ones() & 1 != 0
}

/// A wide shift amount as a narrow one: any set bit above the first word is a huge shift.
#[inline(always)]
pub fn shift_amount_w(r: &[u32]) -> u64 {
    if r[1..].iter().any(|&w| w != 0) {
        u64::MAX
    } else {
        r[0] as u64
    }
}

/// A wide value as a `u64` (low 64 bits), for operators whose other side is narrow.
#[inline(always)]
pub fn low_q(l: &[u32]) -> u64 {
    l[0] as u64 | (l.get(1).copied().unwrap_or(0) as u64) << 32
}

/// Zero-extend a narrow value into wide words.
#[inline(always)]
pub fn set_wq(out: &mut [u32], v: u64) {
    out.fill(0);
    out[0] = v as u32;
    if out.len() > 1 {
        out[1] = (v >> 32) as u32;
    }
}

/// `VL_CLEAN_WW`: mask the top word to `bits`.
#[inline(always)]
pub fn clean_w(bits: u32, w: &mut [u32]) {
    let n = words(bits);
    w[n - 1] &= mask_e(bits);
}

/// `VL_ADD_W`.
#[inline]
pub fn add_w(out: &mut [u32], l: &[u32], r: &[u32]) {
    let mut carry: u64 = 0;
    for i in 0..out.len() {
        carry = carry + l[i] as u64 + r[i] as u64;
        out[i] = carry as u32;
        carry >>= 32;
    }
}

/// `VL_SUB_W`.
#[inline]
pub fn sub_w(out: &mut [u32], l: &[u32], r: &[u32]) {
    let mut carry: u64 = 0;
    for i in 0..out.len() {
        carry = carry + l[i] as u64 + (!r[i]) as u64;
        if i == 0 {
            carry += 1;
        }
        out[i] = carry as u32;
        carry >>= 32;
    }
}

/// `VL_NEGATE_W`.
#[inline]
pub fn negate_w(out: &mut [u32], l: &[u32]) {
    let mut carry: u64 = 0;
    for i in 0..out.len() {
        carry = carry + (!l[i]) as u64;
        if i == 0 {
            carry += 1;
        }
        out[i] = carry as u32;
        carry >>= 32;
    }
}

/// `VL_MUL_W`: schoolbook product truncated to the output width.
#[inline]
pub fn mul_w(out: &mut [u32], l: &[u32], r: &[u32]) {
    let n = out.len();
    out.fill(0);
    for lw in 0..n {
        for rw in 0..n {
            let mut mul = l[lw] as u64 * r[rw] as u64;
            for qw in lw + rw..n {
                mul += out[qw] as u64;
                out[qw] = mul as u32;
                mul = (mul >> 32) & 0xffff_ffff;
            }
        }
    }
}

/// `VL_AND_W` / `VL_OR_W` / `VL_XOR_W` / `VL_NOT_W`.
#[inline]
pub fn and_w(out: &mut [u32], l: &[u32], r: &[u32]) {
    for i in 0..out.len() {
        out[i] = l[i] & r[i];
    }
}

/// See [`and_w`].
#[inline]
pub fn or_w(out: &mut [u32], l: &[u32], r: &[u32]) {
    for i in 0..out.len() {
        out[i] = l[i] | r[i];
    }
}

/// See [`and_w`].
#[inline]
pub fn xor_w(out: &mut [u32], l: &[u32], r: &[u32]) {
    for i in 0..out.len() {
        out[i] = l[i] ^ r[i];
    }
}

/// See [`and_w`].
#[inline]
pub fn not_w(out: &mut [u32], l: &[u32]) {
    for i in 0..out.len() {
        out[i] = !l[i];
    }
}

/// `_vl_cmp_w`: compare from the top word, returning -1, 0 or 1.
#[inline]
pub fn cmp_w(l: &[u32], r: &[u32]) -> i32 {
    for i in (0..l.len()).rev() {
        if l[i] > r[i] {
            return 1;
        }
        if l[i] < r[i] {
            return -1;
        }
    }
    0
}

/// `VL_EQ_W`.
#[inline]
pub fn eq_w(l: &[u32], r: &[u32]) -> bool {
    l == r
}

/// `VL_SIGN_E(lbits, w)`.
#[inline(always)]
const fn sign_e(lbits: u32, w: u32) -> bool {
    (w >> ((lbits - 1) & 31)) & 1 != 0
}

/// `_vl_cmps_w`.
#[inline]
pub fn cmps_w(lbits: u32, l: &[u32], r: &[u32]) -> i32 {
    let top = words(lbits) - 1;
    let ls = sign_e(lbits, l[top]);
    let rs = sign_e(lbits, r[top]);
    if !ls && rs {
        return 1;
    }
    if ls && !rs {
        return -1;
    }
    cmp_w(&l[..=top], &r[..=top])
}

/// `VL_MOSTSETBITP1_W`.
#[inline]
pub fn mostsetbitp1_w(l: &[u32]) -> u32 {
    for i in (0..l.len()).rev() {
        if l[i] != 0 {
            return i as u32 * 32 + (32 - l[i].leading_zeros());
        }
    }
    0
}

/// `VL_SHIFTL_WWI` with a (possibly huge) shift amount.
#[inline]
pub fn shiftl_w(obits: u32, out: &mut [u32], l: &[u32], rd: u64) {
    let n = words(obits);
    out[..n].fill(0);
    if rd >= obits as u64 {
        return;
    }
    let ws = (rd / 32) as usize;
    let bs = (rd % 32) as u32;
    for i in ws..n {
        let src = i - ws;
        let mut v = l[src] << bs;
        if bs != 0 && src >= 1 {
            v |= l[src - 1] >> (32 - bs);
        }
        out[i] = v;
    }
    out[n - 1] &= mask_e(obits);
}

/// `VL_SHIFTR_WWI` with a (possibly huge) shift amount.
#[inline]
pub fn shiftr_w(obits: u32, out: &mut [u32], l: &[u32], rd: u64) {
    let n = words(obits);
    out[..n].fill(0);
    if rd >= obits as u64 {
        return;
    }
    let ws = (rd / 32) as usize;
    let bs = (rd % 32) as u32;
    for i in 0..n - ws {
        let src = i + ws;
        let mut v = l[src] >> bs;
        if bs != 0 && src + 1 < n {
            v |= l[src + 1] << (32 - bs);
        }
        out[i] = v;
    }
}

/// `VL_SHIFTRS_WWI` / `_WWW` with a (possibly huge) shift amount.
#[inline]
pub fn shiftrs_w(obits: u32, lbits: u32, out: &mut [u32], l: &[u32], rd: u64) {
    let n = words(obits);
    let lmsw = n - 1;
    let sign: u32 = if sign_e(lbits, l[lmsw]) { u32::MAX } else { 0 };
    if rd >= obits as u64 {
        out[..n].fill(sign);
        out[lmsw] &= mask_e(lbits);
        return;
    }
    let ws = (rd / 32) as usize;
    let bs = (rd % 32) as u32;
    if bs == 0 {
        let copy = n - ws;
        for i in 0..copy {
            out[i] = l[i + ws];
        }
        out[copy - 1] |= !mask_e(obits) & sign;
        for i in copy..n {
            out[i] = sign;
        }
    } else {
        let w = words(obits - rd as u32);
        for i in 0..w {
            out[i] = l[i + ws] >> bs;
            let upper = i + ws + 1;
            if upper < n {
                out[i] |= l[upper] << (32 - bs);
            }
        }
        if w != 0 {
            out[w - 1] |= sign & !mask_e(obits - bs);
        }
        for i in w..n {
            out[i] = sign;
        }
    }
    out[lmsw] &= mask_e(lbits);
}

/// `_vl_moddiv_w`: Knuth algorithm D. Inputs must be clean.
pub fn moddiv_core(lbits: u32, out: &mut [u32], l: &[u32], r: &[u32], is_modulus: bool) {
    let nwords = words(lbits);
    out[..nwords].fill(0);
    let umsbp1 = mostsetbitp1_w(&l[..nwords]);
    let vmsbp1 = mostsetbitp1_w(&r[..nwords]);
    if vmsbp1 == 0 || umsbp1 == 0 {
        return;
    }
    let uw = words(umsbp1);
    let vw = words(vmsbp1);
    if vw == 1 {
        let mut k: u64 = 0;
        for j in (0..uw).rev() {
            let unw64 = (k << 32).wrapping_add(l[j] as u64);
            let q = unw64 / r[0] as u64;
            out[j] = q as u32;
            k = unw64.wrapping_sub((out[j] as u64).wrapping_mul(r[0] as u64));
        }
        if is_modulus {
            out[0] = k as u32;
            out[1..nwords].fill(0);
        }
        return;
    }
    let mut un = vec![0u32; nwords + 1];
    let mut vn = vec![0u32; nwords + 1];
    let s = 31 - ((vmsbp1 - 1) & 31);
    if s != 0 {
        for i in (1..vw).rev() {
            vn[i] = (r[i] << s) | (r[i - 1] >> (32 - s));
        }
        vn[0] = r[0] << s;
        un[uw] = l[uw - 1] >> (32 - s);
        for i in (1..uw).rev() {
            un[i] = (l[i] << s) | (l[i - 1] >> (32 - s));
        }
        un[0] = l[0] << s;
    } else {
        vn[..vw].copy_from_slice(&r[..vw]);
        un[uw] = 0;
        un[..uw].copy_from_slice(&l[..uw]);
    }
    for j in (0..=(uw - vw)).rev() {
        let unw64 = (un[j + vw] as u64) << 32 | un[j + vw - 1] as u64;
        let mut qhat = unw64 / vn[vw - 1] as u64;
        let mut rhat = unw64 - qhat * vn[vw - 1] as u64;
        loop {
            if qhat >= 0x1_0000_0000
                || qhat.wrapping_mul(vn[vw - 2] as u64)
                    > (rhat << 32).wrapping_add(un[j + vw - 2] as u64)
            {
                qhat -= 1;
                rhat += vn[vw - 1] as u64;
                if rhat < 0x1_0000_0000 {
                    continue;
                }
            }
            break;
        }
        let mut t: i64;
        let mut k: u64 = 0;
        for i in 0..vw {
            let p = qhat.wrapping_mul(vn[i] as u64);
            t = (un[i + j] as i64)
                .wrapping_sub(k as i64)
                .wrapping_sub((p & 0xffff_ffff) as i64);
            un[i + j] = t as u32;
            k = (p >> 32).wrapping_sub((t >> 32) as u64);
        }
        t = (un[j + vw] as i64).wrapping_sub(k as i64);
        un[j + vw] = t as u32;
        out[j] = qhat as u32;
        if t < 0 {
            out[j] = out[j].wrapping_sub(1);
            k = 0;
            for i in 0..vw {
                let tt = (un[i + j] as u64) + (vn[i] as u64) + k;
                un[i + j] = tt as u32;
                k = tt >> 32;
            }
            un[j + vw] = un[j + vw].wrapping_add(k as u32);
        }
    }
    if is_modulus {
        if s != 0 {
            for i in 0..vw {
                out[i] = (un[i] >> s) | (un[i + 1] << (32 - s));
            }
        } else {
            out[..vw].copy_from_slice(&un[..vw]);
        }
        out[vw..nwords].fill(0);
    }
}

/// `VL_DIV_WWW`.
#[inline]
pub fn div_w(lbits: u32, out: &mut [u32], l: &[u32], r: &[u32]) {
    moddiv_core(lbits, out, l, r, false);
}

/// `VL_MODDIV_WWW`.
#[inline]
pub fn moddiv_w(lbits: u32, out: &mut [u32], l: &[u32], r: &[u32]) {
    moddiv_core(lbits, out, l, r, true);
}

/// Negate in place and clean to `lbits` (`_vl_clean_inplace_w(lbits, VL_NEGATE_W(..))`).
fn negated(lbits: u32, l: &[u32]) -> Vec<u32> {
    let n = words(lbits);
    let mut t = vec![0u32; n];
    negate_w(&mut t, &l[..n]);
    t[n - 1] &= mask_e(lbits);
    t
}

/// `VL_MULS_WWW`.
pub fn muls_w(lbits: u32, out: &mut [u32], l: &[u32], r: &[u32]) {
    let n = words(lbits);
    let lneg = sign_e(lbits, l[n - 1]);
    let rneg = sign_e(lbits, r[n - 1]);
    let lt = if lneg {
        negated(lbits, l)
    } else {
        l[..n].to_vec()
    };
    let rt = if rneg {
        negated(lbits, r)
    } else {
        r[..n].to_vec()
    };
    mul_w(&mut out[..n], &lt, &rt);
    out[n - 1] &= mask_e(lbits);
    if lneg ^ rneg {
        let mut carry: u64 = 0;
        for i in 0..n {
            carry += (!out[i]) as u64;
            if i == 0 {
                carry += 1;
            }
            out[i] = carry as u32;
            carry >>= 32;
        }
    }
}

/// `VL_DIVS_WWW`.
pub fn divs_w(lbits: u32, out: &mut [u32], l: &[u32], r: &[u32]) {
    let n = words(lbits);
    let lneg = sign_e(lbits, l[n - 1]);
    let rneg = sign_e(lbits, r[n - 1]);
    let lt = if lneg {
        negated(lbits, l)
    } else {
        l[..n].to_vec()
    };
    let rt = if rneg {
        negated(lbits, r)
    } else {
        r[..n].to_vec()
    };
    if lneg != rneg {
        let mut q = vec![0u32; n];
        moddiv_core(lbits, &mut q, &lt, &rt, false);
        negate_w(&mut out[..n], &q);
        out[n - 1] &= mask_e(lbits);
    } else {
        moddiv_core(lbits, out, &lt, &rt, false);
    }
}

/// `VL_MODDIVS_WWW`.
pub fn moddivs_w(lbits: u32, out: &mut [u32], l: &[u32], r: &[u32]) {
    let n = words(lbits);
    let lneg = sign_e(lbits, l[n - 1]);
    let rneg = sign_e(lbits, r[n - 1]);
    let lt = if lneg {
        negated(lbits, l)
    } else {
        l[..n].to_vec()
    };
    let rt = if rneg {
        negated(lbits, r)
    } else {
        r[..n].to_vec()
    };
    if lneg {
        let mut q = vec![0u32; n];
        moddiv_core(lbits, &mut q, &lt, &rt, true);
        negate_w(&mut out[..n], &q);
        out[n - 1] &= mask_e(lbits);
    } else {
        moddiv_core(lbits, out, &lt, &rt, true);
    }
}

/// Signed wide comparisons (`VL_GTS_IWW` etc.).
#[inline]
pub fn gts_w(lbits: u32, l: &[u32], r: &[u32]) -> bool {
    cmps_w(lbits, l, r) > 0
}

/// See [`gts_w`].
#[inline]
pub fn gtes_w(lbits: u32, l: &[u32], r: &[u32]) -> bool {
    cmps_w(lbits, l, r) >= 0
}

/// See [`gts_w`].
#[inline]
pub fn lts_w(lbits: u32, l: &[u32], r: &[u32]) -> bool {
    cmps_w(lbits, l, r) < 0
}

/// See [`gts_w`].
#[inline]
pub fn ltes_w(lbits: u32, l: &[u32], r: &[u32]) -> bool {
    cmps_w(lbits, l, r) <= 0
}

/// `VL_REDXOR_W`.
#[inline]
pub fn redxor_w(l: &[u32]) -> bool {
    l.iter().fold(0u32, |a, &w| a ^ w).count_ones() & 1 != 0
}

/// `VL_REDOR_W`.
#[inline]
pub fn redor_w(l: &[u32]) -> bool {
    l.iter().any(|&w| w != 0)
}

/// `VL_REDAND_W`.
#[inline]
pub fn redand_w(lbits: u32, l: &[u32]) -> bool {
    let n = words(lbits);
    l[..n - 1].iter().all(|&w| w == u32::MAX) && l[n - 1] == mask_e(lbits)
}

/// Pack 32-bit limbs into 64-bit words (`Arg::Int` words of a wide `$display` argument).
#[inline]
pub fn limbs64(w: &[u32]) -> Vec<u64> {
    w.chunks(2)
        .map(|c| c[0] as u64 | ((c.get(1).copied().unwrap_or(0) as u64) << 32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_u128(w: &[u32]) -> u128 {
        w.iter().rev().fold(0u128, |a, &x| (a << 32) | x as u128)
    }
    fn from_u128(v: u128) -> [u32; 4] {
        [
            v as u32,
            (v >> 32) as u32,
            (v >> 64) as u32,
            (v >> 96) as u32,
        ]
    }

    #[test]
    fn narrow_shifts() {
        assert_eq!(shiftl_i(1, 31), 0x8000_0000);
        assert_eq!(shiftl_i(1, 32), 0);
        assert_eq!(shiftr_q(u64::MAX, 64), 0);
        // 8-bit -128 >>> 2 == -32
        assert_eq!(shiftrs_i(8, 8, 0x80, 2), 0xE0);
        assert_eq!(shiftrs_i(8, 8, 0x80, 99), 0xFF);
    }

    #[test]
    fn narrow_signed_div() {
        assert_eq!(divs_i(8, 0xF8, 2), 0xFFFF_FFFC); // -8 / 2 = -4
        assert_eq!(divs_i(32, 0x8000_0000, 0xFFFF_FFFF), 0);
        assert_eq!(moddivs_i(8, 0xF9, 4), 0xFFFF_FFFD); // -7 % 4 = -3
        assert_eq!(div_i(5, 0), 0);
        assert!(lts_i(8, 0x80, 0x7F));
        assert!(gts_q(65 - 1, 1, 0));
    }

    #[test]
    fn wide_arith_matches_u128() {
        let a: u128 = 0x1234_5678_9abc_def0_0fed_cba9_8765_4321;
        let b: u128 = 0x0000_0000_dead_beef_1111_2222_3333_4445;
        let (wa, wb) = (from_u128(a), from_u128(b));
        let mut o = [0u32; 4];
        add_w(&mut o, &wa, &wb);
        assert_eq!(to_u128(&o), a.wrapping_add(b));
        sub_w(&mut o, &wa, &wb);
        assert_eq!(to_u128(&o), a.wrapping_sub(b));
        mul_w(&mut o, &wa, &wb);
        assert_eq!(to_u128(&o), a.wrapping_mul(b));
        negate_w(&mut o, &wa);
        assert_eq!(to_u128(&o), a.wrapping_neg());
        div_w(128, &mut o, &wa, &wb);
        assert_eq!(to_u128(&o), a / b);
        moddiv_w(128, &mut o, &wa, &wb);
        assert_eq!(to_u128(&o), a % b);
        // single-word divisor path
        let wc = from_u128(0xfff1);
        div_w(128, &mut o, &wa, &wc);
        assert_eq!(to_u128(&o), a / 0xfff1);
        moddiv_w(128, &mut o, &wa, &wc);
        assert_eq!(to_u128(&o), a % 0xfff1);
        div_w(128, &mut o, &wa, &[0; 4]);
        assert_eq!(to_u128(&o), 0);
    }

    #[test]
    fn wide_shifts_match_u128() {
        let a: u128 = 0x8234_5678_9abc_def0_0fed_cba9_8765_4321;
        let wa = from_u128(a);
        let mut o = [0u32; 4];
        for sh in [0u64, 1, 31, 32, 33, 64, 95, 127, 128, 1000] {
            shiftl_w(128, &mut o, &wa, sh);
            assert_eq!(to_u128(&o), if sh >= 128 { 0 } else { a << sh }, "shl {sh}");
            shiftr_w(128, &mut o, &wa, sh);
            assert_eq!(to_u128(&o), if sh >= 128 { 0 } else { a >> sh }, "shr {sh}");
            shiftrs_w(128, 128, &mut o, &wa, sh);
            let exp = if sh >= 128 {
                ((a as i128) >> 127) as u128
            } else {
                ((a as i128) >> sh) as u128
            };
            assert_eq!(to_u128(&o), exp, "shrs {sh}");
        }
    }

    #[test]
    fn wide_signed_div() {
        let a: i128 = -1000;
        let b: i128 = 7;
        let (wa, wb) = (from_u128(a as u128), from_u128(b as u128));
        let mut o = [0u32; 4];
        divs_w(128, &mut o, &wa, &wb);
        assert_eq!(to_u128(&o) as i128, a / b);
        moddivs_w(128, &mut o, &wa, &wb);
        assert_eq!(to_u128(&o) as i128, a % b);
        muls_w(128, &mut o, &wa, &wb);
        assert_eq!(to_u128(&o) as i128, a * b);
        assert!(lts_w(128, &wa, &wb));
        assert!(gts_w(128, &wb, &wa));
    }
}
