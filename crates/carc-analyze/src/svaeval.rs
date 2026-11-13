// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A small abstract evaluator of process bodies for the static-assertion soundness rule
//! (`svastatic.rs`). It answers two questions exactly or not at all:
//!
//! * which branch a latch takes for a known value of its control (the level at which it is open);
//! * whether a combinational unit, evaluated on the *initial* values of its inputs, computes the
//!   initial value of its output (the time-0 sample of a live read equals the Preponed one).
//!
//! The domain is a vector of up to 64 bits, each bit `0`, `1`, `X` (the four-state unknown the
//! simulation really holds) or `Any` (a value the analysis does not know: it may be anything,
//! including a known bit). Every operation is the LRM four-state one on the known bits and is
//! conservative on `Any`; an operation or place the evaluator does not model returns `None`, so
//! the caller treats the unit as unproven.

use carc_ir::*;

/// An abstract value of `w <= 64` bits. Bit `i` is `Any` when `a` has it, else `X` when `x` has
/// it, else the bit of `v`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Av {
    pub w: u32,
    pub v: u64,
    pub x: u64,
    pub a: u64,
}

fn mask(w: u32) -> u64 {
    if w >= 64 { u64::MAX } else { (1u64 << w) - 1 }
}

impl Av {
    /// A known value.
    pub fn known(w: u32, v: u64) -> Av {
        Av {
            w,
            v: v & mask(w),
            x: 0,
            a: 0,
        }
    }
    /// All bits X.
    pub fn allx(w: u32) -> Av {
        Av {
            w,
            v: 0,
            x: mask(w),
            a: 0,
        }
    }
    /// All bits unknown to the analysis.
    pub fn any(w: u32) -> Av {
        Av {
            w,
            v: 0,
            x: 0,
            a: mask(w),
        }
    }
    fn m(&self) -> u64 {
        mask(self.w)
    }
    fn is_known(&self) -> bool {
        self.x == 0 && self.a == 0
    }
    fn unk(&self) -> u64 {
        self.x | self.a
    }
    /// Bits known to be 1 / 0.
    fn ones(&self) -> u64 {
        self.v & !self.unk() & self.m()
    }
    fn zeros(&self) -> u64 {
        !self.v & !self.unk() & self.m()
    }
    /// Result with the unknown planes of `self`'s and `o`'s unknown bits at `unk` (Any if either
    /// source is Any there, else X).
    fn with_unknown(w: u32, v: u64, unk: u64, any_src: u64) -> Av {
        let m = mask(w);
        Av {
            w,
            v: v & !unk & m,
            x: unk & !any_src & m,
            a: unk & any_src & m,
        }
    }
    /// The value of a cell that holds `self` or `o`: bits that agree stay, the others are unknown.
    pub fn join(&self, o: &Av) -> Av {
        if self.w != o.w {
            return Av::any(self.w);
        }
        let same = !(self.v ^ o.v) & !(self.x ^ o.x) & !(self.a ^ o.a) & self.m();
        Av {
            w: self.w,
            v: self.v & same,
            x: self.x & same,
            a: (self.a & same) | (!same & self.m()),
        }
    }
    /// Is a 1-bit true / false for certain.
    pub fn truth(&self) -> Option<bool> {
        let r = self.redor();
        if r.is_known() {
            Some(r.v & 1 == 1)
        } else {
            None
        }
    }
    fn redor(&self) -> Av {
        if self.ones() != 0 {
            Av::known(1, 1)
        } else if self.a != 0 {
            Av::any(1)
        } else if self.x != 0 {
            Av::allx(1)
        } else {
            Av::known(1, 0)
        }
    }
    fn redand(&self) -> Av {
        if self.zeros() != 0 {
            Av::known(1, 0)
        } else if self.a != 0 {
            Av::any(1)
        } else if self.x != 0 {
            Av::allx(1)
        } else {
            Av::known(1, 1)
        }
    }
    fn redxor(&self) -> Av {
        if self.a != 0 {
            Av::any(1)
        } else if self.x != 0 {
            Av::allx(1)
        } else {
            Av::known(1, (self.v & self.m()).count_ones() as u64 & 1)
        }
    }
    fn not(&self) -> Av {
        Av::with_unknown(self.w, !self.v, self.unk(), self.a)
    }
    fn and(&self, o: &Av) -> Av {
        let zero = self.zeros() | o.zeros();
        let one = self.ones() & o.ones();
        let rest = !(zero | one) & self.m();
        let any = (self.a | o.a) & rest;
        Av {
            w: self.w,
            v: one,
            x: rest & !any,
            a: any,
        }
    }
    fn or(&self, o: &Av) -> Av {
        let one = self.ones() | o.ones();
        let zero = self.zeros() & o.zeros();
        let rest = !(zero | one) & self.m();
        let any = (self.a | o.a) & rest;
        Av {
            w: self.w,
            v: one,
            x: rest & !any,
            a: any,
        }
    }
    fn xor(&self, o: &Av) -> Av {
        let unk = self.unk() | o.unk();
        Av::with_unknown(self.w, self.v ^ o.v, unk, self.a | o.a)
    }
    /// Arithmetic: any unknown operand bit makes the whole result unknown.
    fn arith(&self, o: &Av, f: impl Fn(u64, u64) -> u64) -> Av {
        if self.a != 0 || o.a != 0 {
            Av::any(self.w)
        } else if self.x != 0 || o.x != 0 {
            Av::allx(self.w)
        } else {
            Av::known(self.w, f(self.v, o.v))
        }
    }
    /// Equality (`==`): known when every bit is known, or when a known bit pair differs.
    fn eq(&self, o: &Av) -> Av {
        let both = !(self.unk() | o.unk()) & self.m();
        if (self.v ^ o.v) & both != 0 {
            return Av::known(1, 0);
        }
        if self.is_known() && o.is_known() {
            return Av::known(1, 1);
        }
        if self.a != 0 || o.a != 0 {
            Av::any(1)
        } else {
            Av::allx(1)
        }
    }
    /// `===`: X matches X exactly.
    fn caseeq(&self, o: &Av) -> Av {
        if self.a != 0 || o.a != 0 {
            // a known difference of known bits still decides it
            let both = !(self.unk() | o.unk()) & self.m();
            if (self.v ^ o.v) & both != 0 {
                return Av::known(1, 0);
            }
            return Av::any(1);
        }
        Av::known(1, (self.v == o.v && self.x == o.x) as u64)
    }
    fn zext(&self, w: u32) -> Av {
        let m = mask(w) & self.m();
        Av {
            w,
            v: self.v & m,
            x: self.x & m,
            a: self.a & m,
        }
    }
    fn trunc(&self, w: u32) -> Av {
        self.zext(w)
    }
    fn mux(c: &Av, t: &Av, e: &Av) -> Av {
        match c.truth() {
            Some(true) => *t,
            Some(false) => *e,
            None => {
                let same = !(t.unk() | e.unk() | (t.v ^ e.v)) & t.m();
                let unk = !same & t.m();
                Av::with_unknown(
                    t.w,
                    t.v & same,
                    unk,
                    t.a | e.a | if c.a != 0 { !0 } else { 0 },
                )
            }
        }
    }
}

