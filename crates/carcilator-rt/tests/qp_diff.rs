// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `native::qp::Qn` (plane arithmetic at the value's own width) against `native::ops` on `BitVec`,
//! and against `native::quad::Q` where the width is at most 128: every operator over random
//! four-state operands (all of 0, 1, X, Z in every position) at widths 1, 7, 32, 33, 64, 65, 128 and 200.

use carcilator_rt::native::bitvec::{Bit, BitVec};
use carcilator_rt::native::ops::{self, Bop, Uop};
use carcilator_rt::native::qp::{L, Pl, Qn};
use carcilator_rt::native::quad::Q;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// A random four-state vector of `w` bits: a mix of fully random, mostly known, one unknown bit,
/// all X, all Z, all known, all ones.
fn rand_bv(r: &mut Rng, w: u32) -> BitVec {
    let k = w.div_ceil(64) as usize;
    let rnd = |r: &mut Rng| -> Vec<u64> { (0..k).map(|_| r.next()).collect() };
    let (v, u) = match r.next() % 8 {
        0 => (rnd(r), rnd(r)),
        1 => (rnd(r), vec![0; k]),
        2 => {
            let (a, b, c) = (rnd(r), rnd(r), rnd(r));
            (rnd(r), (0..k).map(|i| a[i] & b[i] & c[i]).collect())
        }
        3 => {
            let mut u = vec![0u64; k];
            let bit = (r.next() % u64::from(w)) as usize;
            u[bit / 64] |= 1 << (bit % 64);
            (rnd(r), u)
        }
        4 => (vec![0; k], vec![!0; k]),
        5 => (vec![!0; k], vec![!0; k]),
        6 => (vec![!0; k], vec![0; k]),
        _ => (vec![0; k], vec![0; k]),
    };
    // BitVec::from_planes masks to the width; a Z keeps (1,1)
    BitVec::from_planes(w, &v, &u)
}

