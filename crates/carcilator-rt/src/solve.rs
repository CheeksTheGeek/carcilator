// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Constraint solver for `randomize()` (IEEE 1800-2023 chapter 18).
//!
//! Verilator hands every `randomize()` to an external SMT solver (`verilated_random.cpp`, `z3`
//! over a pipe); a generated model here has none, so the solver is embedded. The elaborator turns
//! the constraint blocks of a class (and the inline `with {...}`) into a [`Prog`], printed as
//! text into the generated model; every call parses it once ([`Prog::parse`], cached by the
//! context), resolves the run-time operands ("state" arguments: values of non-random variables
//! and every sub-expression with no random variable in it) into constants, and searches.
//!
//! Method (a finite-domain constraint solver, not bit-blasted):
//!
//! * every random variable has a *domain*, a sorted set of disjoint value ranges over the
//!   mathematical integer value (signed variables hold negative values);
//! * hard constraints are boolean expression trees. *Propagation* narrows domains by interval
//!   arithmetic in both directions (HC4 revise): forward intervals of every sub-expression, then
//!   the target interval pushed back to the operands; `!=`, `inside` and `dist` punch holes;
//! * *search* picks a variable (`solve ... before` order, randc first, then the smallest
//!   domain), draws a value uniformly from its domain (weighted by `dist`), propagates, and on a
//!   conflict removes the value and tries again; a domain that keeps failing is bisected, so the
//!   search is complete for finite domains and bounded by a step budget;
//! * `soft` constraints are added from the highest priority down while the system stays
//!   satisfiable (18.5.13); `randc` variables cycle through their domain (18.4.2).
//!
//! The leaf check evaluates every constraint exactly (`eval`), so propagation only has to be
//! sound, never complete.

use crate::rand::VlRng;
use std::collections::HashMap;
use std::sync::Arc;

/// A value: the mathematical integer of a signed or unsigned vector up to [`MAXW`] bits.
pub type Val = i128;
/// Widest expression the solver reasons about.
pub const MAXW: u32 = 120;
const BIG: Val = 1 << 125;

/// Wrap `v` into `w` bits, signed or unsigned.
pub fn wrap(v: Val, w: u32, s: bool) -> Val {
    if w == 0 || w >= 127 {
        return v;
    }
    let u = (v as u128) & ((1u128 << w) - 1);
    if s && (u >> (w - 1)) & 1 == 1 {
        (u as i128) - (1i128 << w)
    } else {
        u as i128
    }
}

/// The inclusive value range of a `w`-bit vector.
pub fn bounds(w: u32, s: bool) -> (Val, Val) {
    let w = w.clamp(1, MAXW);
    if s {
        (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
    } else {
        (0, (1i128 << w) - 1)
    }
}

fn ubits(v: Val, w: u32) -> u128 {
    if w >= 128 {
        v as u128
    } else {
        (v as u128) & ((1u128 << w) - 1)
    }
}

// ---------------------------------------------------------------------------------------------
// The program: expression trees over variables and run-time arguments.
// ---------------------------------------------------------------------------------------------

/// Unary operators.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Un {
    Neg,
    BNot,
    LNot,
    RAnd,
    ROr,
    RXor,
    RNand,
    RNor,
    RXnor,
}

/// Binary operators.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    And,
    Or,
    Xor,
    Xnor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LAnd,
    LOr,
    Impl,
    Equiv,
    Shl,
    Shr,
    AShr,
    Pow,
}

const UN_NAMES: [(&str, Un); 9] = [
    ("neg", Un::Neg),
    ("bnot", Un::BNot),
    ("lnot", Un::LNot),
    ("rand", Un::RAnd),
    ("ror", Un::ROr),
    ("rxor", Un::RXor),
    ("rnand", Un::RNand),
    ("rnor", Un::RNor),
    ("rxnor", Un::RXnor),
];
const BIN_NAMES: [(&str, Bin); 23] = [
    ("add", Bin::Add),
    ("sub", Bin::Sub),
    ("mul", Bin::Mul),
    ("div", Bin::Div),
    ("mod", Bin::Mod),
    ("and", Bin::And),
    ("or", Bin::Or),
    ("xor", Bin::Xor),
    ("xnor", Bin::Xnor),
    ("eq", Bin::Eq),
    ("ne", Bin::Ne),
    ("lt", Bin::Lt),
    ("le", Bin::Le),
    ("gt", Bin::Gt),
    ("ge", Bin::Ge),
    ("land", Bin::LAnd),
    ("lor", Bin::LOr),
    ("impl", Bin::Impl),
    ("equiv", Bin::Equiv),
    ("shl", Bin::Shl),
    ("shr", Bin::Shr),
    ("ashr", Bin::AShr),
    ("pow", Bin::Pow),
];

impl Un {
    pub fn name(self) -> &'static str {
        UN_NAMES.iter().find(|x| x.1 == self).map_or("?", |x| x.0)
    }
}
impl Bin {
    pub fn name(self) -> &'static str {
        BIN_NAMES.iter().find(|x| x.1 == self).map_or("?", |x| x.0)
    }
    fn is_bool(self) -> bool {
        matches!(
            self,
            Bin::Eq
                | Bin::Ne
                | Bin::Lt
                | Bin::Le
                | Bin::Gt
                | Bin::Ge
                | Bin::LAnd
                | Bin::LOr
                | Bin::Impl
                | Bin::Equiv
        )
    }
}

/// An `inside` item.
#[derive(Clone, Debug)]
pub enum Item {
    Val(Node),
    Range(Node, Node),
}

/// Expression kinds.
#[derive(Clone, Debug)]
pub enum K {
    Const(Val),
    /// A random variable.
    Var(u32),
    /// A run-time operand (resolved into a constant before the search).
    Arg(u32),
    Un(Un, Box<Node>),
    Bin(Bin, Box<Node>, Box<Node>),
    Cond(Box<Node>, Box<Node>, Box<Node>),
    /// Convert to the node's width/signedness (truncate or extend by the operand's signedness).
    Cast(Box<Node>),
    /// `value[lo +: w]` (the node's width).
    Sel(Box<Node>, Box<Node>),
    /// `{a, b, ...}`: the first element is the most significant.
    Cat(Vec<Node>),
    Rep(u32, Box<Node>),
    Inside(Box<Node>, Vec<Item>),
    /// `$countones`, `$onehot`, `$onehot0`, `$clog2`, `$isunknown`.
    Fun(Fun, Box<Node>),
}

/// System functions with a random operand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fun {
    CountOnes,
    OneHot,
    OneHot0,
    Clog2,
}

/// A typed expression.
#[derive(Clone, Debug)]
pub struct Node {
    pub w: u32,
    pub s: bool,
    pub k: K,
}

impl Node {
    pub fn new(w: u32, s: bool, k: K) -> Node {
        Node { w, s, k }
    }
    pub fn konst(w: u32, s: bool, v: Val) -> Node {
        Node::new(w, s, K::Const(wrap(v, w, s)))
    }
    pub fn bin(op: Bin, w: u32, s: bool, a: Node, b: Node) -> Node {
        Node::new(w, s, K::Bin(op, Box::new(a), Box::new(b)))
    }
    pub fn lnot(a: Node) -> Node {
        Node::new(1, false, K::Un(Un::LNot, Box::new(a)))
    }
    fn is_const(&self) -> bool {
        matches!(self.k, K::Const(_))
    }
    fn is_boolean(&self) -> bool {
        match &self.k {
            K::Bin(op, ..) => op.is_bool(),
            K::Un(Un::LNot, _) | K::Inside(..) => true,
            K::Const(v) => *v == 0 || *v == 1,
            _ => false,
        }
    }
}

/// A `dist` item: `lo` or `[lo:hi]`, weight `w` (`:=` per value, `:/` per range).
#[derive(Clone, Debug)]
pub struct DItem {
    pub lo: Node,
    pub hi: Option<Node>,
    pub weight: Node,
    pub per_range: bool,
}

/// One constraint.
#[derive(Clone, Debug)]
pub enum Con {
    /// A hard boolean expression.
    Hard(Node),
    /// A soft constraint (priority = position; later = higher).
    Soft(Node),
    /// `guard -> x dist {...}`.
    Dist {
        guard: Option<Node>,
        x: Node,
        items: Vec<DItem>,
    },
    /// `solve a before b`.
    Order(Vec<u32>, Vec<u32>),
    /// `disable soft x`.
    DisableSoft(u32),
}

/// A constraint block (`en` is the `constraint_mode` bit, an operand expression).
#[derive(Clone, Debug)]
pub struct Block {
    pub en: Option<Node>,
    pub cons: Vec<Con>,
    /// What an unsatisfiable system says about this block (`file:line: Unsatisfied constraint:
    /// 'text'`); `None`: never reported.
    pub label: Option<String>,
}

/// A random variable (or state, when inactive).
#[derive(Clone, Debug)]
pub struct VarDecl {
    pub w: u32,
    pub s: bool,
    pub randc: bool,
    /// The argument holding its current value.
    pub cur: u32,
    /// The argument holding `rand_mode` (nonzero = enabled); `None`: always on.
    pub mode: Option<u32>,
}

/// A constraint program.
#[derive(Clone, Debug, Default)]
pub struct Prog {
    /// Width and signedness of every argument (the packed argument string lists them in order).
    pub args: Vec<(u32, bool)>,
    pub vars: Vec<VarDecl>,
    pub blocks: Vec<Block>,
    /// `randomize(a, b)`: only these variables are random.
    pub only: Option<Vec<u32>>,
}

// ----- text format ---------------------------------------------------------------------------

struct Wr(String);
impl Wr {
    fn t(&mut self, s: &str) {
        self.0.push_str(s);
        self.0.push(' ');
    }
    fn n(&mut self, v: i128) {
        self.0.push_str(&v.to_string());
        self.0.push(' ');
    }
    fn ty(&mut self, n: &Node) {
        self.n(n.w as i128);
        self.n(i128::from(n.s));
    }
    fn node(&mut self, n: &Node) {
        match &n.k {
            K::Const(v) => {
                self.t("c");
                self.ty(n);
                self.n(*v);
            }
            K::Var(i) => {
                self.t("v");
                self.ty(n);
                self.n(*i as i128);
            }
            K::Arg(i) => {
                self.t("a");
                self.ty(n);
                self.n(*i as i128);
            }
            K::Un(op, a) => {
                self.t("u");
                self.ty(n);
                self.t(op.name());
                self.node(a);
            }
            K::Bin(op, a, b) => {
                self.t("b");
                self.ty(n);
                self.t(op.name());
                self.node(a);
                self.node(b);
            }
            K::Cond(c, a, b) => {
                self.t("q");
                self.ty(n);
                self.node(c);
                self.node(a);
                self.node(b);
            }
            K::Cast(a) => {
                self.t("x");
                self.ty(n);
                self.node(a);
            }
            K::Sel(a, lo) => {
                self.t("l");
                self.ty(n);
                self.node(a);
                self.node(lo);
            }
            K::Cat(v) => {
                self.t("k");
                self.ty(n);
                self.n(v.len() as i128);
                for x in v {
                    self.node(x);
                }
            }
            K::Rep(c, a) => {
                self.t("r");
                self.ty(n);
                self.n(*c as i128);
                self.node(a);
            }
            K::Inside(a, items) => {
                self.t("i");
                self.ty(n);
                self.node(a);
                self.n(items.len() as i128);
                for it in items {
                    match it {
                        Item::Val(v) => {
                            self.t("e");
                            self.node(v);
                        }
                        Item::Range(l, h) => {
                            self.t("g");
                            self.node(l);
                            self.node(h);
                        }
                    }
                }
            }
            K::Fun(f, a) => {
                self.t("f");
                self.ty(n);
                self.t(match f {
                    Fun::CountOnes => "ones",
                    Fun::OneHot => "onehot",
                    Fun::OneHot0 => "onehot0",
                    Fun::Clog2 => "clog2",
                });
                self.node(a);
            }
        }
    }
    fn opt(&mut self, n: &Option<Node>) {
        match n {
            Some(n) => {
                self.t("1");
                self.node(n);
            }
            None => self.t("0"),
        }
    }
}

