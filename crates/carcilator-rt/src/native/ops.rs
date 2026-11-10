// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Pure-op evaluation for generated models.
//!
//! Every function mirrors one arm of `carc-interp`'s `pure.rs` (`eval_pure_op`) with the types
//! already resolved by the generator: widths, signedness and four-stateness are arguments, not
//! looked up. `carc-codegen-native` emits calls to these, so the generated model has exactly the
//! interpreter's four-state semantics; a two-state width <= 64 fast path is layered on top of
//! them by the generator and never replaces them.

use super::bitvec::{Bit, BitVec};

/// Binary operators (the operand-to-operand subset of `carc_ir::BinOp`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bop {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    And,
    Or,
    Xor,
    Xnor,
    Shl,
    Shr,
    AShr,
    Eq,
    Ne,
    CaseEq,
    CaseNe,
    WildEq,
    WildNe,
    Lt,
    Le,
    Gt,
    Ge,
    LogAnd,
    LogOr,
    LogImpl,
    LogEquiv,
}

impl Bop {
    fn is_shift_or_pow(self) -> bool {
        matches!(self, Bop::Shl | Bop::Shr | Bop::AShr | Bop::Pow)
    }
    fn is_logical(self) -> bool {
        matches!(
            self,
            Bop::LogAnd | Bop::LogOr | Bop::LogImpl | Bop::LogEquiv
        )
    }
}

/// Unary operators.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Uop {
    Neg,
    Not,
    RedAnd,
    RedOr,
    RedXor,
    RedNand,
    RedNor,
    RedXnor,
    LogNot,
}

/// Fit a value to a stored type: width, and two-state types lose X/Z (`coerce_bits`).
#[inline]
pub fn fit(mut b: BitVec, width: u32, four_state: bool) -> BitVec {
    if b.width() != width {
        b = b.resize(width);
    }
    if !four_state && b.has_unknown() {
        let v: Vec<u64> = b
            .val_plane()
            .iter()
            .zip(b.unk_plane())
            .map(|(v, u)| v & !u)
            .collect();
        b = BitVec::from_planes(width, &v, &vec![0; v.len()]);
    }
    b
}