/// The type checks of one width/type pair.
fn check_ops<T: Pl, const W: u32>(r: &mut Rng) {
    for iter in 0..3000u32 {
        let (ba, bb) = (rand_bv(r, W), rand_bv(r, W));
        let (a, b) = (Qn::<T, W>::from_bv(&ba), Qn::<T, W>::from_bv(&bb));
        assert_eq!(a.to_bv(), ba, "roundtrip W={W}");
        let (sa, sb) = (r.next() & 1 == 1, r.next() & 1 == 1);
        let signed = sa && sb;
        let four = r.next() & 1 == 1;
        // the result type is the operand type, or a bit
        macro_rules! same {
            ($op:expr, $e:expr) => {{
                let got: Qn<T, W> = $e;
                let got = if four {
                    got.fit4::<T, W>()
                } else {
                    got.fit2::<T, W>()
                };
                if W <= 128 {
                    // the register type `Q` computes the same planes
                    let q = Q::bin($op, Q::from_bv(&ba), sa, Q::from_bv(&bb), sb, W, four);
                    assert_eq!(got.to_bv(), q.to_bv(), "vs Q {:?} W={W} a={ba} b={bb}", $op);
                }
                assert_eq!(
                    got.to_bv(),
                    ops::bin($op, &ba, sa, &bb, sb, W, four),
                    "{:?} W={W} a={ba} b={bb} sa={sa} sb={sb} four={four}",
                    $op
                );
            }};
        }
        macro_rules! bit {
            ($op:expr, $e:expr) => {{
                let got = $e;
                let got = if four {
                    got.fit4::<T, W>()
                } else {
                    got.fit2::<T, W>()
                };
                if W <= 128 {
                    // the register type `Q` computes the same planes
                    let q = Q::bin($op, Q::from_bv(&ba), sa, Q::from_bv(&bb), sb, W, four);
                    assert_eq!(got.to_bv(), q.to_bv(), "vs Q {:?} W={W} a={ba} b={bb}", $op);
                }
                assert_eq!(
                    got.to_bv(),
                    ops::bin($op, &ba, sa, &bb, sb, W, four),
                    "{:?} W={W} a={ba} b={bb} sa={sa} sb={sb} four={four}",
                    $op
                );
            }};
        }
        same!(Bop::Add, a.add(b));
        same!(Bop::Sub, a.sub(b));
        same!(Bop::Mul, a.mul(b));
        same!(Bop::Div, a.div(b, signed));
        same!(Bop::Mod, a.rem(b, signed));
        same!(Bop::And, a.and(b));
        same!(Bop::Or, a.or(b));
        same!(Bop::Xor, a.xor(b));
        same!(Bop::Xnor, a.xnor(b));
        bit!(Bop::Eq, a.eq(b));
        bit!(Bop::Ne, a.ne(b));
        bit!(Bop::CaseEq, a.case_eq(b));
        bit!(Bop::CaseNe, a.case_ne(b));
        bit!(Bop::WildEq, a.wild_eq(b));
        bit!(Bop::WildNe, a.wild_ne(b));
        if signed {
            bit!(Bop::Lt, a.lt_s(b));
            bit!(Bop::Le, a.le_s(b));
            bit!(Bop::Gt, a.gt_s(b));
            bit!(Bop::Ge, a.ge_s(b));
        } else {
            bit!(Bop::Lt, a.lt(b));
            bit!(Bop::Le, a.le(b));
            bit!(Bop::Gt, a.gt(b));
            bit!(Bop::Ge, a.ge(b));
        }
        bit!(Bop::LogAnd, a.log_and(b));
        bit!(Bop::LogOr, a.log_or(b));
        bit!(Bop::LogImpl, a.log_impl(b));
        bit!(Bop::LogEquiv, a.log_equiv(b));
        // shifts: the amount is a small known value most of the time, else any
        let bs = if iter % 3 != 0 {
            let n = r.next() % u64::from(W + 8);
            BitVec::from_u64(W, n).resize(W)
        } else {
            bb.clone()
        };
        let b2 = Qn::<T, W>::from_bv(&bs);
        let sh = |op: Bop| ops::bin(op, &ba, sa, &bs, sb, W, true);
        assert_eq!(a.shl(b2).to_bv(), sh(Bop::Shl), "Shl W={W} a={ba} n={bs}");
        assert_eq!(a.shr(b2).to_bv(), sh(Bop::Shr), "Shr W={W} a={ba} n={bs}");
        let want = ops::bin(Bop::AShr, &ba, true, &bs, sb, W, true);
        assert_eq!(a.shrs(b2).to_bv(), want, "AShr signed W={W} a={ba} n={bs}");
        // unary
        let un = |op: Uop| {
            if W <= 128 {
                let q = Q::un(op, Q::from_bv(&ba), W, four);
                assert_eq!(q.to_bv(), ops::un(op, &ba, W, four), "Q::un {op:?} {ba}");
            }
            ops::un(op, &ba, W, four)
        };
        let fitw = |q: Qn<T, W>| {
            if four {
                q.fit4::<T, W>()
            } else {
                q.fit2::<T, W>()
            }
        };
        assert_eq!(fitw(a.neg()).to_bv(), un(Uop::Neg), "Neg {ba}");
        assert_eq!(fitw(a.not()).to_bv(), un(Uop::Not), "Not {ba}");
        assert_eq!(
            fitw(a.red_and().ext::<T, W>()).to_bv(),
            un(Uop::RedAnd),
            "RedAnd {ba}"
        );
        assert_eq!(
            fitw(a.red_or().ext::<T, W>()).to_bv(),
            un(Uop::RedOr),
            "RedOr {ba}"
        );
        assert_eq!(
            fitw(a.red_xor().ext::<T, W>()).to_bv(),
            un(Uop::RedXor),
            "RedXor {ba}"
        );
        assert_eq!(
            fitw(a.red_and().not().ext::<T, W>()).to_bv(),
            un(Uop::RedNand)
        );
        assert_eq!(
            fitw(a.red_or().not().ext::<T, W>()).to_bv(),
            un(Uop::RedNor)
        );
        assert_eq!(
            fitw(a.red_xor().not().ext::<T, W>()).to_bv(),
            un(Uop::RedXnor)
        );
        assert_eq!(
            fitw(a.log_not().ext::<T, W>()).to_bv(),
            un(Uop::LogNot),
            "LogNot {ba}"
        );
        assert_eq!(a.truth(), ba.truth(), "truth {ba}");
        assert_eq!(a.is_one(), ba.truth() == Bit::One);
        assert_eq!(a.is_zero_known(), ba.truth() == Bit::Zero);
        if W == 1 {
            // lane v9-sbody: the one-bit logical operators are the bitwise plane forms (Z reads as X in both)
            let (la, lb) = (a.ext::<u8, 1>(), b.ext::<u8, 1>());
            assert_eq!(la.log_and(lb), la.and(lb), "&& of bits {ba} {bb}");
            assert_eq!(la.log_or(lb), la.or(lb), "|| of bits {ba} {bb}");
            assert_eq!(la.log_not(), la.not(), "! of a bit {ba}");
            assert_eq!(la.eq(lb), la.xnor(lb), "== of bits {ba} {bb}");
            assert_eq!(la.ne(lb), la.xor(lb), "!= of bits {ba} {bb}");
        }
        // select (in range, partly outside, negative), extract at an unknown offset
        let lsb = (r.next() % (u64::from(W) + 40)) as i64 - 20;
        let cases: [(i64, u32); 4] = [(lsb, 1), (lsb, 5), (lsb, 33), (lsb, 130)];
        macro_rules! selw {
            ($w:literal, $t:ty) => {{
                let got = a.sel::<$t, $w>(lsb);
                assert_eq!(
                    got.to_bv(),
                    ba.sel(lsb, $w),
                    "sel W={W} a={ba} lsb={lsb} width={}",
                    $w
                );
                assert_eq!(
                    a.extract::<$t, $w>(None).to_bv(),
                    BitVec::all_x($w),
                    "extract unknown"
                );
            }};
        }
        let _ = cases;
        selw!(1, u8);
        selw!(5, u8);
        selw!(33, u64);
        selw!(130, L<3>);
        // set_slice
        macro_rules! setw {
            ($w:literal, $t:ty) => {{
                let s = rand_bv(r, $w);
                let q = Qn::<$t, $w>::from_bv(&s);
                let mut want = ba.clone();
                want.set_slice(lsb, &s);
                assert_eq!(
                    a.set_slice(lsb, q).to_bv(),
                    want,
                    "set_slice W={W} a={ba} lsb={lsb} s={s}"
                );
            }};
        }
        setw!(1, u8);
        setw!(7, u8);
        setw!(33, u64);
        setw!(130, L<3>);
        // mux: known and unknown conditions
        let cw = 1 + (r.next() % 3) as u32;
        let c = rand_bv(r, cw);
        let qc = Qn::<u8, 3>::from_bv(&c.resize(3));
        let want = ops::mux(&c.resize(3), &ba, &bb, W, true);
        let got = Qn::<T, W>::mux(qc, a, b);
        assert_eq!(got.to_bv(), want, "mux c={c} a={ba} b={bb}");
        // index
        for signed in [false, true] {
            assert_eq!(
                a.index(signed),
                ops::index(&ba, signed),
                "index {ba} signed={signed}"
            );
        }
        // case matches
        macro_rules! cm {
            ($m:literal) => {
                assert_eq!(
                    a.case_match::<$m>(b),
                    ops::case_match($m, &ba, &bb),
                    "case_match {} {ba} {bb}",
                    $m
                );
            };
        }
        cm!(0);
        cm!(1);
        cm!(2);
        cm!(3);
        // count ones
        assert_eq!(a.ones(), ba.count_ones());
        // division and the rest go through the vectors
        let d: Qn<T, W> = Qn::<T, W>::bin_bv::<T, W, T, W>(Bop::Div, a, sa, b, sb, true);
        assert_eq!(d.to_bv(), ops::bin(Bop::Div, &ba, sa, &bb, sb, W, true));
        // against Q where it exists
        if W <= 128 {
            let (qa, qb) = (Q::from_bv(&ba), Q::from_bv(&bb));
            assert_eq!(
                a.and(b).to_bv(),
                Q::bin(Bop::And, qa, false, qb, false, W, true).to_bv()
            );
        }
    }
}

