// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Exact solving of a constraint problem by bit-blasting to CNF (child module of `solve`, so it
//! shares the expression types). See `docs/spikes/v8-solver.md` for the design.
//!
//! Every [`Node`] becomes a bit vector of the node's width; the circuits reproduce [`eval`] bit
//! for bit (the property test compares them on random expressions and assignments), so a
//! satisfying assignment of the CNF is a solution of the constraints and an unsatisfiable CNF
//! means the constraints have no solution.

use super::*;
use crate::sat::{Cnf, Lit, Res, Sat, lit};
use std::collections::HashMap;

type Bv = Vec<Lit>;

const T: Lit = 0;
const F: Lit = 1;

/// The most SAT conflicts one solve may use before it gives up.
const CONFLICTS: u64 = 200_000;
/// Cells of the uniform sampler hold at most this many solutions.
/// Conflicts one sampling solve may use, and all the cells of one sample together.
const CELL_CONFLICTS: u64 = 5_000;
const SAMPLE_CONFLICTS: u64 = 12_000;
/// Projections wider than this are not hashed (see [`sample`]).
const MAX_HASH_BITS: usize = 24;
const PIVOT: usize = 24;
/// Clause budget of one problem.
const MAX_CLAUSES: usize = 6_000_000;

struct B {
    cnf: Cnf,
    and_memo: HashMap<(Lit, Lit), Lit>,
    xor_memo: HashMap<(Lit, Lit), Lit>,
    blown: bool,
}

fn not(a: Lit) -> Lit {
    a ^ 1
}

impl B {
    fn new() -> B {
        let mut cnf = Cnf::default();
        cnf.new_var();
        cnf.clauses.push(vec![T]);
        B {
            cnf,
            and_memo: HashMap::new(),
            xor_memo: HashMap::new(),
            blown: false,
        }
    }

    fn fresh(&mut self) -> Lit {
        lit(self.cnf.new_var(), false)
    }

    fn clause(&mut self, c: Vec<Lit>) {
        if self.cnf.clauses.len() > MAX_CLAUSES {
            self.blown = true;
            return;
        }
        self.cnf.clauses.push(c);
    }

    fn and(&mut self, a: Lit, b: Lit) -> Lit {
        if a == F || b == F || a == not(b) {
            return F;
        }
        if a == T || a == b {
            return b;
        }
        if b == T {
            return a;
        }
        let k = if a < b { (a, b) } else { (b, a) };
        if let Some(&z) = self.and_memo.get(&k) {
            return z;
        }
        let z = self.fresh();
        self.clause(vec![not(z), a]);
        self.clause(vec![not(z), b]);
        self.clause(vec![z, not(a), not(b)]);
        self.and_memo.insert(k, z);
        z
    }

    fn or(&mut self, a: Lit, b: Lit) -> Lit {
        not(self.and(not(a), not(b)))
    }

    fn xor(&mut self, a: Lit, b: Lit) -> Lit {
        if a == b {
            return F;
        }
        if a == not(b) {
            return T;
        }
        if a == F {
            return b;
        }
        if a == T {
            return not(b);
        }
        if b == F {
            return a;
        }
        if b == T {
            return not(a);
        }
        let k = if a < b { (a, b) } else { (b, a) };
        if let Some(&z) = self.xor_memo.get(&k) {
            return z;
        }
        let z = self.fresh();
        self.clause(vec![not(z), a, b]);
        self.clause(vec![not(z), not(a), not(b)]);
        self.clause(vec![z, not(a), b]);
        self.clause(vec![z, a, not(b)]);
        self.xor_memo.insert(k, z);
        z
    }

    fn mux(&mut self, c: Lit, a: Lit, b: Lit) -> Lit {
        if c == T {
            return a;
        }
        if c == F {
            return b;
        }
        if a == b {
            return a;
        }
        if a == T && b == F {
            return c;
        }
        if a == F && b == T {
            return not(c);
        }
        let z = self.fresh();
        self.clause(vec![not(c), not(a), z]);
        self.clause(vec![not(c), a, not(z)]);
        self.clause(vec![c, not(b), z]);
        self.clause(vec![c, b, not(z)]);
        // redundant, helps propagation
        self.clause(vec![not(a), not(b), z]);
        self.clause(vec![a, b, not(z)]);
        z
    }

    fn or_all(&mut self, v: &[Lit]) -> Lit {
        let mut acc = F;
        for &x in v {
            acc = self.or(acc, x);
        }
        acc
    }

    fn and_all(&mut self, v: &[Lit]) -> Lit {
        let mut acc = T;
        for &x in v {
            acc = self.and(acc, x);
        }
        acc
    }

    fn konst(&self, v: Val, w: usize) -> Bv {
        (0..w)
            .map(|i| {
                let b = if i >= 128 { v < 0 } else { (v >> i) & 1 == 1 };
                if b { T } else { F }
            })
            .collect()
    }

    /// Truncate or extend (sign extension when `s`).
    fn ext(&self, a: &[Lit], s: bool, w: usize) -> Bv {
        let mut r: Bv = a.iter().take(w).copied().collect();
        let fill = if s { a.last().copied().unwrap_or(F) } else { F };
        while r.len() < w {
            r.push(fill);
        }
        r
    }

    fn full_add(&mut self, a: Lit, b: Lit, c: Lit) -> (Lit, Lit) {
        let ab = self.xor(a, b);
        let s = self.xor(ab, c);
        let g = self.and(a, b);
        let p = self.and(ab, c);
        (s, self.or(g, p))
    }