impl Prog {
    /// The text the generated model carries.
    pub fn to_text(&self) -> String {
        let mut w = Wr(String::new());
        w.t("P");
        w.n(self.args.len() as i128);
        for (aw, s) in &self.args {
            w.n(*aw as i128);
            w.n(i128::from(*s));
        }
        w.n(self.vars.len() as i128);
        for v in &self.vars {
            w.n(v.w as i128);
            w.n(i128::from(v.s));
            w.n(i128::from(v.randc));
            w.n(v.cur as i128);
            w.n(v.mode.map_or(-1, |m| m as i128));
        }
        match &self.only {
            Some(o) => {
                w.t("1");
                w.n(o.len() as i128);
                for x in o {
                    w.n(*x as i128);
                }
            }
            None => w.t("0"),
        }
        w.n(self.blocks.len() as i128);
        for b in &self.blocks {
            match &b.label {
                Some(l) => w.t(&format!("L{}", l.replace(['\n', '\t', ' '], "\u{1}"))),
                None => w.t("-"),
            }
            w.opt(&b.en);
            w.n(b.cons.len() as i128);
            for c in &b.cons {
                match c {
                    Con::Hard(n) => {
                        w.t("H");
                        w.node(n);
                    }
                    Con::Soft(n) => {
                        w.t("S");
                        w.node(n);
                    }
                    Con::Dist { guard, x, items } => {
                        w.t("D");
                        w.opt(guard);
                        w.node(x);
                        w.n(items.len() as i128);
                        for it in items {
                            w.node(&it.lo);
                            w.opt(&it.hi);
                            w.node(&it.weight);
                            w.n(i128::from(it.per_range));
                        }
                    }
                    Con::Order(a, b) => {
                        w.t("O");
                        w.n(a.len() as i128);
                        for x in a {
                            w.n(*x as i128);
                        }
                        w.n(b.len() as i128);
                        for x in b {
                            w.n(*x as i128);
                        }
                    }
                    Con::DisableSoft(v) => {
                        w.t("X");
                        w.n(*v as i128);
                    }
                }
            }
        }
        w.0
    }

    /// Parse the text of [`to_text`](Self::to_text).
    pub fn parse(text: &str) -> Result<Prog, String> {
        let mut r = Rd {
            it: text.split_ascii_whitespace(),
        };
        if r.word()? != "P" {
            return Err("not a constraint program".into());
        }
        let na = r.num()? as usize;
        let mut p = Prog::default();
        for _ in 0..na {
            let w = r.num()? as u32;
            let s = r.num()? != 0;
            p.args.push((w, s));
        }
        let nv = r.num()? as usize;
        for _ in 0..nv {
            let w = r.num()? as u32;
            let s = r.num()? != 0;
            let randc = r.num()? != 0;
            let cur = r.num()? as u32;
            let m = r.num()?;
            p.vars.push(VarDecl {
                w,
                s,
                randc,
                cur,
                mode: (m >= 0).then_some(m as u32),
            });
        }
        if r.word()? == "1" {
            let n = r.num()? as usize;
            let mut o = Vec::new();
            for _ in 0..n {
                o.push(r.num()? as u32);
            }
            p.only = Some(o);
        }
        let nb = r.num()? as usize;
        for _ in 0..nb {
            let label = match r.word()? {
                "-" => None,
                l => Some(l[1..].replace('\u{1}', " ")),
            };
            let en = r.opt()?;
            let nc = r.num()? as usize;
            let mut cons = Vec::new();
            for _ in 0..nc {
                let c = match r.word()? {
                    "H" => Con::Hard(r.node()?),
                    "S" => Con::Soft(r.node()?),
                    "D" => {
                        let guard = r.opt()?;
                        let x = r.node()?;
                        let n = r.num()? as usize;
                        let mut items = Vec::new();
                        for _ in 0..n {
                            let lo = r.node()?;
                            let hi = r.opt()?;
                            let weight = r.node()?;
                            let per_range = r.num()? != 0;
                            items.push(DItem {
                                lo,
                                hi,
                                weight,
                                per_range,
                            });
                        }
                        Con::Dist { guard, x, items }
                    }
                    "O" => {
                        let mut a = Vec::new();
                        for _ in 0..r.num()? {
                            a.push(r.num()? as u32);
                        }
                        let mut b = Vec::new();
                        for _ in 0..r.num()? {
                            b.push(r.num()? as u32);
                        }
                        Con::Order(a, b)
                    }
                    "X" => Con::DisableSoft(r.num()? as u32),
                    t => return Err(format!("bad constraint tag {t}")),
                };
                cons.push(c);
            }
            p.blocks.push(Block { en, cons, label });
        }
        Ok(p)
    }
}

struct Rd<'a> {
    it: std::str::SplitAsciiWhitespace<'a>,
}
impl Rd<'_> {
    fn word(&mut self) -> Result<&str, String> {
        self.it
            .next()
            .ok_or_else(|| "truncated program".to_string())
    }
    fn num(&mut self) -> Result<i128, String> {
        let w = self.word()?;
        w.parse::<i128>().map_err(|_| format!("bad number {w}"))
    }
    fn opt(&mut self) -> Result<Option<Node>, String> {
        if self.word()? == "1" {
            Ok(Some(self.node()?))
        } else {
            Ok(None)
        }
    }
    fn node(&mut self) -> Result<Node, String> {
        let tag = self.word()?.to_string();
        let w = self.num()? as u32;
        let s = self.num()? != 0;
        let k = match tag.as_str() {
            "c" => K::Const(self.num()?),
            "v" => K::Var(self.num()? as u32),
            "a" => K::Arg(self.num()? as u32),
            "u" => {
                let n = self.word()?.to_string();
                let op = UN_NAMES.iter().find(|x| x.0 == n).ok_or("bad unary op")?.1;
                K::Un(op, Box::new(self.node()?))
            }
            "b" => {
                let n = self.word()?.to_string();
                let op = BIN_NAMES
                    .iter()
                    .find(|x| x.0 == n)
                    .ok_or("bad binary op")?
                    .1;
                let a = self.node()?;
                let b = self.node()?;
                K::Bin(op, Box::new(a), Box::new(b))
            }
            "q" => {
                let c = self.node()?;
                let a = self.node()?;
                let b = self.node()?;
                K::Cond(Box::new(c), Box::new(a), Box::new(b))
            }
            "x" => K::Cast(Box::new(self.node()?)),
            "l" => {
                let a = self.node()?;
                let lo = self.node()?;
                K::Sel(Box::new(a), Box::new(lo))
            }
            "k" => {
                let n = self.num()? as usize;
                let mut v = Vec::new();
                for _ in 0..n {
                    v.push(self.node()?);
                }
                K::Cat(v)
            }
            "r" => {
                let c = self.num()? as u32;
                K::Rep(c, Box::new(self.node()?))
            }
            "i" => {
                let a = self.node()?;
                let n = self.num()? as usize;
                let mut items = Vec::new();
                for _ in 0..n {
                    items.push(match self.word()? {
                        "e" => Item::Val(self.node()?),
                        _ => {
                            let l = self.node()?;
                            let h = self.node()?;
                            Item::Range(l, h)
                        }
                    });
                }
                K::Inside(Box::new(a), items)
            }
            "f" => {
                let n = self.word()?.to_string();
                let f = match n.as_str() {
                    "ones" => Fun::CountOnes,
                    "onehot" => Fun::OneHot,
                    "onehot0" => Fun::OneHot0,
                    "clog2" => Fun::Clog2,
                    _ => return Err("bad function".into()),
                };
                K::Fun(f, Box::new(self.node()?))
            }
            t => return Err(format!("bad node tag {t}")),
        };
        Ok(Node { w, s, k })
    }
}

// ---------------------------------------------------------------------------------------------
// Exact evaluation.
// ---------------------------------------------------------------------------------------------

fn apply_un(op: Un, a: Val, aw: u32, n: &Node) -> Val {
    let ub = ubits(a, aw);
    let full = if aw >= 128 {
        u128::MAX
    } else {
        (1u128 << aw) - 1
    };
    let r = match op {
        Un::Neg => wrap(a.wrapping_neg(), n.w, n.s),
        Un::BNot => wrap(!a, n.w, n.s),
        Un::LNot => Val::from(a == 0),
        Un::RAnd => Val::from(ub == full),
        Un::ROr => Val::from(ub != 0),
        Un::RXor => Val::from(ub.count_ones() & 1 == 1),
        Un::RNand => Val::from(ub != full),
        Un::RNor => Val::from(ub == 0),
        Un::RXnor => Val::from(ub.count_ones() & 1 == 0),
    };
    r
}

fn apply_bin(op: Bin, a: Val, b: Val, aw: u32, as_: bool, n: &Node) -> Val {
    let r = match op {
        Bin::Add => a.wrapping_add(b),
        Bin::Sub => a.wrapping_sub(b),
        Bin::Mul => a.wrapping_mul(b),
        Bin::Div => {
            if b == 0 {
                0
            } else {
                a.wrapping_div(b)
            }
        }
        Bin::Mod => {
            if b == 0 {
                0
            } else {
                a.wrapping_rem(b)
            }
        }
        Bin::And => a & b,
        Bin::Or => a | b,
        Bin::Xor => a ^ b,
        Bin::Xnor => !(a ^ b),
        Bin::Eq => return Val::from(a == b),
        Bin::Ne => return Val::from(a != b),
        Bin::Lt => return Val::from(a < b),
        Bin::Le => return Val::from(a <= b),
        Bin::Gt => return Val::from(a > b),
        Bin::Ge => return Val::from(a >= b),
        Bin::LAnd => return Val::from(a != 0 && b != 0),
        Bin::LOr => return Val::from(a != 0 || b != 0),
        Bin::Impl => return Val::from(a == 0 || b != 0),
        Bin::Equiv => return Val::from((a != 0) == (b != 0)),
        Bin::Shl => {
            let k = b as u128;
            if k >= 127 { 0 } else { a << k as u32 }
        }
        Bin::Shr => {
            let k = b as u128;
            if k >= 127 {
                0
            } else {
                (ubits(a, aw) >> k as u32) as i128
            }
        }
        Bin::AShr => {
            let k = (b as u128).min(126) as u32;
            if as_ {
                a >> k
            } else {
                (ubits(a, aw) >> k) as i128
            }
        }
        Bin::Pow => {
            if b < 0 {
                match a {
                    1 => 1,
                    -1 => {
                        if b & 1 == 0 {
                            1
                        } else {
                            -1
                        }
                    }
                    _ => 0,
                }
            } else {
                let mut r: Val = 1;
                let mut i = 0;
                while i < b.min(256) {
                    r = r.wrapping_mul(a);
                    i += 1;
                }
                r
            }
        }
    };
    wrap(r, n.w, n.s)
}