/// Where a body reads its variables from, and what it did.
pub struct Run {
    /// `(variable, value)` of every `Place::Var` write executed on the path.
    pub writes: Vec<(VarId, Av)>,
    /// The value of the final `return`, if any.
    pub ret: Option<Av>,
}

fn width_of(d: &Design, ty: TypeId) -> Option<u32> {
    match d.types.get(ty) {
        Type::Bits { width, .. } if *width <= 64 => Some(*width),
        _ => None,
    }
}

/// Execute `body` (a process or an initializer body) once from its entry, on the abstract values
/// `read` gives for whole variables. `None` when the body leaves the supported subset or a branch
/// does not decide.
pub fn run(d: &Design, body: &Body, read: &dyn Fn(VarId) -> Option<Av>) -> Option<Run> {
    let mut vals: Vec<Option<Av>> = vec![None; body.values.len()];
    let mut writes = Vec::new();
    let mut blk = body.entry;
    for _ in 0..(body.blocks.len() * 2 + 2) {
        let b = &body.blocks[blk];
        for &vid in &b.ops {
            let vd = &body.values[vid];
            let w = width_of(d, vd.ty);
            let get = |x: ValueId, vals: &Vec<Option<Av>>| vals[x.index()];
            let res: Option<Av> = match &vd.op {
                Op::Const(Const::Bits(c)) if c.width <= 64 => {
                    let (v, u) = (
                        c.value.first().copied().unwrap_or(0) & mask(c.width),
                        c.unknown.first().copied().unwrap_or(0) & mask(c.width),
                    );
                    // z is not modelled as a value of its own: it is a bit the analysis does not know
                    Some(Av {
                        w: c.width,
                        v: v & !u,
                        x: u & !v,
                        a: u & v,
                    })
                }
                Op::Read(Place::Var(v)) => read(*v).filter(|a| Some(a.w) == w),
                Op::Write {
                    place: Place::Var(v),
                    value,
                    kind: _,
                } => {
                    let a = get(*value, &vals)?;
                    writes.push((*v, a));
                    None
                }
                Op::Un(op, x) => {
                    let a = get(*x, &vals)?;
                    match op {
                        UnOp::Not => Some(a.not()),
                        UnOp::LogNot => Some(a.redor().not()),
                        UnOp::RedAnd => Some(a.redand()),
                        UnOp::RedOr => Some(a.redor()),
                        UnOp::RedXor => Some(a.redxor()),
                        UnOp::RedNand => Some(a.redand().not()),
                        UnOp::RedNor => Some(a.redor().not()),
                        UnOp::RedXnor => Some(a.redxor().not()),
                        UnOp::Neg => Some(Av::known(a.w, 0).arith(&a, |x, y| x.wrapping_sub(y))),
                    }
                }
                Op::Bin(op, x, y) => {
                    let (a, b) = (get(*x, &vals)?, get(*y, &vals)?);
                    if a.w != b.w {
                        return None;
                    }
                    match op {
                        BinOp::And => Some(a.and(&b)),
                        BinOp::Or => Some(a.or(&b)),
                        BinOp::Xor => Some(a.xor(&b)),
                        BinOp::Xnor => Some(a.xor(&b).not()),
                        BinOp::Add => Some(a.arith(&b, |x, y| x.wrapping_add(y))),
                        BinOp::Sub => Some(a.arith(&b, |x, y| x.wrapping_sub(y))),
                        BinOp::Eq => Some(a.eq(&b)),
                        BinOp::Ne => Some(a.eq(&b).not()),
                        BinOp::CaseEq => Some(a.caseeq(&b)),
                        BinOp::CaseNe => Some(a.caseeq(&b).not()),
                        BinOp::LogAnd => Some(a.redor().and(&b.redor())),
                        BinOp::LogOr => Some(a.redor().or(&b.redor())),
                        _ => None,
                    }
                }
                Op::Mux(c, t, e) => {
                    let (c, t, e) = (get(*c, &vals)?, get(*t, &vals)?, get(*e, &vals)?);
                    (t.w == e.w).then(|| Av::mux(&c, &t, &e))
                }
                Op::ZExt(x) | Op::Cast(x) | Op::Trunc(x) => {
                    let a = get(*x, &vals)?;
                    let w = w?;
                    // sign-changing casts keep the bits; widths only grow by zero extension here
                    // (a `Cast` keeps its width, `Trunc` keeps the low bits)
                    Some(if matches!(vd.op, Op::Trunc(_)) {
                        a.trunc(w)
                    } else {
                        a.zext(w)
                    })
                }
                Op::Concat(parts) => {
                    let mut acc = Av::known(0, 0);
                    let mut tot = 0u32;
                    for p in parts {
                        let a = get(*p, &vals)?;
                        tot += a.w;
                        if tot > 64 {
                            return None;
                        }
                        acc = Av {
                            w: tot,
                            v: (acc.v << a.w) | a.v,
                            x: (acc.x << a.w) | a.x,
                            a: (acc.a << a.w) | a.a,
                        };
                    }
                    (Some(tot) == w).then_some(acc)
                }
                _ => return None,
            };
            vals[vid.index()] = res;
        }
        match &b.term {
            Terminator::Jump(t) => blk = *t,
            Terminator::Branch {
                cond, then_, else_, ..
            } => {
                let c = vals[cond.index()]?;
                blk = if c.truth()? { *then_ } else { *else_ };
            }
            Terminator::Return(r) => {
                return Some(Run {
                    writes,
                    ret: match r {
                        Some(v) => Some(vals[v.index()]?),
                        None => None,
                    },
                });
            }
            _ => return None,
        }
    }
    None
}

/// The initial value of a variable: its declared initializer if that is a constant, else X for a
/// four-state type and 0 for a two-state type.
pub fn initial_value(d: &Design, def: &Definition, v: VarId) -> Option<Av> {
    let var = &def.vars[v];
    let (w, four) = match d.types.get(var.ty) {
        Type::Bits {
            width, four_state, ..
        } if *width <= 64 => (*width, *four_state),
        _ => return None,
    };
    match var.init {
        Some(b) => {
            let r = run(d, &def.bodies[b], &|_| None)?;
            r.ret.filter(|a| a.w == w)
        }
        None => Some(if four { Av::allx(w) } else { Av::known(w, 0) }),
    }
}
