// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Randomised differential testing: random straight-line and branching bodies (widths 1..=200,
//! signed/unsigned, two-/four-state, X/Z constants, locals with partial writes, diamonds,
//! switches, bounded loops) are run through `carc-interp` before and after optimisation under
//! both `x_initial` policies and several random input vectors. Any mismatch prints the structure
//! seed and input seed that reproduce it.
//!
//! Generated code obeys the CIR rule the optimiser relies on: a value is used only where its
//! definition dominates the use *in the same dynamic iteration* (values defined in a branch arm
//! or loop body are dropped from the usable pool when the region ends).
//!
//! `CARC_OPT_FUZZ_N` sets the number of structures (default 300); `--ignored` runs 20000.
mod common;
use carc_ir::*;
use common::*;

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
        for _ in 0..4 {
            r.next();
        }
        r
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn range(&mut self, lo: u32, hi: u32) -> u32 {
        lo + self.below(u64::from(hi - lo + 1)) as u32
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

fn rand_width(r: &mut Rng) -> u32 {
    match r.below(10) {
        0 => 1,
        1 => r.range(1, 4),
        2..=5 => r.range(1, 40),
        6 | 7 => r.range(30, 70),
        8 => r.range(60, 140),
        _ => r.range(100, 200),
    }
}

fn rand_bits(r: &mut Rng, w: u32, four: bool) -> String {
    let mode = r.below(6);
    let mut s = String::new();
    for _ in 0..w {
        let c = match mode {
            0 => '0',
            1 => '1',
            _ => {
                if four && r.chance(25) {
                    if r.chance(50) { 'x' } else { 'z' }
                } else if r.chance(50) {
                    '1'
                } else {
                    '0'
                }
            }
        };
        s.push(c);
    }
    s
}

fn lit_ty_four(b: &mut BodyBuilder, r: &mut Rng, w: u32, signed: bool, four: bool) -> ValueId {
    let bits = rand_bits(r, w, four);
    let s = format!("{w}'{}b{bits}", if signed { "s" } else { "" });
    let c = ConstBits::parse(&s).expect("literal");
    let ty = b.types().bits(w, signed, four);
    b.konst(ty, Const::Bits(c))
}

#[derive(Clone)]
struct Slot {
    w: u32,
    signed: bool,
    four: bool,
}

struct Gen<'a, 'b> {
    b: &'a mut BodyBuilder<'b>,
    r: Rng,
    pool: Vec<ValueId>,
    locals: Vec<(LocalId, Slot)>,
    vars: Vec<(VarId, Slot)>,
    budget: i32,
}

impl Gen<'_, '_> {
    fn info(&self, v: ValueId) -> BitsInfo {
        self.b.info(v)
    }

    fn pick(&mut self) -> ValueId {
        let n = self.pool.len() as u64;
        let v = self.pool[self.r.below(n) as usize];
        // Keep widths bounded.
        if self.info(v).width > 220 {
            self.b.trunc(v, self.r.range(1, 200))
        } else {
            v
        }
    }

    fn fresh_const(&mut self) -> ValueId {
        let w = rand_width(&mut self.r);
        let signed = self.r.chance(40);
        let four = self.r.chance(60);
        let v = lit_ty_four(self.b, &mut self.r, w, signed, four);
        self.pool.push(v);
        v
    }

    /// Resize `v` to exactly `w` bits (random zero/sign extension).
    fn fit(&mut self, v: ValueId, w: u32) -> ValueId {
        let i = self.info(v);
        if i.width == w {
            v
        } else if i.width > w {
            self.b.trunc(v, w)
        } else if self.r.chance(50) {
            self.b.zext(v, w)
        } else {
            self.b.sext(v, w)
        }
    }

    /// Shape `v` exactly as `s`.
    fn shape(&mut self, v: ValueId, s: &Slot) -> ValueId {
        let v = self.fit(v, s.w);
        let i = self.info(v);
        if i.signed == s.signed && i.four_state == s.four {
            v
        } else {
            self.b.cast(v, s.signed, s.four)
        }
    }

    fn expr(&mut self) -> ValueId {
        let k = self.r.below(100);
        let v = if k < 8 {
            self.fresh_const()
        } else if k < 40 {
            // binary op
            let a = self.pick();
            let bb = self.pick();
            use BinOp::*;
            let ops = [
                Add, Sub, Mul, Div, Mod, And, Or, Xor, Xnor, Shl, Shr, AShr, Eq, Ne, CaseEq,
                CaseNe, WildEq, WildNe, Lt, Le, Gt, Ge, LogAnd, LogOr, LogImpl, LogEquiv,
            ];
            let op = ops[self.r.below(ops.len() as u64) as usize];
            let wa = self.info(a).width;
            let bb = match op {
                Shl | Shr | AShr | LogAnd | LogOr | LogImpl | LogEquiv => bb,
                _ => self.fit(bb, wa),
            };
            // Same-width operands for Mul to bound cost.
            self.b.bin(op, a, bb)
        } else if k < 50 {
            let a = self.pick();
            use UnOp::*;
            let ops = [
                Neg, Not, RedAnd, RedOr, RedXor, RedNand, RedNor, RedXnor, LogNot,
            ];
            let op = ops[self.r.below(ops.len() as u64) as usize];
            self.b.un(op, a)
        } else if k < 58 {
            let n = self.r.range(2, 4);
            let parts: Vec<ValueId> = (0..n).map(|_| self.pick()).collect();
            let total: u32 = parts.iter().map(|p| self.info(*p).width).sum();
            if total > 400 {
                return self.expr();
            }
            self.b.concat(&parts)
        } else if k < 61 {
            let a = self.pick();
            let w = self.info(a).width;
            let n = self.r.range(1, (200 / w.max(1)).clamp(1, 5));
            self.b.replicate(a, n)
        } else if k < 70 {
            let a = self.pick();
            let w = self.info(a).width;
            let width = self.r.range(1, w);
            let lsb = if self.r.chance(60) {
                let l = self.r.range(0, w.saturating_sub(width));
                self.b.uint(32, u64::from(l))
            } else {
                let l = self.pick();
                self.fit(l, 8)
            };
            self.b.extract(a, lsb, width)
        } else if k < 78 {
            let a = self.pick();
            let w = self.info(a).width;
            match self.r.below(4) {
                0 => self.b.zext(a, w + self.r.range(0, 40)),
                1 => self.b.sext(a, w + self.r.range(0, 40)),
                2 => {
                    let t = self.r.range(1, w);
                    self.b.trunc(a, t)
                }
                _ => {
                    let (s, f) = (self.r.chance(50), self.r.chance(50));
                    self.b.cast(a, s, f)
                }
            }
        } else if k < 84 {
            let c = self.pick();
            let a = self.pick();
            let bb = if self.r.chance(25) { a } else { self.pick() };
            let wa = self.info(a).width;
            let bb = self.fit(bb, wa);
            self.b.mux(c, a, bb)
        } else if k < 88 {
            let a = self.pick();
            let w = self.info(a).width;
            let mut items = Vec::new();
            for _ in 0..self.r.range(1, 3) {
                let x = self.pick();
                let x = self.fit(x, w);
                if self.r.chance(30) {
                    let y = self.pick();
                    let y = self.fit(y, w);
                    items.push(InsideItem::Range(x, y));
                } else {
                    items.push(InsideItem::Value(x));
                }
            }
            let ty = self.b.types().bits(1, false, true);
            self.b.emit(ty, Op::Inside(a, items))
        } else if k < 94 && !self.locals.is_empty() {
            let (l, s) = self.locals[self.r.below(self.locals.len() as u64) as usize].clone();
            let ty = self.b.types().bits(s.w, s.signed, s.four);
            self.b.read(Place::Local(l), ty)
        } else if !self.vars.is_empty() {
            let (v, s) = self.vars[self.r.below(self.vars.len() as u64) as usize].clone();
            let ty = self.b.types().bits(s.w, s.signed, s.four);
            self.b.read(Place::Var(v), ty)
        } else {
            self.fresh_const()
        };
        self.pool.push(v);
        v
    }

    fn write_local(&mut self) {
        if self.locals.is_empty() {
            return;
        }
        let (l, s) = self.locals[self.r.below(self.locals.len() as u64) as usize].clone();
        let v = self.pick();
        match self.r.below(10) {
            0 | 1 if s.w >= 2 => {
                // partial write: bit select or slice
                if self.r.chance(50) {
                    let idx = if self.r.chance(50) {
                        let i = self.r.below(u64::from(s.w) + 3);
                        self.b.uint(32, i)
                    } else {
                        let p = self.pick();
                        self.fit(p, 6)
                    };
                    let bit = self.fit(v, 1);
                    self.b.assign(BodyBuilder::index(Place::Local(l), idx), bit);
                } else {
                    let w = self.r.range(1, s.w);
                    let lsb = self.r.range(0, s.w - w);
                    let idx = self.b.uint(32, u64::from(lsb));
                    let val = self.fit(v, w);
                    self.b.assign(
                        BodyBuilder::slice(Place::Local(l), idx, w, SliceDir::Up),
                        val,
                    );
                }
            }
            _ => {
                let val = if self.r.chance(80) {
                    self.shape(v, &s)
                } else {
                    self.fit(v, s.w)
                };
                self.b.assign(Place::Local(l), val);
            }
        }
    }

    fn write_var(&mut self) {
        if self.vars.is_empty() {
            return;
        }
        let (v, s) = self.vars[self.r.below(self.vars.len() as u64) as usize].clone();
        let x = self.pick();
        let val = self.shape(x, &s);
        self.b.assign(Place::Var(v), val);
    }

    fn display(&mut self) {
        let v = self.pick();
        self.b.display(DisplayKind::Display, "%b", &[v]);
    }

    fn stmts(&mut self, n: u32, depth: u32) {
        for _ in 0..n {
            if self.budget <= 0 {
                return;
            }
            self.budget -= 1;
            let k = self.r.below(100);
            if k < 45 {
                self.expr();
            } else if k < 62 {
                self.write_local();
            } else if k < 68 {
                self.write_var();
            } else if k < 76 {
                self.display();
            } else if depth < 3 && k < 86 {
                self.diamond(depth);
            } else if depth < 3 && k < 92 {
                self.switch(depth);
            } else if depth < 2 && k < 97 {
                self.looped(depth);
            } else {
                self.expr();
            }
        }
    }

    fn diamond(&mut self, depth: u32) {
        let c = self.pick();
        let (th, el, join) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        let x_is = if self.r.chance(50) {
            XBranch::Else
        } else {
            XBranch::Then
        };
        self.b.terminate(Terminator::Branch {
            cond: c,
            then_: th,
            else_: el,
            x_is,
        });
        let mark = self.pool.len();
        for blk in [th, el] {
            self.b.switch_to(blk);
            let n = self.r.range(0, 4);
            self.stmts(n, depth + 1);
            self.pool.truncate(mark);
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    fn switch(&mut self, depth: u32) {
        let v = self.pick();
        let w = self.info(v).width;
        let mode = [
            CaseMode::Case,
            CaseMode::CaseZ,
            CaseMode::CaseX,
            CaseMode::Inside,
        ][self.r.below(4) as usize];
        let narms = self.r.range(1, 3);
        let mut cases = Vec::new();
        let join = self.b.new_block();
        let mut arms = Vec::new();
        for _ in 0..narms {
            let mut items = Vec::new();
            for _ in 0..self.r.range(1, 2) {
                let l = if self.r.chance(60) {
                    let s = self.r.chance(50);
                    lit_ty_four(self.b, &mut self.r, w, s, true)
                } else {
                    let p = self.pick();
                    self.fit(p, w)
                };
                items.push(CaseItem::Value(l));
            }
            if mode == CaseMode::Inside && self.r.chance(30) {
                let lo = self.pick();
                let lo = self.fit(lo, w);
                let hi = self.pick();
                let hi = self.fit(hi, w);
                items.push(CaseItem::Range(lo, hi));
            }
            let blk = self.b.new_block();
            arms.push(blk);
            cases.push((CaseLabel { items }, blk));
        }
        let def = self.b.new_block();
        arms.push(def);
        self.b.terminate(Terminator::Switch {
            value: v,
            cases,
            default: def,
            mode,
            check: UniqPrio::None,
        });
        let mark = self.pool.len();
        for blk in arms {
            self.b.switch_to(blk);
            let n = self.r.range(0, 3);
            self.stmts(n, depth + 1);
            self.pool.truncate(mark);
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    fn looped(&mut self, depth: u32) {
        let t32 = self.b.types().bits(32, false, false);
        let k = self.b.local(&format!("k{}", self.locals.len()), t32);
        let zero = self.b.uint(32, 0);
        self.b.assign(Place::Local(k), zero);
        let (head, body, exit) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        let kv = self.b.read(Place::Local(k), t32);
        let n = self.r.range(1, 4);
        let lim = self.b.uint(32, u64::from(n));
        let c = self.b.bin(BinOp::Lt, kv, lim);
        self.b.branch(c, body, exit);
        self.b.switch_to(body);
        let mark = self.pool.len();
        self.pool.push(kv);
        let m = self.r.range(1, 5);
        self.stmts(m, depth + 1);
        let kv2 = self.b.read(Place::Local(k), t32);
        let one = self.b.uint(32, 1);
        let nk = self.b.bin(BinOp::Add, kv2, one);
        self.b.assign(Place::Local(k), nk);
        self.pool.truncate(mark);
        self.b.jump(head);
        self.b.switch_to(exit);
    }
}

/// Build the design for (structure seed, input seed).
pub fn build(sseed: u64, iseed: u64) -> Design {
    let mut sr = Rng::new(sseed);
    let mut ir = Rng::new(iseed ^ 0xABCD_EF01);
    module(|d, def| {
        // Input variables initialised by init bodies.
        let nvars = sr.range(2, 4);
        let mut vars = Vec::new();
        for i in 0..nvars {
            let s = Slot {
                w: rand_width(&mut sr),
                signed: sr.chance(40),
                four: sr.chance(70),
            };
            let ty = d.types.bits(s.w, s.signed, s.four);
            let mut v = var(&format!("in{i}"), ty);
            let mut b = BodyBuilder::new(&mut d.types);
            let bits = rand_bits(&mut ir, s.w, s.four);
            let lit = format!("{}'{}b{bits}", s.w, if s.signed { "s" } else { "" });
            let c = ConstBits::parse(&lit).expect("lit");
            let k = b.konst(ty, Const::Bits(c));
            b.ret(Some(k));
            let init = def.bodies.push(b.finish());
            v.init = Some(init);
            let id = def.vars.push(v);
            vars.push((id, s));
        }
        // One output-only variable that is never read (dead storage candidate).
        let t8 = d.types.bits(8, false, true);
        let sink = def.vars.push(var("sink", t8));
        let mut b = BodyBuilder::new(&mut d.types);
        let mut locals = Vec::new();
        for i in 0..sr.range(1, 4) {
            let s = Slot {
                w: rand_width(&mut sr),
                signed: sr.chance(40),
                four: sr.chance(70),
            };
            let ty = b.types().bits(s.w, s.signed, s.four);
            locals.push((b.local(&format!("l{i}"), ty), s));
        }
        let mut g = Gen {
            b: &mut b,
            r: Rng::new(sseed ^ 0x5555),
            pool: Vec::new(),
            locals,
            vars,
            budget: sr.range(10, 60) as i32,
        };
        g.fresh_const();
        // Seed the pool with the inputs.
        for (v, s) in g.vars.clone() {
            let ty = g.b.types().bits(s.w, s.signed, s.four);
            let r = g.b.read(Place::Var(v), ty);
            g.pool.push(r);
        }
        let n = g.r.range(5, 25);
        g.stmts(n, 0);
        // Observe everything at the end.
        for (l, s) in g.locals.clone() {
            let ty = g.b.types().bits(s.w, s.signed, s.four);
            let r = g.b.read(Place::Local(l), ty);
            g.b.display(DisplayKind::Display, "%b", &[r]);
        }
        for (v, s) in g.vars.clone() {
            let ty = g.b.types().bits(s.w, s.signed, s.four);
            let r = g.b.read(Place::Var(v), ty);
            g.b.display(DisplayKind::Display, "%b", &[r]);
        }
        let last = g.pool.len().saturating_sub(1);
        let lv = g.pool[last];
        g.b.display(DisplayKind::Display, "%b", &[lv]);
        let eight = g.r.range(0, 0);
        let _ = eight;
        let z = g.b.uint(8, 1);
        g.b.assign(Place::Var(sink), z);
        g.b.ret(None);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    })
}

fn fuzz(n: u64, first: u64) {
    let mut total = carc_opt::Stats::default();
    let (mut before, mut after) = (0usize, 0usize);
    for s in first..first + n {
        for i in 0..3 {
            let iseed = s * 31 + i;
            let d = build(s, iseed);
            let name = format!("random(structure={s}, inputs={iseed})");
            let r = std::panic::catch_unwind(|| check(&d, &name));
            match r {
                Ok((st, o)) => {
                    if i == 0 {
                        total.merge(&st);
                        before += count_ops(&d);
                        after += count_ops(&o);
                    }
                }
                Err(e) => {
                    eprintln!("FAILED {name}");
                    std::panic::resume_unwind(e);
                }
            }
        }
    }
    eprintln!("fuzz: {n} structures, ops {before} -> {after}\n{total:#?}");
}

#[test]
fn random_differential() {
    let n = std::env::var("CARC_OPT_FUZZ_N")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    fuzz(n, 0);
}

#[test]
#[ignore = "long: 20000 random structures"]
fn random_differential_long() {
    fuzz(20000, 1_000_000);
}

#[test]
#[ignore = "debug helper: CARC_OPT_REPRO=structure,inputs"]
fn repro() {
    let Ok(s) = std::env::var("CARC_OPT_REPRO") else {
        return;
    };
    let (a, b) = s.split_once(',').expect("a,b");
    let d = build(a.parse().expect("seed"), b.parse().expect("seed"));
    eprintln!("{}", carc_ir::print(&d));
    let mut o = d.clone();
    carc_opt::optimize(
        &mut o,
        &carc_opt::Options {
            parallel: false,
            verify_each: true,
            ..Default::default()
        },
    );
    eprintln!("=== OPTIMISED ===\n{}", carc_ir::print(&o));
    for x in [carc_interp::XInitial::X, carc_interp::XInitial::Zero] {
        let (a, b) = (run(&d, x), run(&o, x));
        let la: Vec<&str> = a.1.lines().collect();
        let lb: Vec<&str> = b.1.lines().collect();
        for (i, (p, q)) in la.iter().zip(&lb).enumerate() {
            if p != q {
                eprintln!("{x:?} line {i}:\n  before {p}\n  after  {q}");
            }
        }
        eprintln!(
            "{x:?}: {:?} {} lines vs {:?} {} lines",
            a.0,
            la.len(),
            b.0,
            lb.len()
        );
    }
}