fn apply_fun(f: Fun, a: Val, aw: u32) -> Val {
    let ub = ubits(a, aw);
    match f {
        Fun::CountOnes => Val::from(ub.count_ones()),
        Fun::OneHot => Val::from(ub.count_ones() == 1),
        Fun::OneHot0 => Val::from(ub.count_ones() <= 1),
        Fun::Clog2 => {
            if ub <= 1 {
                0
            } else {
                Val::from(128 - (ub - 1).leading_zeros())
            }
        }
    }
}

/// Exact value of `n` under the full assignment `vals`.
pub fn eval(n: &Node, vals: &[Val]) -> Val {
    match &n.k {
        K::Const(v) => *v,
        K::Var(i) => vals[*i as usize],
        K::Arg(_) => 0,
        K::Un(op, a) => apply_un(*op, eval(a, vals), a.w, n),
        K::Bin(op, a, b) => {
            // Short-circuit like the language does (no observable difference for pure values).
            apply_bin(*op, eval(a, vals), eval(b, vals), a.w, a.s, n)
        }
        K::Cond(c, a, b) => {
            if eval(c, vals) != 0 {
                wrap(eval(a, vals), n.w, n.s)
            } else {
                wrap(eval(b, vals), n.w, n.s)
            }
        }
        K::Cast(a) => wrap(eval(a, vals), n.w, n.s),
        K::Sel(a, lo) => {
            let l = eval(lo, vals);
            let u = ubits(eval(a, vals), a.w);
            let r = if !(0..128).contains(&l) {
                0
            } else {
                u >> l as u32
            };
            wrap(ubits(r as i128, n.w) as i128, n.w, n.s)
        }
        K::Cat(v) => {
            let mut acc: u128 = 0;
            for x in v {
                acc = (acc << x.w) | ubits(eval(x, vals), x.w);
            }
            wrap(acc as i128, n.w, n.s)
        }
        K::Rep(c, a) => {
            let e = ubits(eval(a, vals), a.w);
            let mut acc: u128 = 0;
            for _ in 0..*c {
                acc = (acc << a.w) | e;
            }
            wrap(acc as i128, n.w, n.s)
        }
        K::Inside(a, items) => {
            let x = eval(a, vals);
            Val::from(items.iter().any(|it| match it {
                Item::Val(v) => eval(v, vals) == x,
                Item::Range(l, h) => eval(l, vals) <= x && x <= eval(h, vals),
            }))
        }
        K::Fun(f, a) => apply_fun(*f, eval(a, vals), a.w),
    }
}

// ---------------------------------------------------------------------------------------------
// Domains.
// ---------------------------------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug)]
struct Dom(Vec<(Val, Val)>);

impl Dom {
    fn range(lo: Val, hi: Val) -> Dom {
        Dom(if lo <= hi { vec![(lo, hi)] } else { vec![] })
    }
    fn single(v: Val) -> Dom {
        Dom(vec![(v, v)])
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn lo(&self) -> Val {
        self.0[0].0
    }
    fn hi(&self) -> Val {
        self.0[self.0.len() - 1].1
    }
    fn size(&self) -> u128 {
        self.0
            .iter()
            .fold(0u128, |a, (l, h)| a.saturating_add((h - l) as u128 + 1))
    }
    fn is_single(&self) -> Option<Val> {
        (self.0.len() == 1 && self.0[0].0 == self.0[0].1).then(|| self.0[0].0)
    }
    fn intersect(&mut self, lo: Val, hi: Val) {
        let mut out = Vec::with_capacity(self.0.len());
        for &(l, h) in &self.0 {
            let (l2, h2) = (l.max(lo), h.min(hi));
            if l2 <= h2 {
                out.push((l2, h2));
            }
        }
        self.0 = out;
    }
    fn intersect_dom(&mut self, o: &Dom) {
        let mut out = Vec::new();
        for &(l, h) in &self.0 {
            for &(l2, h2) in &o.0 {
                let (a, b) = (l.max(l2), h.min(h2));
                if a <= b {
                    out.push((a, b));
                }
            }
        }
        self.0 = out;
    }
    fn remove(&mut self, lo: Val, hi: Val) {
        let mut out = Vec::with_capacity(self.0.len() + 1);
        for &(l, h) in &self.0 {
            if h < lo || l > hi {
                out.push((l, h));
                continue;
            }
            if l < lo {
                out.push((l, lo - 1));
            }
            if h > hi {
                out.push((hi + 1, h));
            }
        }
        self.0 = out;
    }
    fn nth(&self, mut k: u128) -> Val {
        for &(l, h) in &self.0 {
            let n = (h - l) as u128 + 1;
            if k < n {
                return l + k as i128;
            }
            k -= n;
        }
        self.hi()
    }
    /// The first `k` values and the rest.
    fn split_at(&self, k: u128) -> (Dom, Dom) {
        let mut a = Vec::new();
        let mut b = Vec::new();
        let mut left = k;
        for &(l, h) in &self.0 {
            let n = (h - l) as u128 + 1;
            if left >= n {
                a.push((l, h));
                left -= n;
            } else if left == 0 {
                b.push((l, h));
            } else {
                a.push((l, l + left as i128 - 1));
                b.push((l + left as i128, h));
                left = 0;
            }
        }
        (Dom(a), Dom(b))
    }
}

// ---------------------------------------------------------------------------------------------
// Intervals.
// ---------------------------------------------------------------------------------------------

type Iv = (Val, Val);

fn clampv(v: Val) -> Val {
    v.clamp(-BIG, BIG)
}

fn tri(iv: Iv) -> Option<bool> {
    if iv.0 == 0 && iv.1 == 0 {
        Some(false)
    } else if iv.0 > 0 || iv.1 < 0 {
        Some(true)
    } else {
        None
    }
}

fn full_iv(n: &Node) -> Iv {
    if n.is_boolean() {
        (0, 1)
    } else {
        bounds(n.w, n.s)
    }
}

fn mul_iv(a: Iv, b: Iv) -> Option<Iv> {
    let c = [
        a.0.checked_mul(b.0)?,
        a.0.checked_mul(b.1)?,
        a.1.checked_mul(b.0)?,
        a.1.checked_mul(b.1)?,
    ];
    Some((*c.iter().min()?, *c.iter().max()?))
}

fn fits(iv: Iv, w: u32, s: bool) -> bool {
    let (lo, hi) = bounds(w, s);
    iv.0 >= lo && iv.1 <= hi
}

fn pow2_mask(v: Val) -> Val {
    // The smallest 2^k - 1 >= v (v >= 0).
    if v <= 0 {
        0
    } else {
        ((1u128 << (128 - (v as u128).leading_zeros())) - 1).min(BIG as u128) as i128
    }
}

fn div_floor(a: Val, b: Val) -> Val {
    let q = a / b;
    if (a % b != 0) && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}
fn div_ceil(a: Val, b: Val) -> Val {
    let q = a / b;
    if (a % b != 0) && ((a < 0) == (b < 0)) {
        q + 1
    } else {
        q
    }
}

struct Rev<'a> {
    doms: &'a mut Vec<Dom>,
    changed: &'a mut Vec<usize>,
}

impl Rev<'_> {
    fn note(&mut self, i: usize, before: &Dom) -> Result<(), ()> {
        if self.doms[i].is_empty() {
            return Err(());
        }
        if self.doms[i] != *before {
            self.changed.push(i);
        }
        Ok(())
    }
    fn narrow(&mut self, i: usize, lo: Val, hi: Val) -> Result<(), ()> {
        let before = self.doms[i].clone();
        self.doms[i].intersect(lo, hi);
        self.note(i, &before)
    }
    fn restrict(&mut self, i: usize, d: &Dom) -> Result<(), ()> {
        let before = self.doms[i].clone();
        self.doms[i].intersect_dom(d);
        self.note(i, &before)
    }
    fn remove(&mut self, i: usize, lo: Val, hi: Val) -> Result<(), ()> {
        let before = self.doms[i].clone();
        self.doms[i].remove(lo, hi);
        self.note(i, &before)
    }
}

/// `Some(var)` when `n` is a variable behind value-preserving casts.
fn peel_var(n: &Node, doms: &[Dom]) -> Option<usize> {
    match &n.k {
        K::Var(i) => Some(*i as usize),
        K::Cast(a) => {
            let inner = peel_var(a, doms)?;
            let d = &doms[inner];
            if d.is_empty() {
                return None;
            }
            fits((d.lo(), d.hi()), n.w, n.s).then_some(inner)
        }
        _ => None,
    }
}