#[test]
fn operators_at_every_width() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    check_ops::<u8, 1>(&mut r);
    check_ops::<u8, 7>(&mut r);
    check_ops::<u8, 8>(&mut r);
    check_ops::<u32, 32>(&mut r);
    check_ops::<u64, 33>(&mut r);
    check_ops::<u64, 64>(&mut r);
    check_ops::<u128, 65>(&mut r);
    check_ops::<u128, 128>(&mut r);
    check_ops::<L<4>, 200>(&mut r);
    check_ops::<L<3>, 129>(&mut r);
    check_ops::<L<3>, 192>(&mut r);
}

/// Conversions between widths and types: zero extension, truncation, sign extension, the fits.
fn check_conv<T: Pl, const W: u32, U: Pl, const W2: u32>(r: &mut Rng) {
    for _ in 0..2000 {
        let ba = rand_bv(r, W);
        let a = Qn::<T, W>::from_bv(&ba);
        for four in [false, true] {
            let got = if four {
                a.fit4::<U, W2>()
            } else {
                a.fit2::<U, W2>()
            };
            assert_eq!(
                got.to_bv(),
                ops::fit(ba.clone(), W2, four),
                "fit {ba} -> {W2} four={four}"
            );
            let got = if four {
                a.sext_fit4::<U, W2>()
            } else {
                a.sext_fit2::<U, W2>()
            };
            assert_eq!(
                got.to_bv(),
                ops::sext(&ba, W2, four),
                "sext {ba} -> {W2} four={four}"
            );
        }
        // concatenation of the value with another, and replication
        let bb = rand_bv(r, W2);
        let b = Qn::<U, W2>::from_bv(&bb);
        let tot = W + W2;
        let cat = Qn::<L<6>, 384>::zero().put(a, W2).put(b, 0);
        assert_eq!(
            cat.to_bv().resize(tot),
            ops::concat(&[&ba, &bb], tot, true),
            "concat {ba} {bb}"
        );
        let rep = Qn::<L<10>, 640>::rep(a, 3);
        assert_eq!(
            rep.to_bv().resize(W * 3),
            ops::replicate(&ba, 3, W * 3, true)
        );
    }
}

#[test]
fn conversions_between_widths() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    check_conv::<u8, 1, u8, 7>(&mut r);
    check_conv::<u8, 7, u8, 1>(&mut r);
    check_conv::<u8, 7, u32, 32>(&mut r);
    check_conv::<u32, 32, u64, 33>(&mut r);
    check_conv::<u64, 33, u128, 65>(&mut r);
    check_conv::<u128, 65, u8, 3>(&mut r);
    check_conv::<u64, 64, L<4>, 200>(&mut r);
    check_conv::<u128, 128, L<4>, 200>(&mut r);
    check_conv::<L<4>, 200, u128, 128>(&mut r);
    check_conv::<L<4>, 200, u8, 7>(&mut r);
    check_conv::<u8, 7, L<4>, 200>(&mut r);
    check_conv::<L<4>, 200, L<3>, 129>(&mut r);
}