    /// `a + b + cin`, `a.len()` bits and the carry out.
    fn add_c(&mut self, a: &[Lit], b: &[Lit], cin: Lit) -> (Bv, Lit) {
        let mut c = cin;
        let mut r = Vec::with_capacity(a.len());
        for i in 0..a.len() {
            let (s, co) = self.full_add(a[i], b[i], c);
            r.push(s);
            c = co;
        }
        (r, c)
    }

    fn add(&mut self, a: &[Lit], b: &[Lit]) -> Bv {
        self.add_c(a, b, F).0
    }

    fn bnot(&self, a: &[Lit]) -> Bv {
        a.iter().map(|&x| not(x)).collect()
    }

    fn sub(&mut self, a: &[Lit], b: &[Lit]) -> Bv {
        let nb = self.bnot(b);
        self.add_c(a, &nb, T).0
    }

    fn neg(&mut self, a: &[Lit]) -> Bv {
        let z = vec![F; a.len()];
        self.sub(&z, a)
    }

    fn mul(&mut self, a: &[Lit], b: &[Lit]) -> Bv {
        let n = a.len();
        let mut acc = vec![F; n];
        for (i, &bi) in b.iter().enumerate().take(n) {
            if bi == F {
                continue;
            }
            let mut part = vec![F; n];
            for j in 0..n - i {
                part[i + j] = self.and(a[j], bi);
            }
            acc = self.add(&acc, &part);
        }
        acc
    }

    /// Unsigned `a < b` (equal widths).
    fn ult(&mut self, a: &[Lit], b: &[Lit]) -> Lit {
        let nb = self.bnot(b);
        let (_, c) = self.add_c(a, &nb, T);
        not(c)
    }

    fn slt(&mut self, a: &[Lit], b: &[Lit]) -> Lit {
        let n = a.len();
        let mut a2 = a.to_vec();
        let mut b2 = b.to_vec();
        a2[n - 1] = not(a2[n - 1]);
        b2[n - 1] = not(b2[n - 1]);
        self.ult(&a2, &b2)
    }

    fn eqv(&mut self, a: &[Lit], b: &[Lit]) -> Lit {
        let mut acc = T;
        for i in 0..a.len() {
            let x = self.xor(a[i], b[i]);
            acc = self.and(acc, not(x));
        }
        acc
    }

    fn mux_v(&mut self, c: Lit, a: &[Lit], b: &[Lit]) -> Bv {
        (0..a.len()).map(|i| self.mux(c, a[i], b[i])).collect()
    }

    /// Unsigned division and remainder (`n` bits each).
    fn udivrem(&mut self, a: &[Lit], b: &[Lit]) -> (Bv, Bv) {
        let n = a.len();
        let mut rem: Bv = vec![F; n + 1];
        let mut bx = b.to_vec();
        bx.push(F);
        let mut q = vec![F; n];
        for i in (0..n).rev() {
            let mut sh = vec![a[i]];
            sh.extend_from_slice(&rem[..n]);
            let nb = self.bnot(&bx);
            let (diff, ge) = self.add_c(&sh, &nb, T);
            q[i] = ge;
            rem = self.mux_v(ge, &diff, &sh);
        }
        rem.truncate(n);
        (q, rem)
    }

    /// Logical shift of `a` by the amount `amt` (unsigned bits; `neg` forces an overshoot).
    /// `left`: toward the most significant bit. `fill`: the bit shifted in.
    fn shift(&mut self, a: &[Lit], amt: &[Lit], neg: Lit, left: bool, fill: Lit) -> Bv {
        let len = a.len();
        let mut cur = a.to_vec();
        let mut over = neg;
        for (j, &bit) in amt.iter().enumerate() {
            let step = 1usize.checked_shl(j as u32).unwrap_or(usize::MAX);
            if step >= len {
                over = self.or(over, bit);
                continue;
            }
            let mut shifted = vec![fill; len];
            for i in 0..len {
                if left {
                    if i >= step {
                        shifted[i] = cur[i - step];
                    }
                } else if i + step < len {
                    shifted[i] = cur[i + step];
                }
            }
            cur = self.mux_v(bit, &shifted, &cur);
        }
        let fillv = vec![fill; len];
        self.mux_v(over, &fillv, &cur)
    }

    fn popcount(&mut self, bits: &[Lit]) -> Bv {
        // adder tree
        let mut level: Vec<Bv> = bits.iter().map(|&b| vec![b]).collect();
        if level.is_empty() {
            return vec![F];
        }
        while level.len() > 1 {
            let mut next = Vec::new();
            let mut it = level.chunks(2);
            for pair in &mut it {
                if pair.len() == 1 {
                    next.push(pair[0].clone());
                } else {
                    let w = pair[0].len().max(pair[1].len()) + 1;
                    let a = self.ext(&pair[0], false, w);
                    let b = self.ext(&pair[1], false, w);
                    next.push(self.add(&a, &b));
                }
            }
            level = next;
        }
        level.pop().unwrap_or_default()
    }

    // ----- expressions ------------------------------------------------------------------------