fn fwd(n: &Node, doms: &[Dom]) -> Iv {
    let r = match &n.k {
        K::Const(v) => (*v, *v),
        K::Var(i) => {
            let d = &doms[*i as usize];
            if d.is_empty() {
                (0, -1)
            } else {
                (d.lo(), d.hi())
            }
        }
        K::Arg(_) => full_iv(n),
        K::Un(op, a) => {
            let ai = fwd(a, doms);
            if ai.0 > ai.1 {
                return (0, -1);
            }
            if ai.0 == ai.1 {
                let v = apply_un(*op, ai.0, a.w, n);
                return (v, v);
            }
            match op {
                Un::Neg => {
                    let iv = (-ai.1, -ai.0);
                    if fits(iv, n.w, n.s) { iv } else { full_iv(n) }
                }
                Un::BNot => {
                    let iv = if n.s {
                        (-ai.1 - 1, -ai.0 - 1)
                    } else {
                        let m = bounds(n.w, false).1;
                        (m - ai.1, m - ai.0)
                    };
                    if fits(iv, n.w, n.s) { iv } else { full_iv(n) }
                }
                Un::LNot => match tri(ai) {
                    Some(t) => {
                        let v = Val::from(!t);
                        (v, v)
                    }
                    None => (0, 1),
                },
                _ => (0, 1),
            }
        }
        K::Bin(op, a, b) => {
            let ai = fwd(a, doms);
            let bi = fwd(b, doms);
            if ai.0 > ai.1 || bi.0 > bi.1 {
                return (0, -1);
            }
            if ai.0 == ai.1 && bi.0 == bi.1 {
                let v = apply_bin(*op, ai.0, bi.0, a.w, a.s, n);
                return (v, v);
            }
            fwd_bin(*op, ai, bi, a, n)
        }
        K::Cond(c, a, b) => {
            let ci = fwd(c, doms);
            match tri(ci) {
                Some(true) => cast_iv(fwd(a, doms), n),
                Some(false) => cast_iv(fwd(b, doms), n),
                None => {
                    let (x, y) = (cast_iv(fwd(a, doms), n), cast_iv(fwd(b, doms), n));
                    (x.0.min(y.0), x.1.max(y.1))
                }
            }
        }
        K::Cast(a) => {
            let ai = fwd(a, doms);
            if ai.0 > ai.1 {
                return (0, -1);
            }
            cast_iv(ai, n)
        }
        K::Sel(a, lo) => {
            let (ai, li) = (fwd(a, doms), fwd(lo, doms));
            if ai.0 > ai.1 || li.0 > li.1 {
                return (0, -1);
            }
            if ai.0 == ai.1 && li.0 == li.1 {
                let u = ubits(ai.0, a.w);
                let r = if li.0 < 0 || li.0 >= 128 {
                    0
                } else {
                    u >> li.0 as u32
                };
                let v = wrap(ubits(r as i128, n.w) as i128, n.w, n.s);
                return (v, v);
            }
            full_iv(n)
        }
        K::Cat(v) => {
            let mut all = true;
            let mut acc: u128 = 0;
            for x in v {
                let xi = fwd(x, doms);
                if xi.0 > xi.1 {
                    return (0, -1);
                }
                if xi.0 != xi.1 {
                    all = false;
                    break;
                }
                acc = (acc << x.w) | ubits(xi.0, x.w);
            }
            if all {
                let v = wrap(acc as i128, n.w, n.s);
                (v, v)
            } else {
                full_iv(n)
            }
        }
        K::Rep(c, a) => {
            let ai = fwd(a, doms);
            if ai.0 > ai.1 {
                return (0, -1);
            }
            if ai.0 == ai.1 {
                let e = ubits(ai.0, a.w);
                let mut acc: u128 = 0;
                for _ in 0..*c {
                    acc = (acc << a.w) | e;
                }
                let v = wrap(acc as i128, n.w, n.s);
                (v, v)
            } else {
                full_iv(n)
            }
        }
        K::Inside(a, items) => {
            let ai = fwd(a, doms);
            if ai.0 > ai.1 {
                return (0, -1);
            }
            if let Some(u) = const_items(items, doms) {
                let mut d = Dom::range(ai.0, ai.1);
                if let Some(v) = peel_var(a, doms) {
                    d = doms[v].clone();
                }
                let mut inter = d.clone();
                inter.intersect_dom(&u);
                if inter.is_empty() {
                    return (0, 0);
                }
                if inter.size() == d.size() {
                    return (1, 1);
                }
            }
            (0, 1)
        }
        K::Fun(f, a) => {
            let ai = fwd(a, doms);
            if ai.0 > ai.1 {
                return (0, -1);
            }
            if ai.0 == ai.1 {
                let v = apply_fun(*f, ai.0, a.w);
                return (v, v);
            }
            match f {
                Fun::CountOnes | Fun::Clog2 => (0, Val::from(a.w.min(MAXW))),
                _ => (0, 1),
            }
        }
    };
    r
}

fn cast_iv(iv: Iv, n: &Node) -> Iv {
    if iv.0 > iv.1 {
        return iv;
    }
    if fits(iv, n.w, n.s) {
        return iv;
    }
    let (lo, hi) = bounds(n.w, n.s);
    if hi - lo < iv.1 - iv.0 {
        return (lo, hi);
    }
    let (a, b) = (wrap(iv.0, n.w, n.s), wrap(iv.1, n.w, n.s));
    if a <= b && b - a == iv.1 - iv.0 {
        (a, b)
    } else {
        (lo, hi)
    }
}

fn fwd_bin(op: Bin, a: Iv, b: Iv, an: &Node, n: &Node) -> Iv {
    let nb = bounds(n.w, n.s);
    let chk = |iv: Iv| if fits(iv, n.w, n.s) { iv } else { nb };
    match op {
        Bin::Add => chk((clampv(a.0 + b.0), clampv(a.1 + b.1))),
        Bin::Sub => chk((clampv(a.0 - b.1), clampv(a.1 - b.0))),
        Bin::Mul => mul_iv(a, b).map_or(nb, chk),
        Bin::Div => {
            if b.0 <= 0 && b.1 >= 0 {
                nb
            } else {
                let c = [a.0 / b.0, a.0 / b.1, a.1 / b.0, a.1 / b.1];
                chk((*c.iter().min().unwrap(), *c.iter().max().unwrap()))
            }
        }
        Bin::Mod => {
            if a.0 >= 0 && b.0 > 0 {
                (0, a.1.min(b.1 - 1))
            } else {
                nb
            }
        }
        Bin::And => {
            if a.0 >= 0 && b.0 >= 0 {
                (0, a.1.min(b.1))
            } else {
                nb
            }
        }
        Bin::Or | Bin::Xor => {
            if a.0 >= 0 && b.0 >= 0 {
                let hi = pow2_mask(a.1.max(b.1));
                (if op == Bin::Or { a.0.max(b.0) } else { 0 }, hi.min(nb.1))
            } else {
                nb
            }
        }
        Bin::Xnor => nb,
        Bin::Shl => {
            if b.0 == b.1 && (0..100).contains(&b.0) {
                let k = b.0 as u32;
                a.1.checked_mul(1i128 << k)
                    .and_then(|hi| a.0.checked_mul(1i128 << k).map(|lo| chk((lo, hi))))
                    .unwrap_or(nb)
            } else {
                nb
            }
        }
        Bin::Shr => {
            if a.0 >= 0 && b.0 >= 0 && b.1 < 127 {
                (a.0 >> b.1, a.1 >> b.0)
            } else {
                nb
            }
        }
        Bin::AShr => {
            if b.0 >= 0 && b.1 < 127 && (an.s || a.0 >= 0) {
                (a.0 >> b.1.min(126), a.1 >> b.0)
            } else {
                nb
            }
        }
        Bin::Pow => nb,
        Bin::Eq => {
            if a.1 < b.0 || b.1 < a.0 {
                (0, 0)
            } else {
                (0, 1)
            }
        }
        Bin::Ne => {
            if a.1 < b.0 || b.1 < a.0 {
                (1, 1)
            } else {
                (0, 1)
            }
        }
        Bin::Lt => {
            if a.1 < b.0 {
                (1, 1)
            } else if a.0 >= b.1 {
                (0, 0)
            } else {
                (0, 1)
            }
        }
        Bin::Le => {
            if a.1 <= b.0 {
                (1, 1)
            } else if a.0 > b.1 {
                (0, 0)
            } else {
                (0, 1)
            }
        }
        Bin::Gt => {
            if a.0 > b.1 {
                (1, 1)
            } else if a.1 <= b.0 {
                (0, 0)
            } else {
                (0, 1)
            }
        }
        Bin::Ge => {
            if a.0 >= b.1 {
                (1, 1)
            } else if a.1 < b.0 {
                (0, 0)
            } else {
                (0, 1)
            }
        }
        Bin::LAnd => match (tri(a), tri(b)) {
            (Some(false), _) | (_, Some(false)) => (0, 0),
            (Some(true), Some(true)) => (1, 1),
            _ => (0, 1),
        },
        Bin::LOr => match (tri(a), tri(b)) {
            (Some(true), _) | (_, Some(true)) => (1, 1),
            (Some(false), Some(false)) => (0, 0),
            _ => (0, 1),
        },
        Bin::Impl => match (tri(a), tri(b)) {
            (Some(false), _) | (_, Some(true)) => (1, 1),
            (Some(true), Some(false)) => (0, 0),
            _ => (0, 1),
        },
        Bin::Equiv => match (tri(a), tri(b)) {
            (Some(x), Some(y)) => {
                let v = Val::from(x == y);
                (v, v)
            }
            _ => (0, 1),
        },
    }
}

/// The union of constant `inside` items (`None` when one is not a constant yet).
fn const_items(items: &[Item], doms: &[Dom]) -> Option<Dom> {
    let mut out: Vec<(Val, Val)> = Vec::new();
    for it in items {
        match it {
            Item::Val(v) => {
                let iv = fwd(v, doms);
                if iv.0 != iv.1 {
                    return None;
                }
                out.push((iv.0, iv.0));
            }
            Item::Range(l, h) => {
                let (li, hi) = (fwd(l, doms), fwd(h, doms));
                if li.0 != li.1 || hi.0 != hi.1 {
                    return None;
                }
                if li.0 <= hi.0 {
                    out.push((li.0, hi.0));
                }
            }
        }
    }
    out.sort_unstable();
    let mut merged: Vec<(Val, Val)> = Vec::new();
    for (l, h) in out {
        if let Some(last) = merged.last_mut()
            && l <= last.1.saturating_add(1)
        {
            last.1 = last.1.max(h);
            continue;
        }
        merged.push((l, h));
    }
    Some(Dom(merged))
}

