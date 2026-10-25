// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `carcilator_rt::native::bitvec::BitVec` is a copy of `carc_interp::BitVec` (the native runtime
//! must not depend on the interpreter). This is the independent check of that copy: random
//! four-state operands of random widths through every shared method, planes compared exactly.
use carc_interp::BitVec as I;
use carcilator_rt::native::bitvec::BitVec as N;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn pair(r: &mut Rng, w: u32) -> (I, N) {
    let n = (w as usize).div_ceil(64);
    let mode = r.below(4);
    let v: Vec<u64> = (0..n).map(|_| r.next()).collect();
    let u: Vec<u64> = (0..n)
        .map(|_| match mode {
            0 => 0,
            1 => r.next() & r.next() & r.next(),
            2 => r.next(),
            _ => 0,
        })
        .collect();
    (I::from_planes(w, &v, &u), N::from_planes(w, &v, &u))
}

fn same(i: &I, n: &N, what: &str) {
    assert_eq!(i.width(), n.width(), "{what}: width");
    assert_eq!(i.val_plane(), n.val_plane(), "{what}: val plane");
    assert_eq!(i.unk_plane(), n.unk_plane(), "{what}: unk plane");
}

#[test]
fn shared_methods_agree_on_random_operands() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for it in 0..4000 {
        let w =
            [1, 2, 7, 8, 31, 32, 33, 63, 64, 65, 100, 128, 129, 200][r.below(14) as usize] as u32;
        let w2 = if r.below(3) == 0 {
            1 + r.below(130) as u32
        } else {
            w
        };
        let (ia, na) = pair(&mut r, w);
        let (ib, nb) = pair(&mut r, w2);
        let is = r.below(2) == 0;
        macro_rules! un {
            ($($m:ident),*) => {$( same(&ia.$m(), &na.$m(), stringify!($m)); )*};
        }
        un!(not, neg, red_and, red_or, red_xor, log_not);
        macro_rules! bin {
            ($($m:ident),*) => {$( same(&ia.$m(&ib), &na.$m(&nb), stringify!($m)); )*};
        }
        bin!(
            and, or, xor, xnor, log_and, log_or, log_if, log_eq, eq, neq, case_eq, case_neq,
            wild_eq, wild_neq, add, sub, mul, shl, shr, buf_if1
        );
        // Operands of equal width for the width-sensitive group.
        let (ic, nc) = pair(&mut r, w);
        for (name, a, b) in [
            ("lt", ia.lt(&ic, is), na.lt(&nc, is)),
            ("le", ia.le(&ic, is), na.le(&nc, is)),
            ("gt", ia.gt(&ic, is), na.gt(&nc, is)),
            ("ge", ia.ge(&ic, is), na.ge(&nc, is)),
            ("div", ia.div(&ic, is), na.div(&nc, is)),
            ("rem", ia.rem(&ic, is), na.rem(&nc, is)),
            ("shrs", ia.shrs(&ic, is), na.shrs(&nc, is)),
        ] {
            same(&a, &b, name);
        }
        assert_eq!(ia.casez_match(&ic), na.casez_match(&nc), "casez {it}");
        assert_eq!(ia.casex_match(&ic), na.casex_match(&nc), "casex {it}");
        assert_eq!(ia.count_ones(), na.count_ones());
        assert_eq!(ia.onehot(), na.onehot());
        assert_eq!(ia.onehot0(), na.onehot0());
        assert_eq!(ia.to_u64(), na.to_u64());
        assert_eq!(ia.to_index(), na.to_index());
        assert_eq!(ia.to_i64(is), na.to_i64(is));
        assert_eq!(ia.truth().to_char(), na.truth().to_char());
        same(&ia.clog2(), &na.clog2(), "clog2");
        let nw = 1 + r.below(200) as u32;
        same(&ia.resize(nw), &na.resize(nw), "resize");
        same(&ia.sext(nw.max(w)), &na.sext(nw.max(w)), "sext");
        same(&ia.extend(nw, is), &na.extend(nw, is), "extend");
        let lsb = r.below(260) as i64 - 30;
        let sw = 1 + r.below(100) as u32;
        same(&ia.sel(lsb, sw), &na.sel(lsb, sw), "sel");
        let (mut ix, mut nx) = (ia.clone(), na.clone());
        ix.set_slice(lsb, &ib);
        nx.set_slice(lsb, &nb);
        same(&ix, &nx, "set_slice");
        let rn = 1 + r.below(4) as u32;
        same(&ia.repl(rn), &na.repl(rn), "repl");
        same(&I::concat(&[&ia, &ib]), &N::concat(&[&na, &nb]), "concat");
        let (lp, rp) = (r.below(2) == 0, r.below(2) == 0);
        if w2 <= 8 && w <= 64 {
            same(&ia.pow(&ib, lp, rp), &na.pow(&nb, lp, rp), "pow");
        }
    }
}