    fn node(&mut self, n: &Node, vars: &[(Bv, bool)]) -> Bv {
        let w = n.w as usize;
        match &n.k {
            K::Const(v) => self.konst(*v, w),
            K::WConst(l) => (0..w)
                .map(|i| {
                    let b = l.get(i / 64).is_some_and(|x| (x >> (i % 64)) & 1 == 1);
                    if b { T } else { F }
                })
                .collect(),
            K::Var(i) => {
                let (b, s) = &vars[*i as usize];
                self.ext(b, *s, w)
            }
            K::Arg(_) | K::Elem(..) | K::Elem2(..) | K::Loop(_) | K::Red(..) => vec![F; w],
            K::Un(op, a) => {
                let ab = self.node(a, vars);
                match op {
                    Un::Neg => {
                        let e = self.ext(&ab, a.s, w);
                        self.neg(&e)
                    }
                    Un::BNot => {
                        let e = self.ext(&ab, a.s, w);
                        self.bnot(&e)
                    }
                    Un::LNot => {
                        let z = self.or_all(&ab);
                        self.pad(not(z), w)
                    }
                    Un::RAnd => {
                        let r = self.and_all(&ab);
                        self.pad(r, w)
                    }
                    Un::ROr => {
                        let r = self.or_all(&ab);
                        self.pad(r, w)
                    }
                    Un::RNand => {
                        let r = self.and_all(&ab);
                        self.pad(not(r), w)
                    }
                    Un::RNor => {
                        let r = self.or_all(&ab);
                        self.pad(not(r), w)
                    }
                    Un::RXor | Un::RXnor => {
                        let mut acc = F;
                        for &x in &ab {
                            acc = self.xor(acc, x);
                        }
                        let r = if *op == Un::RXor { acc } else { not(acc) };
                        self.pad(r, w)
                    }
                }
            }
            K::Bin(op, a, b) => self.bin(*op, a, b, n, vars),
            K::Cond(c, a, b) => {
                let cb = self.node(c, vars);
                let cl = self.or_all(&cb);
                let ab = self.node(a, vars);
                let bb = self.node(b, vars);
                let ae = self.ext(&ab, a.s, w);
                let be = self.ext(&bb, b.s, w);
                self.mux_v(cl, &ae, &be)
            }
            K::Cast(a) => {
                let ab = self.node(a, vars);
                self.ext(&ab, a.s, w)
            }
            K::Sel(a, lo) => {
                let ab = self.node(a, vars);
                let lb = self.node(lo, vars);
                let neg = if lo.s { *lb.last().unwrap_or(&F) } else { F };
                let amt: Bv = if lo.s && !lb.is_empty() {
                    lb[..lb.len() - 1].to_vec()
                } else {
                    lb
                };
                let sh = self.shift(&ab, &amt, neg, false, F);
                self.ext(&sh, false, w)
            }
            K::Cat(v) => {
                let mut bits: Bv = Vec::new();
                for x in v.iter().rev() {
                    let xb = self.node(x, vars);
                    bits.extend(xb);
                }
                self.ext(&bits, false, w)
            }
            K::Rep(c, a) => {
                let ab = self.node(a, vars);
                let mut bits: Bv = Vec::new();
                for _ in 0..*c {
                    bits.extend_from_slice(&ab);
                }
                self.ext(&bits, false, w)
            }
            K::Inside(a, items) => {
                let mut hit = F;
                for it in items {
                    let h = match it {
                        Item::Val(v) => {
                            let (lt, eq) = self.cmp(a, v, vars);
                            let _ = lt;
                            eq
                        }
                        Item::Range(l, h) => {
                            let (xl, _) = self.cmp(a, l, vars); // x < l
                            let (hx, _) = self.cmp(h, a, vars); // h < x
                            let o = self.or(xl, hx);
                            not(o)
                        }
                        Item::Arr(_) => F,
                    };
                    hit = self.or(hit, h);
                }
                self.pad(hit, w)
            }
            K::Fun(f, a) => {
                let ab = self.node(a, vars);
                match f {
                    Fun::CountOnes => {
                        let c = self.popcount(&ab);
                        self.ext(&c, false, w)
                    }
                    Fun::OneHot | Fun::OneHot0 => {
                        let mut seen = F;
                        let mut viol = F;
                        for &x in &ab {
                            let both = self.and(seen, x);
                            viol = self.or(viol, both);
                            seen = self.or(seen, x);
                        }
                        let r = if *f == Fun::OneHot0 {
                            not(viol)
                        } else {
                            self.and(not(viol), seen)
                        };
                        self.pad(r, w)
                    }
                    Fun::Clog2 => {
                        // ub <= 1 -> 0, else the bit length of ub - 1
                        let one = self.konst(1, ab.len());
                        let m = self.sub(&ab, &one);
                        let le1 = {
                            let hi = self.or_all(&ab[1.min(ab.len())..]);
                            not(hi)
                        };
                        let rw = 8usize.max(w);
                        let mut acc = vec![F; rw];
                        for (i, &bit) in m.iter().enumerate() {
                            let c = self.konst((i + 1) as Val, rw);
                            acc = self.mux_v(bit, &c, &acc);
                        }
                        let z = vec![F; rw];
                        let r = self.mux_v(le1, &z, &acc);
                        self.ext(&r, false, w)
                    }
                }
            }
        }
    }

    fn pad(&self, b: Lit, w: usize) -> Bv {
        let mut r = vec![F; w];
        if w > 0 {
            r[0] = b;
        }
        r
    }

    /// `(a < b, a == b)` on the mathematical values.
    fn cmp(&mut self, a: &Node, b: &Node, vars: &[(Bv, bool)]) -> (Lit, Lit) {
        let w = a.w.max(b.w) as usize + 1;
        let ab = self.node(a, vars);
        let bb = self.node(b, vars);
        let ae = self.ext(&ab, a.s, w);
        let be = self.ext(&bb, b.s, w);
        let lt = self.slt(&ae, &be);
        let eq = self.eqv(&ae, &be);
        (lt, eq)
    }

    fn nonzero(&mut self, a: &Node, vars: &[(Bv, bool)]) -> Lit {
        let b = self.node(a, vars);
        self.or_all(&b)
    }