fn bwd(n: &Node, tlo: Val, thi: Val, rv: &mut Rev) -> Result<(), ()> {
    let (flo, fhi) = fwd(n, rv.doms);
    if flo > fhi {
        return Err(());
    }
    let (lo, hi) = (tlo.max(flo), thi.min(fhi));
    if lo > hi {
        return Err(());
    }
    match &n.k {
        K::Const(_) | K::Arg(_) => Ok(()),
        K::Var(i) => rv.narrow(*i as usize, lo, hi),
        K::Cast(a) => {
            let ai = fwd(a, rv.doms);
            if fits(ai, n.w, n.s) {
                bwd(a, lo, hi, rv)
            } else {
                Ok(())
            }
        }
        K::Un(op, a) => match op {
            Un::Neg => {
                if fits((-fhi.max(hi), -flo), a.w, a.s) {
                    bwd(a, -hi, -lo, rv)
                } else {
                    Ok(())
                }
            }
            Un::BNot => {
                if n.s {
                    bwd(a, -hi - 1, -lo - 1, rv)
                } else {
                    let m = bounds(n.w, false).1;
                    bwd(a, m - hi, m - lo, rv)
                }
            }
            Un::LNot => {
                if lo >= 1 {
                    bwd_truth(a, false, rv)
                } else if hi <= 0 {
                    bwd_truth(a, true, rv)
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        },
        K::Bin(op, a, b) => bwd_bin(*op, a, b, n, lo, hi, rv),
        K::Cond(c, a, b) => {
            let ci = fwd(c, rv.doms);
            match tri(ci) {
                Some(true) => bwd(a, lo, hi, rv),
                Some(false) => bwd(b, lo, hi, rv),
                None => {
                    let (ai, bi) = (fwd(a, rv.doms), fwd(b, rv.doms));
                    let a_ok = ai.1 >= lo && ai.0 <= hi;
                    let b_ok = bi.1 >= lo && bi.0 <= hi;
                    match (a_ok, b_ok) {
                        (false, false) => Err(()),
                        (true, false) => {
                            bwd_truth(c, true, rv)?;
                            bwd(a, lo, hi, rv)
                        }
                        (false, true) => {
                            bwd_truth(c, false, rv)?;
                            bwd(b, lo, hi, rv)
                        }
                        _ => Ok(()),
                    }
                }
            }
        }
        K::Inside(a, items) => {
            let Some(u) = const_items(items, rv.doms) else {
                return Ok(());
            };
            if lo >= 1 {
                match peel_var(a, rv.doms) {
                    Some(v) => rv.restrict(v, &u),
                    None => {
                        if u.is_empty() {
                            Err(())
                        } else {
                            bwd(a, u.lo(), u.hi(), rv)
                        }
                    }
                }
            } else if hi <= 0 {
                match peel_var(a, rv.doms) {
                    Some(v) => {
                        let before = rv.doms[v].clone();
                        for &(l, h) in &u.0 {
                            rv.doms[v].remove(l, h);
                        }
                        rv.note(v, &before)
                    }
                    None => Ok(()),
                }
            } else {
                Ok(())
            }
        }
        K::Sel(a, l) => {
            // `x[lo +: w] == c` with constant `lo`: x lies in the ranges that carry `c` there.
            let li = fwd(l, rv.doms);
            if li.0 != li.1 || lo != hi || li.0 < 0 {
                return Ok(());
            }
            let Some(v) = peel_var(a, rv.doms) else {
                return Ok(());
            };
            let (lsb, c) = (li.0 as u32, lo);
            let top = a.w.min(MAXW);
            if lsb + n.w > top || a.s {
                return Ok(());
            }
            let hi_bits = top - lsb - n.w;
            if hi_bits > 12 {
                return Ok(());
            }
            let mut d = Vec::new();
            for h in 0..(1u128 << hi_bits) {
                let base = ((h << n.w) | (c as u128 & ((1u128 << n.w) - 1))) << lsb;
                d.push((base as i128, (base | ((1u128 << lsb) - 1)) as i128));
            }
            rv.restrict(v, &Dom(d))
        }
        K::Cat(_) | K::Rep(..) | K::Fun(..) => Ok(()),
    }
}

/// Push "`n` is nonzero" (`truth`) or "`n` is zero" into the operands.
fn bwd_truth(n: &Node, truth: bool, rv: &mut Rev) -> Result<(), ()> {
    if !truth {
        return bwd(n, 0, 0, rv);
    }
    if n.is_boolean() {
        return bwd(n, 1, 1, rv);
    }
    if let Some(v) = peel_var(n, rv.doms) {
        return rv.remove(v, 0, 0);
    }
    let (lo, hi) = fwd(n, rv.doms);
    if lo == 0 {
        bwd(n, 1, hi, rv)
    } else if hi == 0 {
        bwd(n, lo, -1, rv)
    } else if lo > 0 || hi < 0 {
        Ok(())
    } else {
        Ok(())
    }
}

fn bwd_bin(
    op: Bin,
    a: &Node,
    b: &Node,
    n: &Node,
    lo: Val,
    hi: Val,
    rv: &mut Rev,
) -> Result<(), ()> {
    let must_true = lo >= 1;
    let must_false = hi <= 0;
    let (ai, bi) = (fwd(a, rv.doms), fwd(b, rv.doms));
    match op {
        Bin::Add | Bin::Sub | Bin::Mul => {
            let exact = match op {
                Bin::Add => fits((clampv(ai.0 + bi.0), clampv(ai.1 + bi.1)), n.w, n.s),
                Bin::Sub => fits((clampv(ai.0 - bi.1), clampv(ai.1 - bi.0)), n.w, n.s),
                _ => mul_iv(ai, bi).is_some_and(|iv| fits(iv, n.w, n.s)),
            };
            if !exact {
                return Ok(());
            }
            match op {
                Bin::Add => {
                    bwd(a, clampv(lo - bi.1), clampv(hi - bi.0), rv)?;
                    let ai = fwd(a, rv.doms);
                    bwd(b, clampv(lo - ai.1), clampv(hi - ai.0), rv)
                }
                Bin::Sub => {
                    bwd(a, clampv(lo + bi.0), clampv(hi + bi.1), rv)?;
                    let ai = fwd(a, rv.doms);
                    bwd(b, clampv(ai.0 - hi), clampv(ai.1 - lo), rv)
                }
                _ => {
                    // Multiplication by a constant, or of non-negative operands.
                    let by_const =
                        |x: &Node, k: Val, t: (Val, Val), rv: &mut Rev| -> Result<(), ()> {
                            if k == 0 {
                                return Ok(());
                            }
                            let (l, h) = if k > 0 {
                                (div_ceil(t.0, k), div_floor(t.1, k))
                            } else {
                                (div_ceil(t.1, k), div_floor(t.0, k))
                            };
                            bwd(x, l, h, rv)
                        };
                    if bi.0 == bi.1 {
                        by_const(a, bi.0, (lo, hi), rv)
                    } else if ai.0 == ai.1 {
                        by_const(b, ai.0, (lo, hi), rv)
                    } else if ai.0 >= 0 && bi.0 > 0 && ai.1 >= 0 && bi.1 > 0 {
                        bwd(a, div_ceil(lo, bi.1).max(0), div_floor(hi, bi.0), rv)?;
                        let ai = fwd(a, rv.doms);
                        if ai.0 > 0 {
                            bwd(b, div_ceil(lo, ai.1.max(1)).max(0), div_floor(hi, ai.0), rv)?;
                        }
                        Ok(())
                    } else {
                        Ok(())
                    }
                }
            }
        }
        Bin::Eq | Bin::Ne => {
            let eq = (op == Bin::Eq) == must_true;
            if !must_true && !must_false {
                return Ok(());
            }
            if eq {
                // a == b: both lie in the intersection of the hulls (and of the domains).
                let (l, h) = (ai.0.max(bi.0), ai.1.min(bi.1));
                if l > h {
                    return Err(());
                }
                if let (Some(x), Some(y)) = (peel_var(a, rv.doms), peel_var(b, rv.doms)) {
                    let d = rv.doms[y].clone();
                    rv.restrict(x, &d)?;
                    let d = rv.doms[x].clone();
                    return rv.restrict(y, &d);
                }
                bwd(a, l, h, rv)?;
                let (l, h) = fwd(a, rv.doms);
                bwd(b, l, h, rv)?;
                // a Var side against a constant with a hole-y domain keeps exactness
                Ok(())
            } else {
                // a != b: a value fixed on one side is removed from the other.
                if ai.0 == ai.1
                    && let Some(y) = peel_var(b, rv.doms)
                {
                    rv.remove(y, ai.0, ai.0)?;
                }
                let bi = fwd(b, rv.doms);
                if bi.0 == bi.1
                    && let Some(x) = peel_var(a, rv.doms)
                {
                    rv.remove(x, bi.0, bi.0)?;
                }
                let (ai, bi) = (fwd(a, rv.doms), fwd(b, rv.doms));
                if ai.0 == ai.1 && bi.0 == bi.1 && ai.0 == bi.0 {
                    return Err(());
                }
                Ok(())
            }
        }
        Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge => {
            if !must_true && !must_false {
                return Ok(());
            }
            // Normalise to `a OP b` with OP in {<, <=}.
            let (x, y, strict) = match (op, must_true) {
                (Bin::Lt, true) | (Bin::Ge, false) => (a, b, true),
                (Bin::Le, true) | (Bin::Gt, false) => (a, b, false),
                (Bin::Gt, true) | (Bin::Le, false) => (b, a, true),
                _ => (b, a, false),
            };
            let d = Val::from(strict);
            let (xi, yi) = (fwd(x, rv.doms), fwd(y, rv.doms));
            bwd(x, -BIG, clampv(yi.1 - d), rv)?;
            bwd(y, clampv(xi.0 + d), BIG, rv)?;
            let xi = fwd(x, rv.doms);
            bwd(y, clampv(xi.0 + d), BIG, rv)
        }
        Bin::LAnd => {
            if must_true {
                bwd_truth(a, true, rv)?;
                bwd_truth(b, true, rv)
            } else if must_false {
                if tri(ai) == Some(true) {
                    bwd_truth(b, false, rv)
                } else if tri(bi) == Some(true) {
                    bwd_truth(a, false, rv)
                } else {
                    Ok(())
                }
            } else {
                Ok(())
            }
        }
        Bin::LOr => {
            if must_false {
                bwd_truth(a, false, rv)?;
                bwd_truth(b, false, rv)
            } else if must_true {
                if tri(ai) == Some(false) {
                    bwd_truth(b, true, rv)
                } else if tri(bi) == Some(false) {
                    bwd_truth(a, true, rv)
                } else {
                    Ok(())
                }
            } else {
                Ok(())
            }
        }
        Bin::Impl => {
            // a -> b  ==  !a || b
            if must_true {
                if tri(ai) == Some(true) {
                    bwd_truth(b, true, rv)
                } else if tri(bi) == Some(false) {
                    bwd_truth(a, false, rv)
                } else {
                    Ok(())
                }
            } else if must_false {
                bwd_truth(a, true, rv)?;
                bwd_truth(b, false, rv)
            } else {
                Ok(())
            }
        }
        Bin::Equiv => {
            if must_true {
                if let Some(t) = tri(ai) {
                    bwd_truth(b, t, rv)
                } else if let Some(t) = tri(bi) {
                    bwd_truth(a, t, rv)
                } else {
                    Ok(())
                }
            } else if must_false {
                if let Some(t) = tri(ai) {
                    bwd_truth(b, !t, rv)
                } else if let Some(t) = tri(bi) {
                    bwd_truth(a, !t, rv)
                } else {
                    Ok(())
                }
            } else {
                Ok(())
            }
        }
        Bin::Shl => {
            // x << k == x * 2^k when it cannot overflow.
            if bi.0 == bi.1 && (0..100).contains(&bi.0) && fits(ai, n.w, n.s) {
                let m = 1i128 << bi.0 as u32;
                if ai
                    .1
                    .checked_mul(m)
                    .is_some_and(|v| fits((ai.0 * m, v), n.w, n.s))
                {
                    return bwd(a, div_ceil(lo, m), div_floor(hi, m), rv);
                }
            }
            Ok(())
        }
        Bin::Shr | Bin::AShr => {
            if bi.0 == bi.1 && (0..100).contains(&bi.0) && ai.0 >= 0 {
                let m = 1i128 << bi.0 as u32;
                return bwd(
                    a,
                    lo.saturating_mul(m),
                    hi.saturating_mul(m).saturating_add(m - 1),
                    rv,
                );
            }
            Ok(())
        }
        Bin::Div | Bin::Mod | Bin::And | Bin::Or | Bin::Xor | Bin::Xnor | Bin::Pow => Ok(()),
    }
}

// ---------------------------------------------------------------------------------------------
// The resolved problem.
// ---------------------------------------------------------------------------------------------

/// A source of random 64-bit words.
pub trait Rng64 {
    fn next64(&mut self) -> u64;
}
impl Rng64 for VlRng {
    fn next64(&mut self) -> u64 {
        self.rand64()
    }
}
struct Fixed(u64);
impl Rng64 for Fixed {
    fn next64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn below(rng: &mut dyn Rng64, n: u128) -> u128 {
    if n <= 1 {
        return 0;
    }
    if n <= u128::from(u64::MAX) {
        u128::from(rng.next64()) % n
    } else {
        ((u128::from(rng.next64()) << 64) | u128::from(rng.next64())) % n
    }
}

struct VarInfo {
    w: u32,
    s: bool,
    /// Random (not state).
    active: bool,
    randc: bool,
    /// The value it holds when it is state.
    cur: Val,
    wide: bool,
}

struct DistInfo {
    var: usize,
    guard: Option<Node>,
    /// `(lo, hi, weight per value)`.
    items: Vec<(Val, Val, f64)>,
}

struct Prob {
    vars: Vec<VarInfo>,
    hard: Vec<Node>,
    /// `(priority, node, variables mentioned)`.
    softs: Vec<(u32, Node)>,
    dists: Vec<DistInfo>,
    level: Vec<i32>,
}

fn collect_vars(n: &Node, out: &mut Vec<u32>) {
    match &n.k {
        K::Var(i) => out.push(*i),
        K::Const(_) | K::Arg(_) => {}
        K::Un(_, a) | K::Cast(a) | K::Rep(_, a) | K::Fun(_, a) => collect_vars(a, out),
        K::Bin(_, a, b) | K::Sel(a, b) => {
            collect_vars(a, out);
            collect_vars(b, out);
        }
        K::Cond(a, b, c) => {
            collect_vars(a, out);
            collect_vars(b, out);
            collect_vars(c, out);
        }
        K::Cat(v) => v.iter().for_each(|x| collect_vars(x, out)),
        K::Inside(a, items) => {
            collect_vars(a, out);
            for it in items {
                match it {
                    Item::Val(v) => collect_vars(v, out),
                    Item::Range(l, h) => {
                        collect_vars(l, out);
                        collect_vars(h, out);
                    }
                }
            }
        }
    }
}

/// Replace arguments by constants and fold constant sub-trees.
fn resolve(n: &Node, args: &[Val]) -> Node {
    let b = |x: &Node| Box::new(resolve(x, args));
    let k = match &n.k {
        K::Const(v) => K::Const(*v),
        K::Var(i) => K::Var(*i),
        K::Arg(i) => K::Const(wrap(args.get(*i as usize).copied().unwrap_or(0), n.w, n.s)),
        K::Un(op, a) => K::Un(*op, b(a)),
        K::Bin(op, a, c) => K::Bin(*op, b(a), b(c)),
        K::Cond(c, a, d) => {
            let c = resolve(c, args);
            if let K::Const(v) = c.k {
                let pick = if v != 0 { a } else { d };
                let r = resolve(pick, args);
                return if r.w == n.w && r.s == n.s {
                    r
                } else {
                    Node::new(n.w, n.s, K::Cast(Box::new(r)))
                };
            }
            K::Cond(Box::new(c), b(a), b(d))
        }
        K::Cast(a) => K::Cast(b(a)),
        K::Sel(a, l) => K::Sel(b(a), b(l)),
        K::Cat(v) => K::Cat(v.iter().map(|x| resolve(x, args)).collect()),
        K::Rep(c, a) => K::Rep(*c, b(a)),
        K::Inside(a, items) => K::Inside(
            b(a),
            items
                .iter()
                .map(|it| match it {
                    Item::Val(v) => Item::Val(resolve(v, args)),
                    Item::Range(l, h) => Item::Range(resolve(l, args), resolve(h, args)),
                })
                .collect(),
        ),
        K::Fun(f, a) => K::Fun(*f, b(a)),
    };
    let r = Node::new(n.w, n.s, k);
    let mut vs = Vec::new();
    collect_vars(&r, &mut vs);
    if vs.is_empty() && !r.is_const() {
        let v = eval(&r, &[]);
        return Node::new(r.w, r.s, K::Const(v));
    }
    r
}

/// A problem that cannot be solved because a state-only constraint is false.
struct Unsat;

/// The outcome of a randomization.
pub struct Outcome {
    pub ok: bool,
    /// The value of every variable (the current one for state variables).
    pub vals: Vec<Val>,
    /// Random bits for variables wider than the solver handles (index into `vars`).
    pub wide: Vec<usize>,
    /// The new randc history of each variable (`(var, used values)`).
    pub randc: Vec<(u32, Vec<u64>)>,
    /// Failure: the labelled blocks (numbered across the programs) of an unsatisfiable core.
    pub core: Vec<usize>,
}

/// Everything the solver needs besides the program.
pub struct Input<'a> {
    pub progs: &'a [&'a Prog],
    /// The unpacked argument values of each program.
    pub args: &'a [Vec<Val>],
    /// The randc history `(variable, used values)`.
    pub randc: &'a [(u32, Vec<u64>)],
    /// Extra variables (declared by the later programs) are numbered after the earlier ones.
    pub nvars: usize,
    /// Blocks (numbered across the programs) to leave out.
    pub skip: &'a [bool],
}

impl Prob {
    fn build(inp: &Input<'_>) -> Result<Prob, Unsat> {
        // Variables of all programs in order.
        let mut vars: Vec<VarInfo> = Vec::new();
        let mut only: Option<Vec<u32>> = None;
        for (pi, p) in inp.progs.iter().enumerate() {
            for d in &p.vars {
                let args = &inp.args[pi];
                let cur = args.get(d.cur as usize).copied().unwrap_or(0);
                let mode_on = d
                    .mode
                    .is_none_or(|m| args.get(m as usize).copied().unwrap_or(1) != 0);
                vars.push(VarInfo {
                    w: d.w,
                    s: d.s,
                    active: mode_on,
                    randc: d.randc,
                    cur: wrap(cur, d.w, d.s),
                    wide: d.w > MAXW,
                });
            }
            if p.only.is_some() {
                only = p.only.clone();
            }
        }
        if let Some(o) = &only {
            for v in vars.iter_mut() {
                v.active = false;
            }
            for &i in o {
                if let Some(v) = vars.get_mut(i as usize) {
                    v.active = true;
                }
            }
        }
        let nv = vars.len();
        let mut hard: Vec<Node> = Vec::new();
        let mut softs: Vec<(u32, Node)> = Vec::new();
        let mut dists: Vec<DistInfo> = Vec::new();
        let mut orders: Vec<(Vec<u32>, Vec<u32>)> = Vec::new();
        let mut prio = 0u32;
        let mut bi = 0usize;
        for (pi, p) in inp.progs.iter().enumerate() {
            let args = &inp.args[pi];
            for blk in &p.blocks {
                bi += 1;
                if inp.skip.get(bi - 1).copied().unwrap_or(false) {
                    continue;
                }
                if let Some(en) = &blk.en {
                    let e = resolve(en, args);
                    if matches!(e.k, K::Const(0)) {
                        continue;
                    }
                }
                for c in &blk.cons {
                    match c {
                        Con::Hard(n) => {
                            let r = resolve(n, args);
                            match r.k {
                                K::Const(0) => return Err(Unsat),
                                K::Const(_) => {}
                                _ => hard.push(r),
                            }
                        }
                        Con::Soft(n) => {
                            prio += 1;
                            let r = resolve(n, args);
                            if !matches!(r.k, K::Const(_)) {
                                softs.push((prio, r));
                            } else if matches!(r.k, K::Const(0)) {
                                // a false constant soft constraint is simply dropped
                            }
                        }
                        Con::DisableSoft(v) => {
                            prio += 1;
                            let v = *v;
                            softs.retain(|(_, n)| {
                                let mut vs = Vec::new();
                                collect_vars(n, &mut vs);
                                !vs.contains(&v)
                            });
                        }
                        Con::Order(a, b) => orders.push((a.clone(), b.clone())),
                        Con::Dist { guard, x, items } => {
                            let x = resolve(x, args);
                            let guard = guard.as_ref().map(|g| resolve(g, args));
                            let mut ditems: Vec<(Val, Val, f64)> = Vec::new();
                            let mut inside: Vec<Item> = Vec::new();
                            for it in items {
                                let lo = resolve(&it.lo, args);
                                let hi = it.hi.as_ref().map(|h| resolve(h, args));
                                let w = resolve(&it.weight, args);
                                let K::Const(lov) = &lo.k else {
                                    continue;
                                };
                                // a weight that is itself random is taken as 1
                                let wv = &match &w.k {
                                    K::Const(v) => *v,
                                    _ => 1,
                                };
                                let hiv = match &hi {
                                    Some(h) => match h.k {
                                        K::Const(v) => v,
                                        _ => continue,
                                    },
                                    None => *lov,
                                };
                                if hiv < *lov || *wv <= 0 {
                                    continue;
                                }
                                let count = (hiv - *lov) as f64 + 1.0;
                                let pw = if it.per_range {
                                    *wv as f64 / count
                                } else {
                                    *wv as f64
                                };
                                ditems.push((*lov, hiv, pw));
                                inside.push(Item::Range(
                                    Node::konst(x.w, x.s, *lov),
                                    Node::konst(x.w, x.s, hiv),
                                ));
                            }
                            let member =
                                Node::new(1, false, K::Inside(Box::new(x.clone()), inside));
                            let cons = match &guard {
                                Some(g) => Node::bin(Bin::Impl, 1, false, g.clone(), member),
                                None => member,
                            };
                            match cons.k {
                                K::Const(0) => return Err(Unsat),
                                K::Const(_) => {}
                                _ => hard.push(cons),
                            }
                            if let Some(v) = peel_plain_var(&x) {
                                dists.push(DistInfo {
                                    var: v,
                                    guard,
                                    items: ditems,
                                });
                            }
                        }
                    }
                }
            }
        }
        // Levels from `solve ... before`.
        let mut level = vec![0i32; nv];
        if !orders.is_empty() {
            let mut edges: Vec<(usize, usize)> = Vec::new();
            for (a, b) in &orders {
                for &x in a {
                    for &y in b {
                        if x != y && (x as usize) < nv && (y as usize) < nv {
                            edges.push((x as usize, y as usize));
                        }
                    }
                }
            }
            for _ in 0..nv.min(64) {
                let mut moved = false;
                for &(x, y) in &edges {
                    if level[y] <= level[x] {
                        level[y] = level[x] + 1;
                        moved = true;
                    }
                }
                if !moved {
                    break;
                }
            }
        }
        for (i, v) in vars.iter().enumerate() {
            if v.randc {
                level[i] -= 1;
            }
        }
        Ok(Prob {
            vars,
            hard,
            softs,
            dists,
            level,
        })
    }

    fn initial_doms(&self, used: &HashMap<u32, Vec<u64>>) -> Vec<Dom> {
        self.vars
            .iter()
            .enumerate()
            .map(|(i, v)| {
                if !v.active || v.wide {
                    Dom::single(v.cur)
                } else {
                    let (lo, hi) = bounds(v.w, v.s);
                    let mut d = Dom::range(lo, hi);
                    if v.randc
                        && let Some(u) = used.get(&(i as u32))
                    {
                        for &x in u {
                            d.remove(wrap(i128::from(x), v.w, v.s), wrap(i128::from(x), v.w, v.s));
                        }
                    }
                    d
                }
            })
            .collect()
    }
}

fn peel_plain_var(n: &Node) -> Option<usize> {
    match &n.k {
        K::Var(i) => Some(*i as usize),
        K::Cast(a) if a.w <= n.w && (a.s == n.s || !a.s) => peel_plain_var(a),
        _ => None,
    }
}

struct Search<'a> {
    dists: &'a [DistInfo],
    level: &'a [i32],
    watch: Vec<Vec<usize>>,
    hard: Vec<&'a Node>,
    rng: &'a mut dyn Rng64,
    budget: u64,
}