/// Initial values of consecutive `BitVec` fields, from the table `carc-codegen-native` writes
/// (`inittab.rs`): the constant storage of a big design as data instead of one write statement
/// per field. `tab` is lower-case hex of a byte stream of records, each
/// `skip kind w [w2] [val limbs] [unk limbs]` with every number a LEB128 varint:
/// `skip` is the gap to the next field after the previous record (the first counts from field
/// 0), `kind` 0 = zero, 6 = a two-state value of at most 64 bits (`w`, the value), 1 = `ops::fit(from_planes(w, ..), w, false)`, 2 = the same with a second
/// width `w2`, 7 and 8 = 1 and 2 with `fit(.., true)` (unknown bits kept), 3 = all-X, 4 = all-Z, 5 = all-ones. A plane has `max(1, ceil(w / 64))` limbs.
/// The values are the ones the statements would build: the same constructors are called.
///
/// # Safety
/// `base` points at `BitVec` slots that are not initialised yet (they are overwritten without a
/// drop) and are at least as many as the table names.
pub unsafe fn init_bitvecs(base: *mut BitVec, tab: &str) {
    const LUT: [u8; 256] = {
        let mut t = [0u8; 256];
        let mut i = 0;
        while i < 10 {
            t[b'0' as usize + i] = i as u8;
            i += 1;
        }
        let mut i = 0;
        while i < 6 {
            t[b'a' as usize + i] = 10 + i as u8;
            i += 1;
        }
        t
    };
    struct Rd<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl Rd<'_> {
        #[inline(always)]
        fn byte(&mut self) -> u8 {
            let (h, l) = (self.b[self.i], self.b[self.i + 1]);
            self.i += 2;
            (LUT[h as usize] << 4) | LUT[l as usize]
        }
        #[inline(always)]
        fn var(&mut self) -> u64 {
            let b = self.byte();
            if b < 0x80 {
                return u64::from(b);
            }
            let mut r = u64::from(b & 0x7f);
            let mut sh = 7;
            loop {
                let b = self.byte();
                r |= u64::from(b & 0x7f) << sh;
                if b & 0x80 == 0 {
                    return r;
                }
                sh += 7;
            }
        }
    }
    let mut r = Rd {
        b: tab.as_bytes(),
        i: 0,
    };
    let mut next = 0usize;
    let mut val = [0u64; 8];
    let mut unk = [0u64; 8];
    let mut vbig: Vec<u64> = Vec::new();
    let mut ubig: Vec<u64> = Vec::new();
    while r.i < r.b.len() {
        let idx = next + r.var() as usize;
        next = idx + 1;
        let kind = r.var();
        let w = r.var() as u32;
        let bv = match kind {
            0 => BitVec::zero_init(w),
            6 => BitVec::small_val(w, r.var()),
            1 | 2 | 7 | 8 => {
                let w2 = if kind == 2 || kind == 8 {
                    r.var() as u32
                } else {
                    w
                };
                let n = (w as usize).div_ceil(64).max(1);
                let (v, u): (&[u64], &[u64]) = if n <= 8 {
                    for x in &mut val[..n] {
                        *x = r.var();
                    }
                    for x in &mut unk[..n] {
                        *x = r.var();
                    }
                    (&val[..n], &unk[..n])
                } else {
                    vbig.clear();
                    ubig.clear();
                    for _ in 0..n {
                        vbig.push(r.var());
                    }
                    for _ in 0..n {
                        ubig.push(r.var());
                    }
                    (&vbig, &ubig)
                };
                fit(BitVec::from_exact_planes(w, v, u), w2, kind >= 7)
            }
            3 => BitVec::all_x(w),
            4 => BitVec::all_z(w),
            5 => BitVec::ones(w),
            _ => unreachable!("bad init table record"),
        };
        // SAFETY: the caller guarantees the slot exists and holds no live value
        unsafe { base.add(idx).write(bv) };
    }
}

/// The X value of a type (an out-of-range read): all-X for four-state, zero for two-state.
pub fn unknown(width: u32, four_state: bool) -> BitVec {
    if four_state {
        BitVec::all_x(width)
    } else {
        BitVec::zero(width)
    }
}

/// `Op::Un`; `w`/`four` describe the result type.
pub fn un(op: Uop, a: &BitVec, w: u32, four: bool) -> BitVec {
    let r = match op {
        Uop::Neg => a.neg(),
        Uop::Not => a.not(),
        Uop::RedAnd => a.red_and(),
        Uop::RedOr => a.red_or(),
        Uop::RedXor => a.red_xor(),
        Uop::RedNand => a.red_and().not(),
        Uop::RedNor => a.red_or().not(),
        Uop::RedXnor => a.red_xor().not(),
        Uop::LogNot => a.log_not(),
    };
    fit(r, w, four)
}