/// Shifts by an amount of another width, and by a wide amount.
#[test]
fn shifts_by_amounts_of_other_types() {
    let mut r = Rng(0x0bad_cafe_1234_4321);
    for _ in 0..5000 {
        let ba = rand_bv(&mut r, 33);
        let a = Qn::<u64, 33>::from_bv(&ba);
        for nw in [3u32, 33, 70, 200] {
            let bn = if r.next().is_multiple_of(4) {
                rand_bv(&mut r, nw)
            } else {
                BitVec::from_u64(nw, r.next() % 80)
            };
            let want = |op| ops::bin(op, &ba, false, &bn, false, 33, true);
            macro_rules! go {
                ($t:ty, $w:literal) => {{
                    let n = Qn::<$t, $w>::from_bv(&bn);
                    assert_eq!(a.shl(n).to_bv(), want(Bop::Shl), "shl by {bn}");
                    assert_eq!(a.shr(n).to_bv(), want(Bop::Shr), "shr by {bn}");
                }};
            }
            match nw {
                3 => go!(u8, 3),
                33 => go!(u64, 33),
                70 => go!(u128, 70),
                _ => go!(L<4>, 200),
            }
        }
    }
}

/// `from_packed`/`from_field`/`to_field` equal the layouts of the native fields.
#[test]
fn field_layouts() {
    let mut r = Rng(0xfeed_beef_0123_4567);
    for _ in 0..3000 {
        let ba = rand_bv(&mut r, 7);
        let a = Qn::<u8, 7>::from_bv(&ba);
        let packed: u16 = u16::from(a.v) | (u16::from(a.u) << 7);
        assert_eq!(Qn::<u8, 7>::from_packed(packed), a);
        let bw = rand_bv(&mut r, 200);
        let w = Qn::<L<4>, 200>::from_bv(&bw);
        let mut f = [0u64; 8];
        w.to_field(&mut f);
        assert_eq!(Qn::<L<4>, 200>::from_field(&f), w);
        assert_eq!(f[..4], bw.val_plane()[..4]);
        assert_eq!(f[4..], bw.unk_plane()[..4]);
        let b100 = rand_bv(&mut r, 100);
        let q = Qn::<u128, 100>::from_bv(&b100);
        let mut g = [0u64; 4];
        q.to_field(&mut g);
        assert_eq!(Qn::<u128, 100>::from_field(&g), q);
    }
}

/// `qsel`, `qput` on wide two-plane fields equal the `BitVec` route (`sel`, `set_slice`).
#[test]
fn field_selects_and_puts() {
    use carcilator_rt::native::qp::{qput, qsel};
    let mut r = Rng(0x5eed_0001_0002_0003);
    for &qw in &[65u32, 100, 129, 200, 256, 475] {
        let k = qw.div_ceil(64) as usize;
        for _ in 0..300 {
            let bv = rand_bv(&mut r, qw);
            let mut f = vec![0u64; 2 * k];
            f[..k].copy_from_slice(&bv.val_plane()[..k]);
            f[k..].copy_from_slice(&bv.unk_plane()[..k]);
            for lsb in [
                -3i64,
                0,
                1,
                31,
                63,
                64,
                65,
                100,
                i64::from(qw) - 33,
                i64::from(qw) - 1,
                i64::from(qw),
            ] {
                macro_rules! go {
                    ($t:ty, $w:literal) => {{
                        assert_eq!(
                            qsel::<$t, $w>(&f, qw, lsb).to_bv(),
                            bv.sel(lsb, $w),
                            "qsel qw={qw} lsb={lsb} w={}",
                            $w
                        );
                        let s = rand_bv(&mut r, $w);
                        let q = Qn::<$t, $w>::from_bv(&s);
                        let mut g = f.clone();
                        qput::<$t, $w>(&mut g, qw, lsb, q);
                        let mut want = bv.clone();
                        want.set_slice(lsb, &s);
                        let mut wf = vec![0u64; 2 * k];
                        wf[..k].copy_from_slice(&want.val_plane()[..k]);
                        wf[k..].copy_from_slice(&want.unk_plane()[..k]);
                        assert_eq!(g, wf, "qput qw={qw} lsb={lsb} w={}", $w);
                    }};
                }
                go!(u8, 1);
                go!(u8, 8);
                go!(u64, 33);
                go!(u64, 64);
                go!(u128, 70);
                go!(u128, 128);
                go!(L<3>, 150);
            }
        }
    }
}