impl Search<'_> {
    /// Narrow to a fixpoint starting from the constraints watching `changed`
    /// (all of them when `changed` is `None`).
    fn propagate(&mut self, doms: &mut Vec<Dom>, changed: Option<Vec<usize>>) -> bool {
        let n = self.hard.len();
        let mut queue: Vec<usize> = Vec::new();
        let mut inq = vec![false; n];
        match changed {
            None => {
                for c in 0..n {
                    queue.push(c);
                    inq[c] = true;
                }
            }
            Some(ch) => {
                for v in ch {
                    for &c in &self.watch[v] {
                        if !inq[c] {
                            inq[c] = true;
                            queue.push(c);
                        }
                    }
                }
            }
        }
        let mut steps = 0usize;
        while let Some(c) = queue.pop() {
            inq[c] = false;
            steps += 1;
            if steps > 40 * n.max(8) {
                break;
            }
            if self.budget == 0 {
                return false;
            }
            self.budget -= 1;
            let mut ch = Vec::new();
            let r = {
                let mut rv = Rev {
                    doms,
                    changed: &mut ch,
                };
                bwd(self.hard[c], 1, BIG, &mut rv)
            };
            if r.is_err() {
                return false;
            }
            for v in ch {
                for &c2 in &self.watch[v] {
                    if !inq[c2] && c2 != c {
                        inq[c2] = true;
                        queue.push(c2);
                    }
                }
            }
        }
        true
    }

    fn draw(&mut self, v: usize, d: &Dom, doms: &[Dom]) -> Val {
        // dist-weighted pick
        for di in self.dists.iter().filter(|x| x.var == v) {
            let active = match &di.guard {
                None => true,
                Some(g) => tri(fwd(g, doms)) == Some(true),
            };
            if !active {
                continue;
            }
            let mut parts: Vec<(Dom, f64)> = Vec::new();
            let mut total = 0.0;
            for &(lo, hi, pw) in &di.items {
                let mut x = d.clone();
                x.intersect(lo, hi);
                if x.is_empty() {
                    continue;
                }
                let wgt = pw * x.size() as f64;
                total += wgt;
                parts.push((x, wgt));
            }
            if total > 0.0 {
                let r = (self.rng.next64() >> 11) as f64 / (1u64 << 53) as f64 * total;
                let mut acc = 0.0;
                for (x, wgt) in &parts {
                    acc += wgt;
                    if r < acc {
                        return x.nth(below(self.rng, x.size()));
                    }
                }
                if let Some((x, _)) = parts.last() {
                    return x.nth(below(self.rng, x.size()));
                }
            }
        }
        d.nth(below(self.rng, d.size()))
    }

    fn dfs(&mut self, mut doms: Vec<Dom>) -> Option<Vec<Val>> {
        if self.budget == 0 {
            return None;
        }
        self.budget -= 1;
        // pick the next variable
        let mut best: Option<usize> = None;
        for (i, d) in doms.iter().enumerate() {
            if d.is_empty() {
                return None;
            }
            if d.is_single().is_some() {
                continue;
            }
            best = match best {
                None => Some(i),
                Some(b) => {
                    let (lb, li) = (self.level[b], self.level[i]);
                    if li < lb || (li == lb && d.size() < doms[b].size()) {
                        Some(i)
                    } else {
                        Some(b)
                    }
                }
            };
        }
        let Some(v) = best else {
            let vals: Vec<Val> = doms.iter().map(|d| d.lo()).collect();
            return self
                .hard
                .iter()
                .all(|n| eval(n, &vals) != 0)
                .then_some(vals);
        };
        let mut tries = 0u32;
        loop {
            if doms[v].is_empty() || self.budget == 0 {
                return None;
            }
            if tries >= 12 && doms[v].size() > 64 {
                // bisect: complete, and the halves are tried in proportion to their size
                let n = doms[v].size();
                let k = 1 + below(self.rng, n - 1);
                let (a, b) = doms[v].split_at(k);
                let first_a = below(self.rng, n) < k;
                let order = if first_a { [a, b] } else { [b, a] };
                for part in order {
                    let mut d2 = doms.clone();
                    d2[v] = part;
                    if self.propagate(&mut d2, Some(vec![v]))
                        && let Some(s) = self.dfs(d2)
                    {
                        return Some(s);
                    }
                }
                return None;
            }
            let d = doms[v].clone();
            let x = self.draw(v, &d, &doms);
            let mut d2 = doms.clone();
            d2[v] = Dom::single(x);
            if self.propagate(&mut d2, Some(vec![v]))
                && let Some(s) = self.dfs(d2)
            {
                return Some(s);
            }
            doms[v].remove(x, x);
            tries += 1;
        }
    }
}