/// `Op::Bin`; `sa`/`sb` are the operand signedness, `w`/`four` the result type.
pub fn bin(op: Bop, a: &BitVec, sa: bool, b: &BitVec, sb: bool, w: u32, four: bool) -> BitVec {
    let signed = sa && sb;
    let (xe, ye);
    let (x, y) = if !op.is_shift_or_pow() && !op.is_logical() {
        let m = a.width().max(b.width());
        xe = a.extend(m, sa && signed);
        ye = b.extend(m, sb && signed);
        (&xe, &ye)
    } else {
        (a, b)
    };
    let r = match op {
        Bop::Add => x.add(y),
        Bop::Sub => x.sub(y),
        Bop::Mul => x.mul(y),
        Bop::Div => x.div(y, signed),
        Bop::Mod => x.rem(y, signed),
        Bop::Pow => x.pow(y, sa, sb),
        Bop::And => x.and(y),
        Bop::Or => x.or(y),
        Bop::Xor => x.xor(y),
        Bop::Xnor => x.xnor(y),
        Bop::Shl => x.shl(y),
        Bop::Shr => x.shr(y),
        Bop::AShr => x.shrs(y, sa),
        Bop::Eq => x.eq(y),
        Bop::Ne => x.neq(y),
        Bop::CaseEq => x.case_eq(y),
        Bop::CaseNe => x.case_neq(y),
        Bop::WildEq => x.wild_eq(y),
        Bop::WildNe => x.wild_neq(y),
        Bop::Lt => x.lt(y, signed),
        Bop::Le => x.le(y, signed),
        Bop::Gt => x.gt(y, signed),
        Bop::Ge => x.ge(y, signed),
        Bop::LogAnd => x.log_and(y),
        Bop::LogOr => x.log_or(y),
        Bop::LogImpl => x.log_if(y),
        Bop::LogEquiv => x.log_eq(y),
    };
    fit(r, w, four)
}

/// One item of `Op::Inside`.
pub enum InsideItem<'a> {
    /// `x ==? v`
    Value(&'a BitVec),
    /// `lo <= x <= hi`, with the signedness of the range comparison already combined.
    Range(&'a BitVec, &'a BitVec, bool),
}

