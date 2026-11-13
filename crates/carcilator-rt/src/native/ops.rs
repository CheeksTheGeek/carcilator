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

/// The value of a fully known vector of 1..=128 bits (`None` otherwise): the operand test of the machine-word
/// fast paths of [`un`] and [`bin`].
#[inline(always)]
fn known128(a: &BitVec) -> Option<u128> {
    let w = a.width();
    if w == 0 || w > 128 || a.has_unknown() {
        return None;
    }
    let v = a.val_plane();
    Some(u128::from(v[0]) | (u128::from(v.get(1).copied().unwrap_or(0)) << 64))
}

#[inline(always)]
fn mask128(w: u32) -> u128 {
    if w >= 128 { !0 } else { (1u128 << w) - 1 }
}

/// `x` (`w` bits, high bits zero) sign-extended to an `i128`.
#[inline(always)]
fn sx128(x: u128, w: u32) -> i128 {
    let sh = 128 - w;
    ((x << sh) as i128) >> sh
}

/// A known result of `rw` natural bits, fitted to the stored type `w` (what `fit` does to a known vector:
/// truncate or zero-extend; a two-state type loses nothing).
#[inline(always)]
fn known_result(r: u128, rw: u32, w: u32) -> BitVec {
    let r = r & mask128(rw.min(w).min(128));
    BitVec::from_planes(w, &[r as u64, (r >> 64) as u64], &[0, 0])
}

/// [`un`] of a known operand of at most 128 bits in machine words: `(value, natural width)`.
#[inline]
fn un_known(op: Uop, x: u128, wa: u32) -> (u128, u32) {
    let m = mask128(wa);
    match op {
        Uop::Neg => (0u128.wrapping_sub(x) & m, wa),
        Uop::Not => (!x & m, wa),
        Uop::RedAnd => (u128::from(x == m), 1),
        Uop::RedOr => (u128::from(x != 0), 1),
        Uop::RedXor => (u128::from(x.count_ones() & 1), 1),
        Uop::RedNand => (u128::from(x != m), 1),
        Uop::RedNor => (u128::from(x == 0), 1),
        Uop::RedXnor => (u128::from(x.count_ones() & 1 == 0), 1),
        Uop::LogNot => (u128::from(x == 0), 1),
    }
}

/// `Op::Un`; `w`/`four` describe the result type.
pub fn un(op: Uop, a: &BitVec, w: u32, four: bool) -> BitVec {
    if w != 0
        && let Some(x) = known128(a)
    {
        let (r, rw) = un_known(op, x, a.width());
        return known_result(r, rw, w);
    }
    un_general(op, a, w, four)
}