fn solve_prob(
    p: &Prob,
    extra_soft: &[usize],
    used: &HashMap<u32, Vec<u64>>,
    rng: &mut dyn Rng64,
) -> Option<Vec<Val>> {
    let mut hard: Vec<&Node> = p.hard.iter().collect();
    for &i in extra_soft {
        hard.push(&p.softs[i].1);
    }
    let mut watch = vec![Vec::new(); p.vars.len()];
    for (ci, n) in hard.iter().enumerate() {
        let mut vs = Vec::new();
        collect_vars(n, &mut vs);
        vs.sort_unstable();
        vs.dedup();
        for v in vs {
            if let Some(w) = watch.get_mut(v as usize) {
                w.push(ci);
            }
        }
    }
    let mut s = Search {
        dists: &p.dists,
        level: &p.level,
        watch,
        hard,
        rng,
        budget: 20_000 + 400 * p.vars.len() as u64,
    };
    let mut doms = p.initial_doms(used);
    if !s.propagate(&mut doms, None) {
        return None;
    }
    s.dfs(doms)
}

/// Randomize: `None` for a constraint system with no solution.
pub fn randomize(inp: &Input<'_>, rng: &mut dyn Rng64) -> Outcome {
    let nvars_total: usize = inp.progs.iter().map(|p| p.vars.len()).sum();
    let _ = inp.nvars;
    let mut vals: Vec<Val> = vec![0; nvars_total];
    let prob = match Prob::build(inp) {
        Ok(p) => p,
        Err(Unsat) => {
            return failed(inp, nvars_total);
        }
    };
    for (i, v) in prob.vars.iter().enumerate() {
        vals[i] = v.cur;
    }
    let mut used: HashMap<u32, Vec<u64>> = inp.randc.iter().cloned().collect();
    let mut sol = None;
    for attempt in 0..2 {
        if attempt == 1 {
            if !prob
                .vars
                .iter()
                .enumerate()
                .any(|(i, v)| v.randc && v.active && used.contains_key(&(i as u32)))
            {
                break;
            }
            // the cycle is exhausted for these constraints: start a new one
            for (i, v) in prob.vars.iter().enumerate() {
                if v.randc {
                    used.remove(&(i as u32));
                }
            }
        }
        // soft constraints: all at once, else greedily from the highest priority
        let mut accepted: Vec<usize> = (0..prob.softs.len()).collect();
        if !prob.softs.is_empty()
            && solve_prob(&prob, &accepted, &used, &mut Fixed(0x9e3779b97f4a7c15)).is_none()
        {
            accepted.clear();
            let mut order: Vec<usize> = (0..prob.softs.len()).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(prob.softs[i].0));
            for i in order {
                let mut trial = accepted.clone();
                trial.push(i);
                if solve_prob(&prob, &trial, &used, &mut Fixed(0x9e3779b97f4a7c15)).is_some() {
                    accepted = trial;
                }
            }
        }
        if let Some(s) = solve_prob(&prob, &accepted, &used, rng) {
            sol = Some(s);
            break;
        }
    }
    let Some(sol) = sol else {
        return failed(inp, nvars_total);
    };
    let mut wide = Vec::new();
    let mut randc: Vec<(u32, Vec<u64>)> = Vec::new();
    for (i, v) in prob.vars.iter().enumerate() {
        vals[i] = sol[i];
        if v.wide && v.active {
            wide.push(i);
        }
        if v.randc && v.active {
            let mut u = used.get(&(i as u32)).cloned().unwrap_or_default();
            u.push(ubits(sol[i], v.w) as u64);
            let full = v.w < 63 && (u.len() as u128) >= (1u128 << v.w);
            if full || u.len() >= 65536 {
                u.clear();
            }
            randc.push((i as u32, u));
        } else if v.randc
            && let Some(u) = used.get(&(i as u32))
        {
            randc.push((i as u32, u.clone()));
        }
    }
    Outcome {
        ok: true,
        vals,
        wide,
        randc,
        core: Vec::new(),
    }
}

fn failed(inp: &Input<'_>, n: usize) -> Outcome {
    let mut vals = vec![0; n];
    let mut k = 0;
    for (pi, p) in inp.progs.iter().enumerate() {
        for d in &p.vars {
            vals[k] = wrap(
                inp.args[pi].get(d.cur as usize).copied().unwrap_or(0),
                d.w,
                d.s,
            );
            k += 1;
        }
    }
    Outcome {
        ok: false,
        vals,
        wide: Vec::new(),
        randc: inp.randc.to_vec(),
        core: unsat_core(inp),
    }
}