/// `Op::Inside`: a 1-bit result.
pub fn inside(x: &BitVec, items: &[InsideItem<'_>]) -> BitVec {
    let mut any_x = false;
    let mut hit = false;
    for it in items {
        let r = match it {
            InsideItem::Value(y) => x.wild_eq(y).bit(0),
            InsideItem::Range(lo, hi, s) => {
                let a = x.ge(lo, *s);
                let b = x.le(hi, *s);
                a.and(&b).bit(0)
            }
        };
        match r {
            Bit::One => {
                hit = true;
                break;
            }
            Bit::Zero => {}
            _ => any_x = true,
        }
    }
    BitVec::splat(
        1,
        if hit {
            Bit::One
        } else if any_x {
            Bit::X
        } else {
            Bit::Zero
        },
    )
}

/// `Op::Concat`.
pub fn concat(parts: &[&BitVec], w: u32, four: bool) -> BitVec {
    fit(BitVec::concat(parts), w, four)
}

/// `Op::Replicate`.
pub fn replicate(a: &BitVec, n: u32, w: u32, four: bool) -> BitVec {
    fit(a.repl(n), w, four)
}

/// `Op::Extract` with the offset already converted by [`index`].
pub fn extract(a: &BitVec, lsb: Option<i64>, width: u32, w: u32, four: bool) -> BitVec {
    match lsb {
        Some(l) => fit(a.sel(l, width), w, four),
        None => fit(BitVec::all_x(width), w, four),
    }
}

/// [`extract`] of the two-state wide native field `a` (`wv` bits, high bits zero) without building a
/// `BitVec` of the whole field: only the selected limbs are copied.
pub fn extract_words(
    a: &[u64],
    wv: u32,
    lsb: Option<i64>,
    width: u32,
    w: u32,
    four: bool,
) -> BitVec {
    match lsb {
        Some(l) if l >= 0 && width > 0 && l as u64 + u64::from(width) <= u64::from(wv) => {
            let l = l as usize;
            let nl = (width as usize).div_ceil(64);
            let mut r = BitVec::zero(width);
            let (q, b) = (l / 64, (l % 64) as u32);
            for i in 0..nl {
                let lo = a.get(q + i).copied().unwrap_or(0) >> b;
                let hi = if b > 0 {
                    a.get(q + i + 1).copied().unwrap_or(0) << (64 - b)
                } else {
                    0
                };
                r.set_limb(i, lo | hi, 0);
            }
            fit(r, w, four)
        }
        _ => extract(
            &BitVec::from_planes(wv, a, &vec![0u64; a.len()]),
            lsb,
            width,
            w,
            four,
        ),
    }
}

/// An index operand as a number (`None` when it has unknown bits or does not fit).
#[inline]
pub fn index(a: &BitVec, signed: bool) -> Option<i64> {
    a.to_i64(signed)
}

/// Unpacked storage position of a declared index (`carc_ir::Range::position`).
#[inline]
pub fn upos(idx: Option<i64>, left: i32, right: i32) -> Option<usize> {
    let i = idx?;
    let len = i64::from((left - right).unsigned_abs()) + 1;
    let d = (i - i64::from(left)) * if left >= right { -1 } else { 1 };
    (0..len).contains(&d).then_some(d as usize)
}

/// Bit offset of a packed-array element: `Range::offset(idx) * elem_width`, `None` when out of
/// range (`carc_ir::Range::offset`).
#[inline]
pub fn poff(idx: Option<i64>, left: i32, right: i32, elem_width: i64) -> Option<i64> {
    let i = idx?;
    let (lo, hi, desc) = if left >= right {
        (i64::from(right), i64::from(left), true)
    } else {
        (i64::from(left), i64::from(right), false)
    };
    if i < lo || i > hi {
        return None;
    }
    Some((if desc { i - lo } else { hi - i }) * elem_width)
}

/// Sum of two optional bit offsets (merged consecutive part-selects).
#[inline]
pub fn addo(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    Some(a? + b?)
}

/// `Op::SExt`.
pub fn sext(a: &BitVec, w: u32, four: bool) -> BitVec {
    fit(a.sext(w), w, four)
}

/// `Op::Mux` on bit vectors.
pub fn mux(c: &BitVec, a: &BitVec, b: &BitVec, w: u32, four: bool) -> BitVec {
    match c.truth() {
        Bit::One => a.clone(),
        Bit::Zero => b.clone(),
        _ => {
            let m = a.width().max(b.width());
            let (x, y) = (a.resize(m), b.resize(m));
            let mut r = x.clone();
            for i in 0..m {
                if x.bit(i) != y.bit(i) || x.bit(i).is_unknown() {
                    r.set_bit(i, Bit::X);
                }
            }
            fit(r, w, four)
        }
    }
}

/// `Op::IntToReal`.
pub fn int_to_real(a: &BitVec, signed: bool) -> f64 {
    let v: Vec<u64> = a
        .val_plane()
        .iter()
        .zip(a.unk_plane())
        .map(|(v, u)| v & !u)
        .collect();
    let b = BitVec::from_planes(a.width(), &v, &vec![0; v.len()]);
    let mut r = 0.0f64;
    let neg = signed && b.msb() == Bit::One;
    let mag = if neg { b.neg() } else { b };
    for l in mag.val_plane().iter().rev() {
        r = r * 18446744073709551616.0 + *l as f64;
    }
    if neg { -r } else { r }
}

/// `VL_RTOIROUND_{Q,W}_D` (`verilated_funcs.h:3392`): `x` rounded half away from zero, as the
/// exact integer modulo 2^`w` (no saturation); zero for NaN, infinity and magnitudes whose
/// lowest set bit lies at or above bit `w.max(64)`.
fn real_to_bits_round(x: f64, w: u32) -> BitVec {
    let r = x.round();
    if r == 0.0 || !r.is_finite() {
        return BitVec::zero(w);
    }
    let q = r.to_bits();
    let lsb = ((q >> 52) & 0x7ff) as i64 - 1023 - 52;
    let mant = (q & ((1u64 << 52) - 1)) | (1u64 << 52);
    let ww = w.max(64);
    let mut out = if lsb < 0 {
        BitVec::from_u64(ww, mant.checked_shr((-lsb) as u32).unwrap_or(0))
    } else if lsb < i64::from(ww) {
        BitVec::from_u64(ww, mant).shl(&BitVec::from_u64(32, lsb as u64))
    } else {
        BitVec::zero(ww)
    };
    if r < 0.0 {
        out = out.neg();
    }
    out.resize(w)
}

/// `Op::RealToInt`.
pub fn real_to_int(x: f64, w: u32, four: bool) -> BitVec {
    fit(real_to_bits_round(x, w), w, four)
}

/// `Op::BitsToReal`.
pub fn bits_to_real(a: &BitVec) -> f64 {
    f64::from_bits(a.low_u64())
}

/// `Op::RealToBits`.
pub fn real_to_bits(x: f64) -> BitVec {
    BitVec::from_u64(64, x.to_bits())
}

/// A one-bit 0/1.
#[inline]
pub fn flag(c: bool) -> BitVec {
    BitVec::from_u64(1, u64::from(c))
}

/// Real binary operators.
#[derive(Clone, Copy)]
pub enum Rbop {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Atan2,
    Hypot,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LogAnd,
    LogOr,
}

/// `Op::RealBin` for the arithmetic operators.
pub fn real_bin(op: Rbop, x: f64, y: f64) -> f64 {
    match op {
        Rbop::Add => x + y,
        Rbop::Sub => x - y,
        Rbop::Mul => x * y,
        Rbop::Div => x / y,
        Rbop::Pow => x.powf(y),
        Rbop::Atan2 => x.atan2(y),
        Rbop::Hypot => x.hypot(y),
        _ => 0.0,
    }
}

/// `Op::RealBin` for the predicates (a one-bit result).
pub fn real_cmp(op: Rbop, x: f64, y: f64) -> BitVec {
    flag(match op {
        Rbop::Eq => x == y,
        Rbop::Ne => x != y,
        Rbop::Lt => x < y,
        Rbop::Le => x <= y,
        Rbop::Gt => x > y,
        Rbop::Ge => x >= y,
        Rbop::LogAnd => x != 0.0 && y != 0.0,
        Rbop::LogOr => x != 0.0 || y != 0.0,
        _ => false,
    })
}

/// A case item comparison for `Switch` (`mode`: 0 case, 1 casez, 2 casex, 3 inside).
pub fn case_match(mode: u8, v: &BitVec, item: &BitVec) -> bool {
    match mode {
        0 => v.case_eq(item).bit(0) == Bit::One,
        1 => v.casez_match(item),
        2 => v.casex_match(item),
        _ => v.wild_eq(item).bit(0) == Bit::One,
    }
}

/// A case range item (`Inside` only).
pub fn case_range(v: &BitVec, lo: &BitVec, hi: &BitVec, signed: bool) -> bool {
    v.ge(lo, signed).and(&v.le(hi, signed)).bit(0) == Bit::One
}

#[cfg(test)]
mod extract_words_tests {
    use super::*;

    /// `extract_words` of a two-state wide field equals `extract` of its `BitVec`, in range, out of
    /// range and with an unknown offset.
    #[test]
    fn extract_words_equals_extract() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for wv in [129u32, 200, 640, 5993] {
            let k = (wv as usize).div_ceil(64);
            let mut a: Vec<u64> = (0..k).map(|_| next()).collect();
            if wv % 64 != 0 {
                a[k - 1] &= (1u64 << (wv % 64)) - 1;
            }
            let whole = BitVec::from_planes(wv, &a, &vec![0u64; k]);
            for width in [1u32, 7, 64, 65, 128, 129, 300] {
                if width > wv {
                    continue;
                }
                let mut offs: Vec<Option<i64>> =
                    vec![None, Some(-3), Some(wv as i64 - 1), Some(wv as i64)];
                for _ in 0..40 {
                    offs.push(Some((next() % u64::from(wv)) as i64));
                }
                offs.push(Some(i64::from(wv - width)));
                for lsb in offs {
                    for (w, four) in [(width, false), (width, true), (width + 3, false)] {
                        let got = extract_words(&a, wv, lsb, width, w, four);
                        let want = extract(&whole, lsb, width, w, four);
                        assert_eq!(
                            got, want,
                            "wv {wv} width {width} lsb {lsb:?} w {w} four {four}"
                        );
                    }
                }
            }
        }
    }
}