/// The queued non-blocking store of a wide array element: `qa_put_q`/`qa_mask_w` equal `qa_put`/`qa_mask`.
#[test]
fn queued_element_stores() {
    use carcilator_rt::native::qp::{qa_mask_w, qa_put_q};
    use carcilator_rt::native::quad::{qa_mask, qa_put};
    let mut r = Rng(0x7777_0001);
    for &qw in &[65u32, 100, 129, 200, 256] {
        for _ in 0..200 {
            for (lb, w) in [(0i64, 1u32), (3, 8), (60, 20), (64, 64), (1, 33)] {
                if lb + i64::from(w) > i64::from(qw) {
                    continue;
                }
                let n = 2 * (qw.div_ceil(64) as usize);
                let s = rand_bv(&mut r, w);
                macro_rules! go {
                    ($t:ty, $w:literal, $n:literal) => {{
                        let q = Qn::<$t, $w>::from_bv(&s);
                        let got: [u64; $n] = qa_put_q::<$n, $t, $w>(qw, lb, q);
                        let want: [u64; $n] = qa_put::<$n>(qw, lb, &s);
                        assert_eq!(got, want, "qa_put qw={qw} lb={lb} w={}", $w);
                        let gm: [u64; $n] = qa_mask_w::<$n>(qw, lb, $w);
                        assert_eq!(
                            gm,
                            qa_mask::<$n>(qw, lb, $w),
                            "qa_mask qw={qw} lb={lb} w={}",
                            $w
                        );
                    }};
                }
                match (qw, w, n) {
                    (65, 1, 4) => go!(u8, 1, 4),
                    (65, 8, 4) => go!(u8, 8, 4),
                    (65, 20, 4) => go!(u32, 20, 4),
                    (65, 33, 4) => go!(u64, 33, 4),
                    (100, 1, 4) => go!(u8, 1, 4),
                    (100, 8, 4) => go!(u8, 8, 4),
                    (100, 20, 4) => go!(u32, 20, 4),
                    (100, 64, 4) => go!(u64, 64, 4),
                    (100, 33, 4) => go!(u64, 33, 4),
                    (129, 1, 6) => go!(u8, 1, 6),
                    (129, 8, 6) => go!(u8, 8, 6),
                    (129, 20, 6) => go!(u32, 20, 6),
                    (129, 64, 6) => go!(u64, 64, 6),
                    (129, 33, 6) => go!(u64, 33, 6),
                    (200, 1, 8) => go!(u8, 1, 8),
                    (200, 8, 8) => go!(u8, 8, 8),
                    (200, 20, 8) => go!(u32, 20, 8),
                    (200, 64, 8) => go!(u64, 64, 8),
                    (200, 33, 8) => go!(u64, 33, 8),
                    (256, 1, 8) => go!(u8, 1, 8),
                    (256, 8, 8) => go!(u8, 8, 8),
                    (256, 20, 8) => go!(u32, 20, 8),
                    (256, 64, 8) => go!(u64, 64, 8),
                    (256, 33, 8) => go!(u64, 33, 8),
                    _ => {}
                }
            }
        }
    }
}

/// `Qn::rep` (binary doubling) equals `ops::replicate` for blocks of 1..65 bits repeated 1..200 times, in every
/// storage type, including results that fill the storage exactly (lane v8-xgap).
#[test]
fn replication_by_doubling() {
    fn one<T: Pl, const WP: u32, const W: u32>(r: &mut Rng, n: u32) {
        assert_eq!(WP * n, W);
        for _ in 0..400 {
            let ba = rand_bv(r, WP);
            let a = Qn::<T, WP>::from_bv(&ba);
            // the block widened to the result type, as the generated code holds it (`a` fits `T`)
            let got = Qn::<T, W>::rep(a, n);
            assert_eq!(
                got.to_bv().resize(W),
                ops::replicate(&ba, n, W, true),
                "rep {ba} x {n}"
            );
        }
    }
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    one::<u8, 1, 1>(&mut r, 1);
    one::<u8, 5, 5>(&mut r, 1);
    one::<u8, 1, 3>(&mut r, 3);
    one::<u8, 2, 8>(&mut r, 4);
    one::<u32, 3, 21>(&mut r, 7);
    one::<u64, 1, 64>(&mut r, 64);
    one::<u64, 7, 63>(&mut r, 9);
    one::<u128, 1, 71>(&mut r, 71);
    one::<u128, 1, 128>(&mut r, 128);
    one::<u128, 32, 128>(&mut r, 4);
    one::<L<2>, 1, 128>(&mut r, 128);
    one::<L<3>, 1, 129>(&mut r, 129);
    one::<L<4>, 1, 200>(&mut r, 200);
    one::<L<3>, 3, 129>(&mut r, 43);
    one::<L<5>, 2, 284>(&mut r, 142);
    one::<L<5>, 7, 287>(&mut r, 41);
    one::<L<3>, 64, 192>(&mut r, 3);
    one::<L<3>, 65, 130>(&mut r, 2);
}