/// A minimal set of labelled blocks that is unsatisfiable together with the unlabelled ones
/// (deletion based: a block whose removal makes the system satisfiable is in the core).
fn unsat_core(inp: &Input<'_>) -> Vec<usize> {
    let labelled: Vec<usize> = inp
        .progs
        .iter()
        .flat_map(|p| p.blocks.iter())
        .enumerate()
        .filter(|(_, b)| b.label.is_some() && !b.cons.is_empty())
        .map(|(i, _)| i)
        .collect();
    let total: usize = inp.progs.iter().map(|p| p.blocks.len()).sum();
    let feasible = |skip: &[bool]| -> bool {
        let sub = Input {
            progs: inp.progs,
            args: inp.args,
            randc: &[],
            nvars: inp.nvars,
            skip,
        };
        match Prob::build(&sub) {
            Err(Unsat) => false,
            Ok(p) => solve_prob(&p, &[], &HashMap::new(), &mut Fixed(0x9e3779b97f4a7c15)).is_some(),
        }
    };
    let mut skip = vec![false; total];
    // try the last blocks first: the earlier ones stay in the core
    for &i in labelled.iter().rev() {
        skip[i] = true;
        if feasible(&skip) {
            skip[i] = false;
        }
    }
    labelled.into_iter().filter(|&i| !skip[i]).collect()
}

/// A parse cache keyed by program text.
#[derive(Default, Debug)]
pub struct ProgCache(HashMap<String, Arc<Prog>>);

impl ProgCache {
    pub fn get(&mut self, text: &str) -> Result<Arc<Prog>, String> {
        if let Some(p) = self.0.get(text) {
            return Ok(p.clone());
        }
        let p = Arc::new(Prog::parse(text)?);
        self.0.insert(text.to_string(), p.clone());
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(i: u32, w: u32, s: bool) -> Node {
        Node::new(w, s, K::Var(i))
    }
    fn c(v: i128, w: u32, s: bool) -> Node {
        Node::konst(w, s, v)
    }
    fn prog(vars: &[(u32, bool, bool)], cons: Vec<Con>) -> Prog {
        Prog {
            args: vec![(32, false); vars.len()],
            vars: vars
                .iter()
                .enumerate()
                .map(|(i, &(w, s, randc))| VarDecl {
                    w,
                    s,
                    randc,
                    cur: i as u32,
                    mode: None,
                })
                .collect(),
            blocks: vec![Block {
                en: None,
                cons,
                label: None,
            }],
            only: None,
        }
    }
    fn run(p: &Prog, seed: u64, randc: &[(u32, Vec<u64>)]) -> Outcome {
        let args = vec![vec![0; p.args.len()]];
        let mut r = VlRng::new(seed);
        randomize(
            &Input {
                progs: &[p],
                args: &args,
                randc,
                nvars: 0,
                skip: &[],
            },
            &mut r,
        )
    }

    #[test]
    fn text_round_trip() {
        let p = prog(
            &[(8, false, false), (32, true, true)],
            vec![
                Con::Hard(Node::bin(
                    Bin::Lt,
                    1,
                    false,
                    var(0, 8, false),
                    c(5, 8, false),
                )),
                Con::Order(vec![0], vec![1]),
            ],
        );
        let t = p.to_text();
        let q = Prog::parse(&t).unwrap();
        assert_eq!(t, q.to_text());
    }

    #[test]
    fn bounded_signed() {
        let p = prog(
            &[(32, true, false)],
            vec![
                Con::Hard(Node::bin(
                    Bin::Gt,
                    1,
                    false,
                    var(0, 32, true),
                    c(5, 32, true),
                )),
                Con::Hard(Node::bin(
                    Bin::Lt,
                    1,
                    false,
                    var(0, 32, true),
                    c(100, 32, true),
                )),
            ],
        );
        let mut seen = std::collections::HashSet::new();
        for seed in 0..200 {
            let o = run(&p, seed, &[]);
            assert!(o.ok);
            assert!((6..100).contains(&o.vals[0]));
            seen.insert(o.vals[0]);
        }
        assert!(seen.len() > 30);
    }

    #[test]
    fn sum_constraint() {
        // a + b == 100, a > b (8-bit)
        let a = var(0, 8, false);
        let b = var(1, 8, false);
        let sum = Node::bin(Bin::Add, 8, false, a.clone(), b.clone());
        let p = prog(
            &[(8, false, false), (8, false, false)],
            vec![
                Con::Hard(Node::bin(Bin::Eq, 1, false, sum, c(100, 8, false))),
                Con::Hard(Node::bin(Bin::Gt, 1, false, a, b)),
            ],
        );
        for seed in 0..100 {
            let o = run(&p, seed, &[]);
            assert!(o.ok);
            assert_eq!((o.vals[0] + o.vals[1]) & 0xff, 100);
            assert!(o.vals[0] > o.vals[1]);
        }
    }

    #[test]
    fn unsat() {
        let p = prog(
            &[(8, false, false)],
            vec![
                Con::Hard(Node::bin(
                    Bin::Lt,
                    1,
                    false,
                    var(0, 8, false),
                    c(5, 8, false),
                )),
                Con::Hard(Node::bin(
                    Bin::Gt,
                    1,
                    false,
                    var(0, 8, false),
                    c(9, 8, false),
                )),
            ],
        );
        assert!(!run(&p, 1, &[]).ok);
    }

    #[test]
    fn randc_full_cycle() {
        let p = prog(&[(3, false, true)], vec![]);
        let mut used: Vec<(u32, Vec<u64>)> = vec![];
        let mut seen = [0; 8];
        for round in 0..3 {
            let mut cyc = std::collections::HashSet::new();
            for _ in 0..8 {
                let o = run(&p, 7 + round, &used);
                assert!(o.ok);
                used = o.randc.clone();
                cyc.insert(o.vals[0]);
                seen[o.vals[0] as usize] += 1;
            }
            assert_eq!(cyc.len(), 8, "round {round}");
        }
        assert!(seen.iter().all(|&n| n == 3));
    }

    #[test]
    fn dist_weights_and_zero() {
        let x = var(0, 8, false);
        let items = vec![
            DItem {
                lo: c(1, 8, false),
                hi: Some(c(3, 8, false)),
                weight: c(0, 32, false),
                per_range: false,
            },
            DItem {
                lo: c(5, 8, false),
                hi: None,
                weight: c(1, 32, false),
                per_range: false,
            },
            DItem {
                lo: c(6, 8, false),
                hi: None,
                weight: c(8, 32, false),
                per_range: false,
            },
        ];
        let p = prog(
            &[(8, false, false)],
            vec![Con::Dist {
                guard: None,
                x,
                items,
            }],
        );
        let mut n5 = 0;
        let mut n6 = 0;
        for seed in 0..900 {
            let o = run(&p, seed, &[]);
            assert!(o.ok);
            match o.vals[0] {
                5 => n5 += 1,
                6 => n6 += 1,
                v => panic!("value {v}"),
            }
        }
        assert!(n6 > 5 * n5, "{n5} {n6}");
    }

    #[test]
    fn soft_loses_to_hard() {
        let x = var(0, 32, true);
        let p = prog(
            &[(32, true, false)],
            vec![
                Con::Soft(Node::bin(Bin::Eq, 1, false, x.clone(), c(5, 32, true))),
                Con::Hard(Node::bin(Bin::Gt, 1, false, x, c(10, 32, true))),
            ],
        );
        let o = run(&p, 3, &[]);
        assert!(o.ok && o.vals[0] > 10);
    }

    #[test]
    fn soft_last_wins() {
        let x = var(0, 32, true);
        let p = prog(
            &[(32, true, false)],
            vec![
                Con::Soft(Node::bin(Bin::Eq, 1, false, x.clone(), c(5, 32, true))),
                Con::Soft(Node::bin(Bin::Eq, 1, false, x, c(10, 32, true))),
            ],
        );
        let o = run(&p, 3, &[]);
        assert!(o.ok && o.vals[0] == 10);
    }

    #[test]
    fn implication_and_inside() {
        // a inside {1,2,3}; (a == 2) -> (b == 9); b in 8-bit
        let a = var(0, 8, false);
        let b = var(1, 8, false);
        let p = prog(
            &[(8, false, false), (8, false, false)],
            vec![
                Con::Hard(Node::new(
                    1,
                    false,
                    K::Inside(
                        Box::new(a.clone()),
                        vec![
                            Item::Val(c(1, 8, false)),
                            Item::Val(c(2, 8, false)),
                            Item::Val(c(3, 8, false)),
                        ],
                    ),
                )),
                Con::Hard(Node::bin(
                    Bin::Impl,
                    1,
                    false,
                    Node::bin(Bin::Eq, 1, false, a, c(2, 8, false)),
                    Node::bin(Bin::Eq, 1, false, b, c(9, 8, false)),
                )),
            ],
        );
        for seed in 0..100 {
            let o = run(&p, seed, &[]);
            assert!(o.ok);
            assert!((1..=3).contains(&o.vals[0]));
            if o.vals[0] == 2 {
                assert_eq!(o.vals[1], 9);
            }
        }
    }

    #[test]
    fn solve_before_orders() {
        // x inside {[0:99]}; y == x*2: solving y before x still yields x = y/2
        let x = var(0, 32, false);
        let y = var(1, 32, false);
        let p = prog(
            &[(32, false, false), (32, false, false)],
            vec![
                Con::Hard(Node::bin(Bin::Lt, 1, false, x.clone(), c(100, 32, false))),
                Con::Hard(Node::bin(
                    Bin::Eq,
                    1,
                    false,
                    y,
                    Node::bin(Bin::Mul, 32, false, x, c(2, 32, false)),
                )),
                Con::Order(vec![1], vec![0]),
            ],
        );
        for seed in 0..50 {
            let o = run(&p, seed, &[]);
            assert!(o.ok);
            assert_eq!(o.vals[1], o.vals[0] * 2);
        }
    }

    #[test]
    fn unique_pair() {
        let a = var(0, 2, false);
        let b = var(1, 2, false);
        let p = prog(
            &[(2, false, false), (2, false, false)],
            vec![Con::Hard(Node::bin(Bin::Ne, 1, false, a, b))],
        );
        for seed in 0..100 {
            let o = run(&p, seed, &[]);
            assert!(o.ok && o.vals[0] != o.vals[1]);
        }
    }

    #[test]
    fn bit_select_equality() {
        // x[31:16] == 0xABCD && x[3:0] == 5
        let x = var(0, 32, false);
        let sel = |lo: i128, w: u32| {
            Node::new(
                w,
                false,
                K::Sel(Box::new(x.clone()), Box::new(c(lo, 32, false))),
            )
        };
        let p = prog(
            &[(32, false, false)],
            vec![
                Con::Hard(Node::bin(
                    Bin::Eq,
                    1,
                    false,
                    sel(16, 16),
                    c(0xabcd, 16, false),
                )),
                Con::Hard(Node::bin(Bin::Eq, 1, false, sel(0, 4), c(5, 4, false))),
            ],
        );
        for seed in 0..20 {
            let o = run(&p, seed, &[]);
            assert!(o.ok);
            assert_eq!(o.vals[0] >> 16, 0xabcd);
            assert_eq!(o.vals[0] & 15, 5);
        }
    }
}