    fn bin(&mut self, op: Bin, a: &Node, b: &Node, n: &Node, vars: &[(Bv, bool)]) -> Bv {
        let w = n.w as usize;
        match op {
            Bin::Eq | Bin::Ne | Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge => {
                let r = match op {
                    Bin::Eq => self.cmp(a, b, vars).1,
                    Bin::Ne => not(self.cmp(a, b, vars).1),
                    Bin::Lt => self.cmp(a, b, vars).0,
                    Bin::Ge => not(self.cmp(a, b, vars).0),
                    Bin::Gt => self.cmp(b, a, vars).0,
                    _ => not(self.cmp(b, a, vars).0),
                };
                self.pad(r, w)
            }
            Bin::LAnd | Bin::LOr | Bin::Impl | Bin::Equiv => {
                let x = self.nonzero(a, vars);
                let y = self.nonzero(b, vars);
                let r = match op {
                    Bin::LAnd => self.and(x, y),
                    Bin::LOr => self.or(x, y),
                    Bin::Impl => self.or(not(x), y),
                    _ => not(self.xor(x, y)),
                };
                self.pad(r, w)
            }
            Bin::Add | Bin::Sub | Bin::Mul | Bin::And | Bin::Or | Bin::Xor | Bin::Xnor => {
                let ab = self.node(a, vars);
                let bb = self.node(b, vars);
                let ae = self.ext(&ab, a.s, w);
                let be = self.ext(&bb, b.s, w);
                match op {
                    Bin::Add => self.add(&ae, &be),
                    Bin::Sub => self.sub(&ae, &be),
                    Bin::Mul => self.mul(&ae, &be),
                    Bin::And => (0..w).map(|i| self.and(ae[i], be[i])).collect(),
                    Bin::Or => (0..w).map(|i| self.or(ae[i], be[i])).collect(),
                    Bin::Xor => (0..w).map(|i| self.xor(ae[i], be[i])).collect(),
                    _ => (0..w).map(|i| not(self.xor(ae[i], be[i]))).collect(),
                }
            }
            Bin::Div | Bin::Mod => {
                let ww = a.w.max(b.w) as usize + 1;
                let ab = self.node(a, vars);
                let bb = self.node(b, vars);
                let ae = self.ext(&ab, a.s, ww);
                let be = self.ext(&bb, b.s, ww);
                let (sa, sb) = (ae[ww - 1], be[ww - 1]);
                let na = self.neg(&ae);
                let nb = self.neg(&be);
                let aa = self.mux_v(sa, &na, &ae);
                let ba = self.mux_v(sb, &nb, &be);
                let (q, r) = self.udivrem(&aa, &ba);
                let res = if op == Bin::Div {
                    let nq = self.neg(&q);
                    let sq = self.xor(sa, sb);
                    self.mux_v(sq, &nq, &q)
                } else {
                    let nr = self.neg(&r);
                    self.mux_v(sa, &nr, &r)
                };
                let zero = {
                    let nz = self.or_all(&be);
                    not(nz)
                };
                let z = vec![F; ww];
                let res = self.mux_v(zero, &z, &res);
                self.ext(&res, true, w)
            }
            Bin::Shl | Bin::Shr | Bin::AShr => {
                let ab = self.node(a, vars);
                let bb = self.node(b, vars);
                let neg = if b.s { *bb.last().unwrap_or(&F) } else { F };
                let amt: Bv = if b.s && !bb.is_empty() {
                    bb[..bb.len() - 1].to_vec()
                } else {
                    bb
                };
                match op {
                    Bin::Shl => {
                        let x = self.ext(&ab, a.s, w);
                        self.shift(&x, &amt, neg, true, F)
                    }
                    _ => {
                        let l = (a.w as usize).max(w);
                        let signed = op == Bin::AShr && a.s;
                        let x = self.ext(&ab, signed, l);
                        let fill = if signed { x[l - 1] } else { F };
                        let r = self.shift(&x, &amt, neg, false, fill);
                        self.ext(&r, false, w)
                    }
                }
            }
            Bin::Pow => {
                let ab = self.node(a, vars);
                let bb = self.node(b, vars);
                let base = self.ext(&ab, a.s, w);
                let neg = if b.s { *bb.last().unwrap_or(&F) } else { F };
                let mag: Bv = if b.s && !bb.is_empty() {
                    bb[..bb.len() - 1].to_vec()
                } else {
                    bb.clone()
                };
                let big = {
                    let hi: Bv = mag.iter().skip(8).copied().collect();
                    self.or_all(&hi)
                };
                let mut eb: Vec<Lit> = (0..9)
                    .map(|i| {
                        let bit = mag.get(i).copied().unwrap_or(F);
                        if i < 8 { self.and(bit, not(big)) } else { big }
                    })
                    .collect();
                if b.s {
                    // a negative exponent is handled separately below
                    eb.iter_mut().for_each(|_| {});
                }
                let mut r = self.konst(1, w);
                let mut p = base.clone();
                for &e in &eb {
                    let rp = self.mul(&r, &p);
                    r = self.mux_v(e, &rp, &r);
                    p = self.mul(&p, &p);
                }
                // negative exponent: 1 -> 1, -1 -> +-1 by parity, else 0
                let aw = a.w as usize + 1;
                let ax = self.ext(&ab, a.s, aw);
                let one = self.konst(1, aw);
                let m1 = self.konst(-1, aw);
                let is1 = self.eqv(&ax, &one);
                let ism1 = self.eqv(&ax, &m1);
                let par = bb.first().copied().unwrap_or(F);
                let oneb = self.konst(1, w);
                let m1b = self.konst(-1, w);
                let zero = vec![F; w];
                let negm1 = self.mux_v(par, &m1b, &oneb);
                let t1 = self.mux_v(ism1, &negm1, &zero);
                let nres = self.mux_v(is1, &oneb, &t1);
                self.mux_v(neg, &nres, &r)
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Uniform sampling.
// ---------------------------------------------------------------------------------------------

struct Rand<'a>(&'a mut dyn Rng64);
impl Rand<'_> {
    fn bit(&mut self) -> bool {
        self.0.next64() & 1 == 1
    }
    fn below(&mut self, n: usize) -> usize {
        below(self.0, n as u128) as usize
    }
}

struct Models {
    models: Vec<Vec<bool>>,
    /// All solutions (projected) were found: the cell holds exactly `models.len()`.
    exhausted: bool,
    unknown: bool,
}

/// Up to `limit` distinct projections of solutions of `cnf`.
fn enumerate(cnf: &Cnf, proj: &[u32], limit: usize, seed: u64, rem: &mut u64) -> Models {
    let mut s = Sat::new(cnf, seed);
    let mut models = Vec::new();
    loop {
        let before = s.conflicts_total;
        let r = s.solve((*rem).clamp(1, CELL_CONFLICTS));
        *rem = rem.saturating_sub(s.conflicts_total - before);
        match r {
            Res::Unsat => {
                return Models {
                    models,
                    exhausted: true,
                    unknown: false,
                };
            }
            Res::Unknown => {
                return Models {
                    models,
                    exhausted: false,
                    unknown: true,
                };
            }
            Res::Sat => {
                let full: Vec<bool> = (0..cnf.nvars).map(|v| s.value(v)).collect();
                let block: Vec<Lit> = proj.iter().map(|&v| lit(v, full[v as usize])).collect();
                models.push(full);
                if models.len() >= limit {
                    return Models {
                        models,
                        exhausted: false,
                        unknown: false,
                    };
                }
                if proj.is_empty() || !s.add_clause(&block) {
                    return Models {
                        models,
                        exhausted: true,
                        unknown: false,
                    };
                }
            }
        }
    }
}

fn add_xors(cnf: &mut Cnf, proj: &[u32], m: usize, rng: &mut Rand<'_>) {
    let n = proj.len();
    // sparse hashes for wide projections: each variable joins with probability ~ k/n
    let thr = if n <= 32 { n } else { 32 };
    for _ in 0..m {
        let mut acc: Option<Lit> = None;
        for &v in proj {
            if rng.below(2 * n) < thr {
                // include v
                let x = lit(v, false);
                acc = Some(match acc {
                    None => x,
                    Some(p) => {
                        let t = lit(cnf.new_var(), false);
                        cnf.clauses.push(vec![t ^ 1, p, x]);
                        cnf.clauses.push(vec![t ^ 1, p ^ 1, x ^ 1]);
                        cnf.clauses.push(vec![t, p ^ 1, x]);
                        cnf.clauses.push(vec![t, p, x ^ 1]);
                        t
                    }
                });
            }
        }
        let parity = rng.bit();
        match acc {
            Some(p) => cnf.clauses.push(vec![if parity { p } else { p ^ 1 }]),
            None => {
                if parity {
                    cnf.clauses.push(vec![]);
                }
            }
        }
    }
}

/// A (near-)uniformly random projection of a solution of `cnf`: the full model, or `None`
/// when the CNF is unsatisfiable (or the solver gave up with no model at all).
///
/// Small solution spaces (at most [`PIVOT`] projections) are enumerated and sampled exactly;
/// larger ones are cut by random XOR constraints until a cell of 1..=PIVOT solutions remains
/// (the UniGen scheme: near-uniform, with the usual hashing guarantees only approximately
/// kept because the hashes are sparse for wide projections).
fn sample(cnf: &Cnf, proj: &[u32], rng: &mut Rand<'_>) -> Option<Vec<bool>> {
    let mut rem = SAMPLE_CONFLICTS;
    // bits the clauses force carry no choice: leave them out of the projection
    let fixed = Sat::new(cnf, 1).root_fixed();
    let proj: Vec<u32> = proj
        .iter()
        .copied()
        .filter(|&v| !fixed[v as usize])
        .collect();
    let proj = &proj[..];
    let seed = rng.0.next64();
    if proj.len() > MAX_HASH_BITS {
        // too many free bits to hash: one solve from random phases (every unconstrained bit is
        // then uniform; coupled bits are only approximately so)
        let one = enumerate(cnf, proj, 1, seed, &mut rem);
        return one.models.into_iter().next();
    }
    let first = enumerate(cnf, proj, PIVOT + 1, seed, &mut rem);
    if first.models.is_empty() {
        return None;
    }
    if first.exhausted || first.unknown {
        let i = rng.below(first.models.len());
        return Some(first.models[i].clone());
    }
    let n = proj.len();
    let (mut lo, mut hi) = (0usize, usize::MAX);
    let mut m = 2.min(n);
    for _ in 0..12 {
        if rem == 0 {
            break;
        }
        let mut c = cnf.clone();
        add_xors(&mut c, proj, m, rng);
        let seed = rng.0.next64();
        let r = enumerate(&c, proj, PIVOT + 1, seed, &mut rem);
        if r.unknown {
            break;
        }
        if r.exhausted && !r.models.is_empty() {
            let i = rng.below(r.models.len());
            return Some(r.models[i].clone());
        }
        if r.exhausted {
            // empty cell: too many constraints
            hi = m;
        } else {
            lo = m;
        }
        let next = if hi == usize::MAX {
            (m * 2).min(n)
        } else {
            (lo + hi) / 2
        };
        if next == m || next <= lo && hi != usize::MAX {
            break;
        }
        m = next.max(1);
    }
    let i = rng.below(first.models.len());
    Some(first.models[i].clone())
}

// ---------------------------------------------------------------------------------------------
// The problem.
// ---------------------------------------------------------------------------------------------

/// Solve the hard constraints `hard` exactly. Returns the value of every variable (the current
/// value for state variables), `None` when the constraints have no solution or the solver
/// gave up.
pub(super) fn solve_exact(
    vars: &[VarInfo],
    hard: &[&Node],
    dists: &[DistInfo],
    level: &[i32],
    used: &HashMap<u32, Vec<u64>>,
    rng: &mut dyn Rng64,
) -> Option<Vec<Val>> {
    solve_exact_w(vars, hard, dists, level, used, rng, &mut Vec::new())
}

/// [`solve_exact`] that also returns, in `wide`, the limbs of every variable wider than
/// [`MAXW`] that the constraints mention (those are bit-blasted like any other variable).
pub(super) fn solve_exact_w(
    vars: &[VarInfo],
    hard: &[&Node],
    dists: &[DistInfo],
    level: &[i32],
    used: &HashMap<u32, Vec<u64>>,
    rng: &mut dyn Rng64,
    wide: &mut Vec<(usize, Vec<u64>)>,
) -> Option<Vec<Val>> {
    let t0 = std::time::Instant::now();
    let trace = std::env::var_os("CARC_SAT_TRACE").is_some();
    let mut b = B::new();
    let mut bv: Vec<(Bv, bool)> = Vec::with_capacity(vars.len());
    let mut sat_vars: Vec<Vec<u32>> = vec![Vec::new(); vars.len()];
    // a wide variable no constraint mentions keeps its value (the caller draws its bits)
    let mut mentioned: Vec<u32> = Vec::new();
    if vars.iter().any(|v| v.wide) {
        for n in hard {
            collect_vars(n, &mut mentioned);
        }
        mentioned.sort_unstable();
        mentioned.dedup();
    }
    let solved_wide = |i: usize, v: &VarInfo| v.wide && v.active && mentioned.contains(&(i as u32));
    for (i, v) in vars.iter().enumerate() {
        let w = v.w.max(1) as usize;
        if !v.active || (v.wide && !solved_wide(i, v)) {
            if v.wide {
                let bits: Bv = (0..w)
                    .map(|k| {
                        if v.curw.get(k / 64).is_some_and(|x| (x >> (k % 64)) & 1 == 1) {
                            T
                        } else {
                            F
                        }
                    })
                    .collect();
                bv.push((bits, v.s));
            } else {
                bv.push((b.konst(v.cur, w), v.s));
            }
        } else {
            let bits: Bv = (0..w).map(|_| b.fresh()).collect();
            sat_vars[i] = bits.iter().map(|&l| l >> 1).collect();
            bv.push((bits, v.s));
        }
    }
    for (i, v) in vars.iter().enumerate() {
        if !v.active || (v.wide && !solved_wide(i, v)) {
            continue;
        }
        let bits = bv[i].0.clone();
        if v.size {
            // the domain of a size variable stops at SIZE_CAP
            let cap = b.konst(SIZE_CAP as Val, bits.len() + 1);
            let x = b.ext(&bits, false, bits.len() + 1);
            let gt = b.ult(&cap, &x);
            b.clause(vec![not(gt)]);
        }
        if v.randc
            && let Some(u) = used.get(&(i as u32))
        {
            for &x in u.iter().take(4096) {
                let c = b.konst(wrap(i128::from(x), v.w, v.s), bits.len());
                let eq = b.eqv(&bits, &c);
                b.clause(vec![not(eq)]);
            }
        }
    }
    for n in hard {
        let bits = b.node(n, &bv);
        let nz = b.or_all(&bits);
        b.clause(vec![nz]);
        if b.blown {
            return None;
        }
    }
    if trace {
        eprintln!(
            "blast: {} vars {} clauses {:?}",
            b.cnf.nvars,
            b.cnf.clauses.len(),
            t0.elapsed()
        );
    }
    let mut rand = Rand(rng);
    // dist: pick an item by weight (among those that keep the system satisfiable)
    for di in dists {
        if !vars.get(di.var).is_some_and(|v| v.active && !v.wide)
            || (di.items.is_empty() && di.dyn_items.is_empty())
        {
            continue;
        }
        let v = &vars[di.var];
        // `(membership item, total weight)`: a constant item weighs `per value * values`; an item
        // that holds a random expression (`x dist { y :/ 90 }`) weighs its own weight
        let mut items: Vec<(Item, f64)> = di
            .items
            .iter()
            .map(|&(lo, hi, pw)| {
                (
                    Item::Range(Node::konst(v.w, v.s, lo), Node::konst(v.w, v.s, hi)),
                    pw * ((hi - lo) as f64 + 1.0),
                )
            })
            .chain(di.dyn_items.iter().cloned())
            .collect();
        let x = Node::new(v.w, v.s, K::Var(di.var as u32));
        while !items.is_empty() {
            let total: f64 = items.iter().map(|i| i.1).sum();
            if total <= 0.0 {
                break;
            }
            let r = (rand.0.next64() >> 11) as f64 / (1u64 << 53) as f64 * total;
            let mut acc = 0.0;
            let mut pick = items.len() - 1;
            for (k, it) in items.iter().enumerate() {
                acc += it.1;
                if r < acc {
                    pick = k;
                    break;
                }
            }
            let member = Node::new(
                1,
                false,
                K::Inside(Box::new(x.clone()), vec![items[pick].0.clone()]),
            );
            let cons = match &di.guard {
                Some(g) => Node::bin(Bin::Impl, 1, false, g.clone(), member),
                None => member,
            };
            let bits = b.node(&cons, &bv);
            let nz = b.or_all(&bits);
            let mut probe = b.cnf.clone();
            probe.clauses.push(vec![nz]);
            let ok = Sat::new(&probe, 1).solve(CONFLICTS) == Res::Sat;
            if ok {
                b.cnf = probe;
                break;
            }
            items.remove(pick);
        }
    }
    // the groups of variables in `solve before` order
    let mut groups: Vec<(i32, Vec<usize>)> = Vec::new();
    for (i, sv) in sat_vars.iter().enumerate() {
        if sv.is_empty() {
            continue;
        }
        let l = level.get(i).copied().unwrap_or(0);
        match groups.iter_mut().find(|g| g.0 == l) {
            Some(g) => g.1.push(i),
            None => groups.push((l, vec![i])),
        }
    }
    groups.sort_by_key(|g| g.0);
    let mut model: Option<Vec<bool>> = None;
    let ng = groups.len();
    if ng == 0 {
        let mut s = Sat::new(&b.cnf, 1);
        if s.solve(CONFLICTS) != Res::Sat {
            return None;
        }
        model = Some((0..b.cnf.nvars).map(|v| s.value(v)).collect());
    }
    for (gi, (_, members)) in groups.iter().enumerate() {
        let proj: Vec<u32> = members
            .iter()
            .flat_map(|&i| sat_vars[i].iter().copied())
            .collect();
        let m = sample(&b.cnf, &proj, &mut rand)?;
        if gi + 1 < ng {
            for &v in &proj {
                b.cnf.clauses.push(vec![lit(v, !m[v as usize])]);
            }
        }
        model = Some(m);
    }
    if trace {
        eprintln!("sampled {:?}", t0.elapsed());
    }
    let m = model?;
    wide.clear();
    let mut out = Vec::with_capacity(vars.len());
    for (i, v) in vars.iter().enumerate() {
        if sat_vars[i].is_empty() {
            out.push(v.cur);
            continue;
        }
        if v.wide {
            let mut limbs = vec![0u64; sat_vars[i].len().div_ceil(64)];
            for (k, &sv) in sat_vars[i].iter().enumerate() {
                if m[sv as usize] {
                    limbs[k / 64] |= 1u64 << (k % 64);
                }
            }
            wide.push((i, limbs));
            out.push(0);
            continue;
        }
        let mut u: u128 = 0;
        for (k, &sv) in sat_vars[i].iter().enumerate() {
            if m[sv as usize] {
                u |= 1u128 << k;
            }
        }
        out.push(wrap(u as i128, v.w, v.s));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Evaluate the blasted circuit of `n` for a fixed assignment and compare with [`eval`].
    fn check(n: &Node, vals: &[Val], widths: &[(u32, bool)]) {
        let mut b = B::new();
        let bv: Vec<(Bv, bool)> = widths
            .iter()
            .zip(vals)
            .map(|(&(w, s), &v)| (b.konst(v, w as usize), s))
            .collect();
        let bits = b.node(n, &bv);
        // all inputs are constants: the circuit folds to constants, or the CNF fixes the rest
        let mut sat = Sat::new(&b.cnf, 3);
        assert_eq!(sat.solve(1_000_000), Res::Sat, "{n:?}");
        let mut u: u128 = 0;
        for (k, &l) in bits.iter().enumerate() {
            let v = sat.value(l >> 1) != (l & 1 == 1);
            if v {
                u |= 1u128 << k;
            }
        }
        let got = wrap(u as i128, n.w, n.s);
        let want = eval(n, vals);
        assert_eq!(got, want, "{n:?} vals {vals:?}");
    }

    fn var(i: u32, w: u32, s: bool) -> Node {
        Node::new(w, s, K::Var(i))
    }

    #[test]
    fn blast_matches_eval_on_random_expressions() {
        let mut seed = 0x1234_5678_9abc_def1u64;
        let mut r = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let widths = [(8u32, false), (9, true), (16, false), (5, true)];
        let ops = [
            Bin::Add,
            Bin::Sub,
            Bin::Mul,
            Bin::Div,
            Bin::Mod,
            Bin::And,
            Bin::Or,
            Bin::Xor,
            Bin::Xnor,
            Bin::Eq,
            Bin::Ne,
            Bin::Lt,
            Bin::Le,
            Bin::Gt,
            Bin::Ge,
            Bin::LAnd,
            Bin::LOr,
            Bin::Impl,
            Bin::Equiv,
            Bin::Shl,
            Bin::Shr,
            Bin::AShr,
            Bin::Pow,
        ];
        for round in 0..400 {
            let op = ops[round % ops.len()];
            let ia = (r() % 4) as usize;
            let ib = (r() % 4) as usize;
            let (aw, as_) = widths[ia];
            let (bw, bs) = widths[ib];
            let w = if op.is_bool() {
                1
            } else {
                [8, 12, 16, 20][(r() % 4) as usize]
            };
            let s = !op.is_bool() && r() & 1 == 1;
            let n = Node::bin(op, w, s, var(ia as u32, aw, as_), var(ib as u32, bw, bs));
            let mut vals: Vec<Val> = widths
                .iter()
                .map(|&(w, s)| wrap(r() as i128 | ((r() as i128) << 64), w, s))
                .collect();
            // keep exponents and shift amounts small half of the time
            if r() & 1 == 1 {
                vals[ib] = wrap(i128::from(r() % 12), bw, bs);
            }
            // the same variable can be both operands: the assignment is per variable
            check(&n, &vals, &widths);
        }
    }

    #[test]
    fn blast_matches_eval_unary_select_concat() {
        let widths = [(8u32, false), (9, true), (16, false), (5, true)];
        let mut seed = 99u64;
        let mut r = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..60 {
            let vals: Vec<Val> = widths
                .iter()
                .map(|&(w, s)| wrap(r() as i128, w, s))
                .collect();
            let a = var(0, 8, false);
            let c = var(1, 9, true);
            let d = var(2, 16, false);
            let e = var(3, 5, true);
            let nodes = vec![
                Node::new(8, false, K::Un(Un::Neg, Box::new(c.clone()))),
                Node::new(12, true, K::Un(Un::BNot, Box::new(e.clone()))),
                Node::new(1, false, K::Un(Un::RXor, Box::new(d.clone()))),
                Node::new(1, false, K::Un(Un::RAnd, Box::new(a.clone()))),
                Node::new(1, false, K::Un(Un::RNor, Box::new(a.clone()))),
                Node::new(8, false, K::Fun(Fun::CountOnes, Box::new(d.clone()))),
                Node::new(1, false, K::Fun(Fun::OneHot, Box::new(a.clone()))),
                Node::new(1, false, K::Fun(Fun::OneHot0, Box::new(a.clone()))),
                Node::new(8, false, K::Fun(Fun::Clog2, Box::new(d.clone()))),
                Node::new(6, false, K::Sel(Box::new(d.clone()), Box::new(a.clone()))),
                Node::new(6, true, K::Sel(Box::new(d.clone()), Box::new(e.clone()))),
                Node::new(20, false, K::Cat(vec![a.clone(), c.clone(), e.clone()])),
                Node::new(30, true, K::Rep(3, Box::new(c.clone()))),
                Node::new(12, true, K::Cast(Box::new(e.clone()))),
                Node::new(
                    12,
                    true,
                    K::Cond(
                        Box::new(Node::new(1, false, K::Un(Un::ROr, Box::new(a.clone())))),
                        Box::new(c.clone()),
                        Box::new(e.clone()),
                    ),
                ),
                Node::new(
                    1,
                    false,
                    K::Inside(
                        Box::new(c.clone()),
                        vec![
                            Item::Val(Node::konst(8, false, 5)),
                            Item::Range(Node::konst(8, true, -3), Node::konst(8, true, 40)),
                        ],
                    ),
                ),
            ];
            for n in &nodes {
                check(n, &vals, &widths);
            }
        }
    }

    #[test]
    fn exact_where_the_search_gave_up() {
        // e[63:32] == c1 && e[15:0] == c2 over a 64-bit variable, and a hash-like constraint
        let vi = |w: u32| VarInfo {
            w,
            s: false,
            active: true,
            randc: false,
            cur: 0,
            curw: Vec::new(),
            wide: false,
            size: false,
        };
        let vars = vec![vi(64), vi(32)];
        let e = var(0, 64, false);
        let sel = |lo: Val, w: u32| {
            Node::new(
                w,
                false,
                K::Sel(Box::new(e.clone()), Box::new(Node::konst(7, false, lo))),
            )
        };
        let c1 = Node::bin(
            Bin::Eq,
            1,
            false,
            sel(32, 32),
            Node::konst(32, false, 0xdead_beef),
        );
        let c2 = Node::bin(
            Bin::Eq,
            1,
            false,
            sel(0, 16),
            Node::konst(16, false, 0x1234),
        );
        // (x * 7 + 3) % 13 == 5 && x != 0, x 32-bit
        let x = var(1, 32, false);
        let h = Node::bin(
            Bin::Mod,
            32,
            false,
            Node::bin(
                Bin::Add,
                32,
                false,
                Node::bin(Bin::Mul, 32, false, x.clone(), Node::konst(32, false, 7)),
                Node::konst(32, false, 3),
            ),
            Node::konst(32, false, 13),
        );
        let c3 = Node::bin(Bin::Eq, 1, false, h, Node::konst(32, false, 5));
        let c4 = Node::bin(Bin::Ne, 1, false, x, Node::konst(32, false, 0));
        let hard = [&c1, &c2, &c3, &c4];
        let mut rng = Fixed(77);
        for _ in 0..6 {
            let sol = solve_exact(&vars, &hard, &[], &[0, 0], &HashMap::new(), &mut rng)
                .expect("satisfiable");
            for n in hard {
                assert_ne!(eval(n, &sol), 0);
            }
        }
        // unsatisfiable: x*2 == 1 mod 2^32
        let c5 = Node::bin(
            Bin::Eq,
            1,
            false,
            Node::bin(
                Bin::Mul,
                32,
                false,
                var(1, 32, false),
                Node::konst(32, false, 2),
            ),
            Node::konst(32, false, 1),
        );
        assert!(solve_exact(&vars, &[&c5], &[], &[0, 0], &HashMap::new(), &mut rng).is_none());
    }

    #[test]
    fn uniform_over_legal_combinations_and_solve_before() {
        // s -> d == 0 (d 4 bits): 17 legal combinations, s==1 has probability 1/17 unordered
        let vi = |w: u32| VarInfo {
            w,
            s: false,
            active: true,
            randc: false,
            cur: 0,
            curw: Vec::new(),
            wide: false,
            size: false,
        };
        let vars = vec![vi(1), vi(4)];
        let imp = Node::bin(
            Bin::Impl,
            1,
            false,
            var(0, 1, false),
            Node::bin(
                Bin::Eq,
                1,
                false,
                var(1, 4, false),
                Node::konst(4, false, 0),
            ),
        );
        let mut rng = Fixed(5);
        let mut ones = 0;
        let n = 3400;
        for _ in 0..n {
            let s = solve_exact(&vars, &[&imp], &[], &[0, 0], &HashMap::new(), &mut rng).unwrap();
            ones += s[0];
        }
        let p = ones as f64 / n as f64;
        assert!((p - 1.0 / 17.0).abs() < 0.03, "unordered p(s)={p}");
        let mut ones = 0;
        for _ in 0..n {
            let s = solve_exact(&vars, &[&imp], &[], &[0, 1], &HashMap::new(), &mut rng).unwrap();
            ones += s[0];
        }
        let p = ones as f64 / n as f64;
        assert!((p - 0.5).abs() < 0.05, "ordered p(s)={p}");
    }
}