/// The selects and stores of a split wide variable on its two planes (`qsel_pl`, `qsel2_pl`, `qput_pl`; lane
/// v8-xslow) equal the `BitVec` ones for every position from before the variable to past its end (a bit outside reads
/// X, a store drops the bits outside, LRM 11.5.1), and `qput_pl` reports an unknown stored bit exactly.
#[test]
fn plane_selects_and_stores_equal_the_bitvec_ones() {
    use carcilator_rt::native::qp::{qput_pl, qsel_pl, qsel2_pl};
    fn planes(b: &BitVec) -> (Vec<u64>, Vec<u64>) {
        let k = b.width().div_ceil(64) as usize;
        let (mut v, mut u) = (vec![0u64; k], vec![0u64; k]);
        for (i, x) in b.val_plane().iter().enumerate().take(k) {
            v[i] = *x;
        }
        for (i, x) in b.unk_plane().iter().enumerate().take(k) {
            u[i] = *x;
        }
        (v, u)
    }
    fn one<P: Pl, const W2: u32, const W: u32>(r: &mut Rng) {
        for _ in 0..600 {
            let ba = rand_bv(r, W);
            let (mut v, mut u) = planes(&ba);
            let lsb = (r.next() % u64::from(W + 2 * W2 + 8)) as i64 - i64::from(W2) - 4;
            // read
            let got = qsel_pl::<P, W2>(&v, &u, W, lsb);
            assert_eq!(
                got.to_bv(),
                ba.sel(lsb, W2),
                "qsel_pl W={W} W2={W2} lsb={lsb}\n{ba}"
            );
            // store
            let bs = rand_bv(r, W2);
            let q = Qn::<P, W2>::from_bv(&bs);
            let mut want = ba.clone();
            want.set_slice(lsb, &bs);
            let unk = qput_pl::<P, W2>(&mut v, &mut u, W, lsb, q);
            assert_eq!(
                BitVec::from_planes(W, &v, &u),
                want,
                "qput_pl W={W} W2={W2} lsb={lsb}"
            );
            let inside: Vec<u32> = (0..W2)
                .filter(|i| {
                    let d = lsb + i64::from(*i);
                    d >= 0 && d < i64::from(W)
                })
                .collect();
            let want_unk = inside
                .iter()
                .any(|i| bs.bit(*i) == Bit::X || bs.bit(*i) == Bit::Z);
            assert_eq!(
                unk, want_unk,
                "qput_pl unknown flag W={W} W2={W2} lsb={lsb}"
            );
        }
    }
    fn nested<P1: Pl, U: Pl, const W1: u32, const W2: u32, const W: u32>(r: &mut Rng) {
        for _ in 0..800 {
            let ba = rand_bv(r, W);
            let (v, u) = planes(&ba);
            let l1 = (r.next() % u64::from(W + W1 + 8)) as i64 - i64::from(W1) / 2 - 4;
            let l2 = (r.next() % u64::from(W1 + W2 + 8)) as i64 - i64::from(W2) / 2 - 4;
            let inner = ba.sel(l1, W1);
            let want = inner.sel(l2, W2);
            let got = qsel2_pl::<P1, U, W1, W2>(&v, &u, W, l1, l2);
            assert_eq!(
                got.to_bv(),
                want,
                "qsel2_pl W={W} W1={W1} W2={W2} l1={l1} l2={l2}"
            );
        }
    }
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    one::<u8, 1, 284>(&mut r);
    one::<u8, 8, 129>(&mut r);
    one::<u128, 71, 284>(&mut r);
    one::<u128, 71, 200>(&mut r);
    one::<u64, 64, 200>(&mut r);
    one::<u128, 100, 129>(&mut r);
    one::<L<3>, 142, 284>(&mut r);
    one::<L<5>, 284, 284>(&mut r);
    nested::<L<3>, u128, 142, 71, 284>(&mut r);
    nested::<L<3>, u8, 142, 8, 284>(&mut r);
    nested::<u128, u16, 100, 12, 200>(&mut r);
    nested::<L<3>, u64, 130, 64, 200>(&mut r);
}

/// Lane v9-xplane: the run-time-offset selects and stores (`qsel_pr`, `qput_pr`, `qput_prc`: one 8-byte window per
/// plane) equal the limb ones (`qsel_pl`, `qput_pl`, `qput_plc`) at EVERY offset from before the variable to past its end,
/// for fields of 1 to 64 bits (64 is the largest window), planes of 1 to 8 limbs, and
/// stores that leave the other bits and the other plane exactly as they were.
#[test]
fn runtime_offset_plane_selects_and_stores_equal_the_limb_ones() {
    use carcilator_rt::native::qp::{qput_pl, qput_plc, qput_pr, qput_prc, qsel_pl, qsel_pr};
    fn planes(b: &BitVec) -> (Vec<u64>, Vec<u64>) {
        let k = b.width().div_ceil(64) as usize;
        let (mut v, mut u) = (vec![0u64; k], vec![0u64; k]);
        for (i, x) in b.val_plane().iter().enumerate().take(k) {
            v[i] = *x;
        }
        for (i, x) in b.unk_plane().iter().enumerate().take(k) {
            u[i] = *x;
        }
        (v, u)
    }
    fn one<P: Pl, const W2: u32, const W: u32>(r: &mut Rng) {
        for _ in 0..3 {
            let ba = rand_bv(r, W);
            let (v0, u0) = planes(&ba);
            for lsb in -i64::from(W2) - 3..i64::from(W) + 3 {
                let a = qsel_pr::<P, W2>(&v0, &u0, W, lsb);
                let b = qsel_pl::<P, W2>(&v0, &u0, W, lsb);
                assert_eq!(a.to_bv(), b.to_bv(), "qsel_pr W={W} W2={W2} lsb={lsb}");
                assert_eq!(
                    (a.v, a.u),
                    (b.v, b.u),
                    "qsel_pr planes W={W} W2={W2} lsb={lsb}"
                );
                let q = Qn::<P, W2>::from_bv(&rand_bv(r, W2));
                let (mut v1, mut u1) = (v0.clone(), u0.clone());
                let (mut v2, mut u2) = (v0.clone(), u0.clone());
                let (mut v3, mut u3) = (v0.clone(), u0.clone());
                let (mut v4, mut u4) = (v0.clone(), u0.clone());
                let f1 = qput_pr::<P, W2>(&mut v1, &mut u1, W, lsb, q);
                let f2 = qput_pl::<P, W2>(&mut v2, &mut u2, W, lsb, q);
                assert_eq!(
                    (f1, &v1, &u1),
                    (f2, &v2, &u2),
                    "qput_pr W={W} W2={W2} lsb={lsb}"
                );
                let c1 = qput_prc::<P, W2>(&mut v3, &mut u3, W, lsb, q);
                let c2 = qput_plc::<P, W2>(&mut v4, &mut u4, W, lsb, q);
                assert_eq!(
                    (c1, &v3, &u3),
                    (c2, &v4, &u4),
                    "qput_prc W={W} W2={W2} lsb={lsb}"
                );
            }
        }
    }
    let mut r = Rng(0x51ed_270b_a1b3_f00d);
    for _ in 0..4 {
        one::<u8, 1, 64>(&mut r);
        one::<u8, 1, 65>(&mut r);
        one::<u8, 2, 448>(&mut r);
        one::<u8, 5, 73>(&mut r);
        one::<u8, 8, 128>(&mut r);
        one::<u16, 12, 200>(&mut r);
        one::<u32, 32, 96>(&mut r);
        one::<u64, 33, 64>(&mut r);
        one::<u64, 57, 64>(&mut r);
        one::<u64, 57, 193>(&mut r);
        one::<u64, 57, 448>(&mut r);
        one::<u64, 58, 130>(&mut r);
        one::<u64, 64, 64>(&mut r);
        one::<u64, 64, 130>(&mut r);
        one::<u128, 71, 284>(&mut r);
        one::<u128, 1, 1024>(&mut r);
    }
}

