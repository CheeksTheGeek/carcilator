// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `native::quad::Q` against `native::ops` on `BitVec`: every register operation must give the
//! same planes as the vector operation, over random four-state operands (all of 0, 1, X, Z in
//! every position), widths 1..=128, both signednesses and result types.

use carcilator_rt::native::bitvec::{Bit, BitVec};
use carcilator_rt::native::ops::{self, Bop, Uop};
use carcilator_rt::native::quad::Q;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn wide(&mut self) -> u128 {
        (u128::from(self.next()) << 64) | u128::from(self.next())
    }
}

const WIDTHS: [u32; 16] = [1, 2, 3, 4, 7, 8, 9, 16, 31, 32, 33, 63, 64, 65, 100, 128];

fn rand_q(r: &mut Rng, w: u32) -> Q {
    // a mix: fully random, mostly known, mostly known with one unknown bit, all one state
    let (v, u) = match r.next() % 6 {
        0 => (r.wide(), r.wide()),
        1 => (r.wide(), 0),
        2 => (r.wide(), r.wide() & r.wide() & r.wide()),
        3 => (r.wide(), 1u128 << (r.next() % u64::from(w))),
        4 => (0, !0),
        _ => (!0, !0),
    };
    Q::new(w, v, u)
}

fn rq(r: &mut Rng) -> Q {
    let w = rand_w(r);
    rand_q(r, w)
}

fn rand_w(r: &mut Rng) -> u32 {
    WIDTHS[(r.next() % WIDTHS.len() as u64) as usize]
}

const BOPS: [Bop; 27] = [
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

#[test]
fn roundtrip_and_fit() {
    let mut r = Rng(0x9e3779b97f4a7c15);
    for _ in 0..20000 {
        let w = rand_w(&mut r);
        let a = rand_q(&mut r, w);
        assert_eq!(Q::from_bv(&a.to_bv()), a);
        let w2 = rand_w(&mut r);
        for four in [false, true] {
            assert_eq!(
                a.fit(w2, four).to_bv(),
                ops::fit(a.to_bv(), w2, four),
                "fit {a:?} -> {w2} four={four}"
            );
        }
        assert_eq!(a.sext(w2).to_bv(), a.to_bv().sext(w2), "sext {a:?} -> {w2}");
        assert_eq!(
            a.sext_fit(w2, true).to_bv(),
            ops::sext(&a.to_bv(), w2, true)
        );
        assert_eq!(
            a.fit(w2, false).v,
            a.to_int(w2),
            "to_int is the two-state fit"
        );
        assert_eq!(a.truth(), a.to_bv().truth(), "truth {a:?}");
        assert_eq!(a.is_one(), a.to_bv().truth() == Bit::One);
    }
}

#[test]
fn unary() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    for _ in 0..30000 {
        let w = rand_w(&mut r);
        let a = rand_q(&mut r, w);
        let op = UOPS[(r.next() % UOPS.len() as u64) as usize];
        let rw = rand_w(&mut r);
        let four = r.next() & 1 == 1;
        assert_eq!(
            Q::un(op, a, rw, four).to_bv(),
            ops::un(op, &a.to_bv(), rw, four),
            "{op:?} {a:?} -> {rw} four={four}"
        );
    }
}

#[test]
fn binary() {
    let mut r = Rng(0xdead_beef_cafe_f00d);
    for i in 0..400000u32 {
        let (wa, wb) = (rand_w(&mut r), rand_w(&mut r));
        let a = rand_q(&mut r, wa);
        let mut b = rand_q(&mut r, wb);
        // shift amounts and divisors: mostly small known values
        if i % 3 == 0 {
            b = Q::int(wb, u128::from(r.next() % 140));
        }
        let op = BOPS[(r.next() % BOPS.len() as u64) as usize];
        let (sa, sb) = (r.next() & 1 == 1, r.next() & 1 == 1);
        let rw = rand_w(&mut r);
        let four = r.next() & 1 == 1;
        assert_eq!(
            Q::bin(op, a, sa, b, sb, rw, four).to_bv(),
            ops::bin(op, &a.to_bv(), sa, &b.to_bv(), sb, rw, four),
            "{op:?} {a:?} {b:?} sa={sa} sb={sb} -> {rw} four={four}"
        );
    }
}

#[test]
fn select_concat_mux_index_case() {
    let mut r = Rng(0x0bad_cafe_1234_4321);
    for _ in 0..200000 {
        let w = rand_w(&mut r);
        let a = rand_q(&mut r, w);
        // extract with in-range, partly out-of-range and negative offsets
        let width = 1 + (r.next() % 70) as u32;
        let lsb = (r.next() % 200) as i64 - 40;
        let rw = rand_w(&mut r);
        let four = r.next() & 1 == 1;
        assert_eq!(
            a.extract(Some(lsb), width, rw, four).to_bv(),
            ops::extract(&a.to_bv(), Some(lsb), width, rw, four),
            "extract {a:?} {lsb} +: {width}"
        );
        assert_eq!(
            a.extract(None, width, rw, four).to_bv(),
            ops::extract(&a.to_bv(), None, width, rw, four)
        );
        // set_slice
        let sw = 1 + (r.next() % 40) as u32;
        let s = rand_q(&mut r, sw);
        let mut bv = a.to_bv();
        bv.set_slice(lsb, &s.to_bv());
        assert_eq!(
            a.set_slice(lsb, s).to_bv(),
            bv,
            "set_slice {a:?} {lsb} {s:?}"
        );
        // concat (total at most 128)
        let (w1, w2) = (1 + (r.next() % 60) as u32, 1 + (r.next() % 60) as u32);
        let (p, q) = (rand_q(&mut r, w1), rand_q(&mut r, w2));
        let tot = w1 + w2;
        let ccw = 1 + (r.next() % 128) as u32;
        assert_eq!(
            Q::concat(&[p, q], ccw, four).to_bv(),
            ops::concat(&[&p.to_bv(), &q.to_bv()], ccw, four)
        );
        let n = 1 + (r.next() % 4) as u32;
        if p.w * n <= 128 {
            assert_eq!(
                p.replicate(n, ccw, four).to_bv(),
                ops::replicate(&p.to_bv(), n, ccw, four)
            );
        }
        let _ = tot;
        // mux
        let cw = 1 + (r.next() % 3) as u32;
        let c = rand_q(&mut r, cw);
        let (x, y) = (rq(&mut r), rq(&mut r));
        assert_eq!(
            Q::mux(c, x, y, rw, four).to_bv(),
            ops::mux(&c.to_bv(), &x.to_bv(), &y.to_bv(), rw, four),
            "mux {c:?} {x:?} {y:?}"
        );
        // index
        for signed in [false, true] {
            assert_eq!(
                a.index(signed),
                ops::index(&a.to_bv(), signed),
                "index {a:?}"
            );
        }
        // case
        let it = rq(&mut r);
        for mode in 0..4u8 {
            assert_eq!(
                Q::case_match(mode, a, it),
                ops::case_match(mode, &a.to_bv(), &it.to_bv()),
                "case_match mode {mode} {a:?} {it:?}"
            );
        }
    }
}