/// [`un`] on the general four-state vectors (the reference of the machine-word path).
pub fn un_general(op: Uop, a: &BitVec, w: u32, four: bool) -> BitVec {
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

/// [`bin`] of known operands of at most 128 bits in machine words: `(value, natural width)`, `None` for the
/// cases left to the general path (division by zero, a negative signed exponent).
#[inline]
fn bin_known(
    op: Bop,
    x: u128,
    wa: u32,
    sa: bool,
    y: u128,
    wb: u32,
    sb: bool,
) -> Option<(u128, u32)> {
    let signed = sa && sb;
    let b1 = |c: bool| Some((u128::from(c), 1));
    match op {
        Bop::LogAnd => return b1(x != 0 && y != 0),
        Bop::LogOr => return b1(x != 0 || y != 0),
        Bop::LogImpl => return b1(x == 0 || y != 0),
        Bop::LogEquiv => return b1((x != 0) == (y != 0)),
        Bop::Shl | Bop::Shr | Bop::AShr => {
            // the amount is unsigned and may not fit: it then shifts everything out
            let n = if y > u128::from(u32::MAX) {
                u32::MAX
            } else {
                y as u32
            };
            let m = mask128(wa);
            return Some((
                match op {
                    Bop::Shl if n < wa => (x << n) & m,
                    Bop::Shr if n < wa => x >> n,
                    Bop::AShr if sa => ((sx128(x, wa) >> n.min(127)) as u128) & m,
                    Bop::AShr if n < wa => x >> n,
                    _ => 0,
                },
                wa,
            ));
        }
        Bop::Pow => {
            if sb && wb > 0 && (y >> (wb - 1)) & 1 == 1 {
                return None;
            }
            let m = mask128(wa);
            let (mut e, mut p, mut r) = (y, x, 1u128 & m);
            if e == 0 {
                return Some((r, wa));
            }
            if x == 0 {
                return Some((0, wa));
            }
            while e != 0 {
                if e & 1 == 1 {
                    r = r.wrapping_mul(p) & m;
                }
                p = p.wrapping_mul(p) & m;
                e >>= 1;
            }
            return Some((r, wa));
        }
        _ => {}
    }
    let m = wa.max(wb);
    let mm = mask128(m);
    let ext = |v: u128, w: u32| {
        if signed && w < m {
            (sx128(v, w) as u128) & mm
        } else {
            v
        }
    };
    let (ex, ey) = (ext(x, wa), ext(y, wb));
    let cmp = || {
        if signed {
            sx128(ex, m).cmp(&sx128(ey, m))
        } else {
            ex.cmp(&ey)
        }
    };
    use std::cmp::Ordering::{Greater, Less};
    match op {
        Bop::Add => Some((ex.wrapping_add(ey) & mm, m)),
        Bop::Sub => Some((ex.wrapping_sub(ey) & mm, m)),
        Bop::Mul => Some((ex.wrapping_mul(ey) & mm, m)),
        Bop::Div | Bop::Mod => {
            if ey == 0 {
                return None;
            }
            let r = if signed {
                let (sx, sy) = (sx128(ex, m), sx128(ey, m));
                (if op == Bop::Mod {
                    sx.wrapping_rem(sy)
                } else {
                    sx.wrapping_div(sy)
                }) as u128
            } else if op == Bop::Mod {
                ex % ey
            } else {
                ex / ey
            };
            Some((r & mm, m))
        }
        Bop::And => Some((ex & ey, m)),
        Bop::Or => Some((ex | ey, m)),
        Bop::Xor => Some((ex ^ ey, m)),
        Bop::Xnor => Some((!(ex ^ ey) & mm, m)),
        Bop::Eq | Bop::CaseEq | Bop::WildEq => b1(ex == ey),
        Bop::Ne | Bop::CaseNe | Bop::WildNe => b1(ex != ey),
        Bop::Lt => b1(cmp() == Less),
        Bop::Le => b1(cmp() != Greater),
        Bop::Gt => b1(cmp() == Greater),
        Bop::Ge => b1(cmp() != Less),
        _ => None,
    }
}

/// [`bin`] of fully known operands of at most 128 bits, for the typed four-state code (`qp::Qn::bin_bv`): the
/// value fitted to `w` bits (truncated; the high bits of a narrower natural width are zero), or `None` for the cases
/// the general path owns (division by zero, a negative signed exponent).
#[inline]
pub fn bin_known_fit(
    op: Bop,
    x: u128,
    wa: u32,
    sa: bool,
    y: u128,
    wb: u32,
    sb: bool,
    w: u32,
) -> Option<u128> {
    let (r, rw) = bin_known(op, x, wa, sa, y, wb, sb)?;
    Some(r & mask128(rw.min(w).min(128)))
}

/// [`un`] of a known operand of at most 128 bits, fitted to `w` bits (`qp::Qn::un_bv`).
#[inline]
pub fn un_known_fit(op: Uop, x: u128, wa: u32, w: u32) -> u128 {
    let (r, rw) = un_known(op, x, wa);
    r & mask128(rw.min(w).min(128))
}

/// A case range item `lo <= v <= hi` on known operands of at most 128 bits: each comparison is made at the
/// width of its pair of operands, signed when `signed` (what `case_range` does on the vectors).
#[inline]
pub fn range_known(v: u128, wv: u32, lo: u128, wl: u32, hi: u128, wh: u32, signed: bool) -> bool {
    if signed {
        // sign-extended to a common width: an `i128` holds every operand
        let x = sx128(v, wv);
        sx128(lo, wl) <= x && x <= sx128(hi, wh)
    } else {
        lo <= v && v <= hi
    }
}

/// `Op::Bin`; `sa`/`sb` are the operand signedness, `w`/`four` the result type.
///
/// Fully known operands of at most 128 bits (a testbench counter, an address) are computed in machine words and
/// the result is built once; everything else, and every special case, takes [`bin_general`].
pub fn bin(op: Bop, a: &BitVec, sa: bool, b: &BitVec, sb: bool, w: u32, four: bool) -> BitVec {
    if w != 0
        && let (Some(x), Some(y)) = (known128(a), known128(b))
        && let Some((r, rw)) = bin_known(op, x, a.width(), sa, y, b.width(), sb)
    {
        return known_result(r, rw, w);
    }
    bin_general(op, a, sa, b, sb, w, four)
}

/// [`bin`] on the general four-state vectors (the reference of the machine-word path).
pub fn bin_general(
    op: Bop,
    a: &BitVec,
    sa: bool,
    b: &BitVec,
    sb: bool,
    w: u32,
    four: bool,
) -> BitVec {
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

/// `Op::BitsToShort`.
pub fn bits_to_short(a: &BitVec) -> f64 {
    f64::from(f32::from_bits(a.low_u64() as u32))
}

/// `Op::ShortToBits`.
pub fn short_to_bits(x: f64) -> BitVec {
    BitVec::from_u64(32, u64::from((x as f32).to_bits()))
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

#[cfg(test)]
mod machine_word_tests {
    use super::*;

    const OPS: [Bop; 27] = [
        Bop::Add,
        Bop::Sub,
        Bop::Mul,
        Bop::Div,
        Bop::Mod,
        Bop::Pow,
        Bop::And,
        Bop::Or,
        Bop::Xor,
        Bop::Xnor,
        Bop::Shl,
        Bop::Shr,
        Bop::AShr,
        Bop::Eq,
        Bop::Ne,
        Bop::CaseEq,
        Bop::CaseNe,
        Bop::WildEq,
        Bop::WildNe,
        Bop::Lt,
        Bop::Le,
        Bop::Gt,
        Bop::Ge,
        Bop::LogAnd,
        Bop::LogOr,
        Bop::LogImpl,
        Bop::LogEquiv,
    ];
    const UOPS: [Uop; 9] = [
        Uop::Neg,
        Uop::Not,
        Uop::RedAnd,
        Uop::RedOr,
        Uop::RedXor,
        Uop::RedNand,
        Uop::RedNor,
        Uop::RedXnor,
        Uop::LogNot,
    ];

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        /// A value of width `w`: random, zero, one, all ones, the sign bit alone, a small number or a power of two.
        fn value(&mut self, w: u32, unknown_pct: u64) -> BitVec {
            let n = (w as usize).div_ceil(64);
            let mut v: Vec<u64> = (0..n).map(|_| self.next()).collect();
            match self.next() % 8 {
                0 => v.iter_mut().for_each(|x| *x = 0),
                1 => {
                    v.iter_mut().for_each(|x| *x = 0);
                    v[0] = 1;
                }
                2 => v.iter_mut().for_each(|x| *x = !0),
                3 => {
                    v.iter_mut().for_each(|x| *x = 0);
                    let b = w - 1;
                    v[(b / 64) as usize] = 1 << (b % 64);
                }
                4 => {
                    let s = self.next() % 12;
                    v.iter_mut().skip(1).for_each(|x| *x = 0);
                    v[0] = (self.next() % 300) >> s;
                }
                _ => {}
            }
            let u: Vec<u64> = if self.next() % 100 < unknown_pct {
                (0..n).map(|_| self.next() & self.next()).collect()
            } else {
                vec![0; n]
            };
            BitVec::from_planes(w, &v, &u)
        }
    }

    /// The machine-word paths of `ops::bin` and `ops::un` equal the general four-state paths for every operator,
    /// width on both sides of 64 and 128, signedness, result width and two-/four-state result type
    /// (division by zero and unknown operands included: they take the general path).
    #[test]
    fn machine_word_ops_match_the_general_vectors() {
        let widths = [
            1u32, 2, 7, 8, 31, 32, 33, 63, 64, 65, 100, 127, 128, 129, 200,
        ];
        let rws = [1u32, 8, 32, 64, 65, 128, 130];
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let mut cases = 0u64;
        for _ in 0..40_000 {
            let wa = widths[(rng.next() % widths.len() as u64) as usize];
            let wb = widths[(rng.next() % widths.len() as u64) as usize];
            let (a, b) = (rng.value(wa, 3), rng.value(wb, 3));
            for op in OPS {
                for (sa, sb) in [(false, false), (true, true), (true, false), (false, true)] {
                    let w = rws[(rng.next() % rws.len() as u64) as usize];
                    let four = rng.next() & 1 == 1;
                    let want = bin_general(op, &a, sa, &b, sb, w, four);
                    let got = bin(op, &a, sa, &b, sb, w, four);
                    assert_eq!(
                        got, want,
                        "{op:?} a {a} ({wa}, signed {sa}) b {b} ({wb}, signed {sb}) w {w} four {four}"
                    );
                    cases += 1;
                }
            }
            for op in UOPS {
                let w = rws[(rng.next() % rws.len() as u64) as usize];
                let four = rng.next() & 1 == 1;
                assert_eq!(
                    un(op, &a, w, four),
                    un_general(op, &a, w, four),
                    "{op:?} a {a} ({wa}) w {w}"
                );
                cases += 1;
            }
        }
        assert!(cases > 4_000_000, "{cases}");
    }
}