/// Lane v9-opx: `bin_bv` (power), `un_bv` and `case_range` compute known operands of at most 128 bits in machine words;
/// the result is what `ops::bin` / `ops::un` / `ops::case_range` give on the vectors, over operands of different
/// widths and result widths (all of 0, 1, X, Z in every position, signed and unsigned, negative exponents, a zero base).
#[test]
fn known_operands_of_the_bitvec_operators_take_the_machine_word_path() {
    fn one<
        T: Pl,
        const W: u32,
        U: Pl,
        const W2: u32,
        X: Pl,
        const W3: u32,
        R: Pl,
        const WR: u32,
    >(
        r: &mut Rng,
    ) {
        for _ in 0..4000u32 {
            let (ba, bb, bc) = (rand_bv(r, W), rand_bv(r, W2), rand_bv(r, W3));
            let (a, b, c) = (
                Qn::<T, W>::from_bv(&ba),
                Qn::<U, W2>::from_bv(&bb),
                Qn::<X, W3>::from_bv(&bc),
            );
            let (sa, sb) = (r.next() & 1 == 1, r.next() & 1 == 1);
            let four = r.next() & 1 == 1;
            for op in [Bop::Pow, Bop::Div, Bop::Mod, Bop::Mul, Bop::Sub] {
                let got: Qn<R, WR> = Qn::<T, W>::bin_bv::<U, W2, R, WR>(op, a, sa, b, sb, four);
                let want = ops::bin(op, &ba, sa, &bb, sb, WR, four);
                assert_eq!(
                    got.to_bv(),
                    want,
                    "{op:?} W={W} W2={W2} WR={WR} a={ba} b={bb} sa={sa} sb={sb} four={four}"
                );
            }
            for op in [
                Uop::Neg,
                Uop::Not,
                Uop::RedAnd,
                Uop::RedOr,
                Uop::RedXor,
                Uop::RedNand,
                Uop::RedNor,
                Uop::RedXnor,
                Uop::LogNot,
            ] {
                let got: Qn<R, WR> = Qn::<T, W>::un_bv::<R, WR>(op, a, four);
                assert_eq!(
                    got.to_bv(),
                    ops::un(op, &ba, WR, four),
                    "{op:?} W={W} a={ba}"
                );
            }
            let signed = r.next() & 1 == 1;
            assert_eq!(
                a.case_range::<U, W2, X, W3>(b, c, signed),
                ops::case_range(&ba, &bb, &bc, signed),
                "case_range W={W},{W2},{W3} v={ba} lo={bb} hi={bc} signed={signed}"
            );
            assert_eq!(
                a.case_range_general::<U, W2, X, W3>(b, c, signed),
                ops::case_range(&ba, &bb, &bc, signed)
            );
        }
    }
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    one::<u8, 3, u8, 3, u8, 3, u8, 3>(&mut r);
    one::<u8, 8, u8, 5, u8, 8, u32, 32>(&mut r);
    one::<u32, 32, u32, 32, u32, 32, u32, 32>(&mut r);
    one::<u32, 32, u8, 4, u64, 40, u64, 64>(&mut r);
    one::<u64, 64, u64, 64, u64, 64, u8, 1>(&mut r);
    one::<u128, 65, u32, 31, u128, 100, u128, 128>(&mut r);
    one::<u128, 128, u128, 128, u128, 128, u128, 100>(&mut r);
    // wider than 128 bits: the vector path
    one::<L<3>, 129, u8, 8, L<3>, 130, L<3>, 129>(&mut r);
}

/// Lane v9-otfast: `Qn::sel` of a wide source (limbs above 2: word shifts) and `Qn::set_slice` into a wide destination (the limbs the
/// source covers) equal `BitVec::sel` / `BitVec::set_slice` for every offset, in and out of range, at 1600 bits (OpenTitan's keccak state).
#[test]
fn wide_selects_and_slice_writes_equal_the_bitvec_ones() {
    fn one<U: Pl, const W2: u32, const W: u32>(r: &mut Rng, all: bool) {
        let n = if all { 2 * W } else { 400 };
        for t in 0..n {
            let ba = rand_bv(r, W);
            let lsb = if all {
                i64::from(t) - i64::from(W2) - 3
            } else {
                (r.next() % u64::from(W + 2 * W2 + 8)) as i64 - i64::from(W2) - 4
            };
            let q = Qn::<L<25>, W>::from_bv(&ba);
            assert_eq!(
                q.extract::<U, W2>(Some(lsb)).to_bv(),
                ba.sel(lsb, W2),
                "sel W={W} W2={W2} lsb={lsb}"
            );
            let bs = rand_bv(r, W2);
            let mut want = ba.clone();
            want.set_slice(lsb, &bs);
            let got = q.set_slice(lsb, Qn::<U, W2>::from_bv(&bs)).to_bv();
            assert_eq!(got, want, "set_slice W={W} W2={W2} lsb={lsb}");
        }
    }
    let mut r = Rng(0x51ce_d00d_cafe_f00d);
    one::<u8, 1, 1600>(&mut r, true);
    one::<u64, 64, 1600>(&mut r, true);
    one::<L<5>, 320, 1600>(&mut r, false);
    one::<u128, 100, 1600>(&mut r, false);
    one::<u64, 33, 1600>(&mut r, false);
    one::<L<25>, 1600, 1600>(&mut r, false);
}

/// Lane v10-qops: `qsel_pl`, `qput_pl` and `Qn::sel` of a wide source (branch-free funnel windows) equal the `BitVec` select / store at EVERY offset from
/// before the variable to past its end, for fields of 1 to 200 bits (all types: `u8` .. `L<4>`) on planes of 1 to 8 limbs, over random mixes of 0, 1, X, Z,
/// and the stores report an unknown bit exactly and leave every other bit and both planes alone.
#[test]
fn branch_free_windows_equal_the_bitvec_ones_at_every_offset() {
    use carcilator_rt::native::qp::{qput_pl, qsel_pl};
    fn planes(b: &BitVec) -> (Vec<u64>, Vec<u64>) {
        let k = b.width().div_ceil(64) as usize;
        let (mut v, mut u) = (vec![0u64; k], vec![0u64; k]);
        for (i, x) in b.val_plane().iter().enumerate().take(k) {
            v[i] = *x;
        }
        for (i, x) in b.unk_plane().iter().enumerate().take(k) {
            u[i] = *x;
        }
        (v, u)
    }
    fn one<P: Pl, const W2: u32>(r: &mut Rng, w: u32) {
        for _ in 0..2 {
            let ba = rand_bv(r, w);
            let (v0, u0) = planes(&ba);
            for lsb in -i64::from(W2) - 3..i64::from(w) + 3 {
                let got = qsel_pl::<P, W2>(&v0, &u0, w, lsb);
                assert_eq!(
                    got.to_bv(),
                    ba.sel(lsb, W2),
                    "qsel_pl w={w} W2={W2} lsb={lsb}"
                );
                let bs = rand_bv(r, W2);
                let (mut v, mut u) = (v0.clone(), u0.clone());
                let unk = qput_pl::<P, W2>(&mut v, &mut u, w, lsb, Qn::<P, W2>::from_bv(&bs));
                let mut want = ba.clone();
                want.set_slice(lsb, &bs);
                assert_eq!(
                    BitVec::from_planes(w, &v, &u),
                    want,
                    "qput_pl w={w} W2={W2} lsb={lsb}"
                );
                let want_unk = (0..W2).any(|i| {
                    let d = lsb + i64::from(i);
                    d >= 0 && d < i64::from(w) && matches!(bs.bit(i), Bit::X | Bit::Z)
                });
                assert_eq!(unk, want_unk, "qput_pl flag w={w} W2={W2} lsb={lsb}");
                // `Qn::sel` of a source wider than 128 bits
                if w > 128 {
                    let src = Qn::<L<8>, 512>::from_bv(&rand_bv(r, 512));
                    let sw = src.to_bv();
                    assert_eq!(
                        src.sel::<P, W2>(lsb).to_bv(),
                        sw.sel(lsb, W2),
                        "sel W2={W2} lsb={lsb}"
                    );
                }
            }
        }
    }
    let mut r = Rng(0x07a1_10b5_c0de_f00d);
    for w in [
        1u32, 2, 7, 8, 63, 64, 65, 100, 127, 128, 129, 130, 191, 192, 193, 200, 256, 257, 320, 448,
        511, 512,
    ] {
        macro_rules! go { ($(($p:ty, $w2:literal)),*) => { $( if $w2 <= w + 5 { one::<$p, $w2>(&mut r, w); } )* }; }
        go!(
            (u8, 1), (u8, 2), (u8, 3), (u8, 7), (u8, 8), (u16, 9), (u16, 16), (u32, 17), (u32, 31), (u32, 32),
            (u64, 33), (u64, 57), (u64, 63), (u64, 64), (u128, 65), (u128, 71), (u128, 100), (u128, 127), (u128, 128),
            (L<3>, 129), (L<3>, 142), (L<3>, 191), (L<3>, 192), (L<4>, 193), (L<4>, 200), (L<4>, 256), (L<5>, 257), (L<8>, 512)
        );
    }
}
