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
#[path = "blast.rs"]
mod blast;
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
    /// Every element of an array argument (the argument's number): expanded into `Val` items
    /// by [`expand_arr_items`] before the search.
    Arr(u32),
}

/// Expression kinds.
#[derive(Clone, Debug)]
pub enum K {
    Const(Val),
    /// A constant that does not fit [`Val`] (a node wider than [`MAXW`]): its bits as
    /// little-endian 64-bit limbs. Programs holding one go straight to the exact solver.
    WConst(Vec<u64>),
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
    /// Element `idx` of the dynamic array or queue `arr` (a global array number); out of
    /// range it reads 0.
    Elem(u32, Box<Node>),
    /// Element `col` of row `row` of the jagged array whose flat elements are the array `arr`
    /// (see [`ArrDecl::rows`]); out of range it reads 0.
    Elem2(u32, Box<Node>, Box<Node>),
    /// The loop variable of an enclosing `Con::Foreach` (its slot) or reduction `with`.
    Loop(u32),
    /// `arr.sum()`, `arr.sum() with (expr)`, ...: the reduction of the elements (the `with`
    /// expression sees the element index as `Loop(slot)` and the element as `Elem(arr, Loop)`).
    Red(Red, u32, Option<(u32, Box<Node>)>),
}

/// Array reductions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Red {
    Sum,
    Prod,
    And,
    Or,
    Xor,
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
    /// `[guard ->] disable soft x`.
    DisableSoft(u32, Option<Node>),
    /// `foreach (arr[i]) body` over a dynamic array or queue (`slot` holds `i`).
    Foreach { arr: u32, slot: u32, body: Vec<Con> },
    /// `foreach (a[row][j]) body`: `j` (`slot`) runs over the elements of row `row` of the
    /// jagged array whose flat elements are the array `arr`.
    ForeachRow {
        arr: u32,
        row: Node,
        slot: u32,
        body: Vec<Con>,
    },
    /// `unique {arr}`: the elements are pairwise different.
    UniqueArr(u32),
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
    /// The size variable of the dynamic array or queue with this global number: random only
    /// when some constraint mentions it.
    pub size_of: Option<u32>,
}

/// A dynamic array or queue of random elements.
#[derive(Clone, Debug)]
pub struct ArrDecl {
    pub w: u32,
    pub s: bool,
    /// Its size variable.
    pub size_var: u32,
    /// The argument holding the current contents (`ARG_ARRAY` flag in the argument table).
    pub cur: u32,
    /// The argument holding `rand_mode`.
    pub mode: Option<u32>,
    /// A multi-dimensional array (`int a[][]`) is two arrays: the row lengths (`is_rows`, the
    /// size variable is the number of rows) and the elements of all rows in order (`rows` is
    /// the number of the row-length array; the elements' own size variable is never random).
    /// The row lengths are random only when a constraint names one.
    pub rows: Option<u32>,
    pub is_rows: bool,
    /// A row-length array of rows with a fixed size (`int a[$][3]`): every row has this length.
    pub fixed_row: Option<u32>,
}

/// Flag in an argument's width: the argument is an array (`[len: u32][elements]`).
pub const ARG_ARRAY: u32 = 0x8000_0000;

/// A constraint program.
#[derive(Clone, Debug, Default)]
pub struct Prog {
    /// Width and signedness of every argument (the packed argument string lists them in order).
    pub args: Vec<(u32, bool)>,
    pub vars: Vec<VarDecl>,
    pub arrays: Vec<ArrDecl>,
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
            K::WConst(l) => {
                self.t("m");
                self.ty(n);
                self.n(l.len() as i128);
                for x in l {
                    self.n(i128::from(*x));
                }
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
                        Item::Arr(i) => {
                            self.t("a");
                            self.n(i128::from(*i));
                        }
                    }
                }
            }
            K::Elem(arr, idx) => {
                self.t("e");
                self.ty(n);
                self.n(*arr as i128);
                self.node(idx);
            }
            K::Elem2(arr, i, j) => {
                self.t("j");
                self.ty(n);
                self.n(*arr as i128);
                self.node(i);
                self.node(j);
            }
            K::Loop(slot) => {
                self.t("p");
                self.ty(n);
                self.n(*slot as i128);
            }
            K::Red(op, arr, with) => {
                self.t("d");
                self.ty(n);
                self.t(match op {
                    Red::Sum => "sum",
                    Red::Prod => "prod",
                    Red::And => "rand",
                    Red::Or => "ror",
                    Red::Xor => "rxor",
                });
                self.n(*arr as i128);
                match with {
                    Some((slot, e)) => {
                        self.t("1");
                        self.n(*slot as i128);
                        self.node(e);
                    }
                    None => self.t("0"),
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
    fn con(&mut self, c: &Con) {
        match c {
            Con::Hard(n) => {
                self.t("H");
                self.node(n);
            }
            Con::Soft(n) => {
                self.t("S");
                self.node(n);
            }
            Con::Dist { guard, x, items } => {
                self.t("D");
                self.opt(guard);
                self.node(x);
                self.n(items.len() as i128);
                for it in items {
                    self.node(&it.lo);
                    self.opt(&it.hi);
                    self.node(&it.weight);
                    self.n(i128::from(it.per_range));
                }
            }
            Con::Order(a, b) => {
                self.t("O");
                self.n(a.len() as i128);
                for x in a {
                    self.n(*x as i128);
                }
                self.n(b.len() as i128);
                for x in b {
                    self.n(*x as i128);
                }
            }
            Con::DisableSoft(v, g) => {
                self.t("X");
                self.n(*v as i128);
                self.opt(g);
            }
            Con::ForeachRow {
                arr,
                row,
                slot,
                body,
            } => {
                self.t("J");
                self.n(*arr as i128);
                self.node(row);
                self.n(*slot as i128);
                self.n(body.len() as i128);
                for c in body {
                    self.con(c);
                }
            }
            Con::Foreach { arr, slot, body } => {
                self.t("F");
                self.n(*arr as i128);
                self.n(*slot as i128);
                self.n(body.len() as i128);
                for c in body {
                    self.con(c);
                }
            }
            Con::UniqueArr(a) => {
                self.t("U");
                self.n(*a as i128);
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
            w.n(v.size_of.map_or(-1, |m| m as i128));
        }
        w.n(self.arrays.len() as i128);
        for a in &self.arrays {
            w.n(a.w as i128);
            w.n(i128::from(a.s));
            w.n(a.size_var as i128);
            w.n(a.cur as i128);
            if a.rows.is_some() || a.is_rows {
                // (the text of a program without such arrays is unchanged)
                let code: i128 = if a.is_rows {
                    1 | ((a.fixed_row.map_or(0, |f| i128::from(f) + 1)) << 24)
                } else {
                    2 + a.rows.unwrap_or(0) as i128
                };
                w.n((a.mode.map_or(0, |m| m as i128 + 1)) | (code << 40));
            } else {
                w.n(a.mode.map_or(-1, |m| m as i128));
            }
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
                w.con(c);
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
                size_of: {
                    let so = r.num()?;
                    (so >= 0).then_some(so as u32)
                },
            });
        }
        let na2 = r.num()? as usize;
        for _ in 0..na2 {
            let w = r.num()? as u32;
            let s = r.num()? != 0;
            let size_var = r.num()? as u32;
            let cur = r.num()? as u32;
            let m = r.num()?;
            let (mode, rows, is_rows, fixed_row) = if m >= 1 << 40 {
                let code = m >> 40;
                let low = m & ((1 << 40) - 1);
                let is_rows = code & 0xff_ffff == 1;
                (
                    (low > 0).then(|| (low - 1) as u32),
                    (!is_rows).then(|| (code - 2) as u32),
                    is_rows,
                    (is_rows && code >> 24 > 0).then(|| ((code >> 24) - 1) as u32),
                )
            } else {
                ((m >= 0).then_some(m as u32), None, false, None)
            };
            p.arrays.push(ArrDecl {
                w,
                s,
                size_var,
                cur,
                mode,
                rows,
                is_rows,
                fixed_row,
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
                cons.push(r.con()?);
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
    fn con(&mut self) -> Result<Con, String> {
        let r = self;
        Ok(match r.word()? {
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
            "X" => {
                let v = r.num()? as u32;
                Con::DisableSoft(v, r.opt()?)
            }
            "F" => {
                let arr = r.num()? as u32;
                let slot = r.num()? as u32;
                let n = r.num()? as usize;
                let mut body = Vec::new();
                for _ in 0..n {
                    body.push(r.con()?);
                }
                Con::Foreach { arr, slot, body }
            }
            "J" => {
                let arr = r.num()? as u32;
                let row = r.node()?;
                let slot = r.num()? as u32;
                let n = r.num()? as usize;
                let mut body = Vec::new();
                for _ in 0..n {
                    body.push(r.con()?);
                }
                Con::ForeachRow {
                    arr,
                    row,
                    slot,
                    body,
                }
            }
            "U" => Con::UniqueArr(r.num()? as u32),
            t => return Err(format!("bad constraint tag {t}")),
        })
    }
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
            "m" => {
                let n = self.num()? as usize;
                let mut l = Vec::with_capacity(n);
                for _ in 0..n {
                    l.push(self.num()? as u64);
                }
                K::WConst(l)
            }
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
                        "a" => Item::Arr(self.num()? as u32),
                        _ => {
                            let l = self.node()?;
                            let h = self.node()?;
                            Item::Range(l, h)
                        }
                    });
                }
                K::Inside(Box::new(a), items)
            }
            "e" => {
                let arr = self.num()? as u32;
                K::Elem(arr, Box::new(self.node()?))
            }
            "j" => {
                let arr = self.num()? as u32;
                let i = self.node()?;
                let j = self.node()?;
                K::Elem2(arr, Box::new(i), Box::new(j))
            }
            "p" => K::Loop(self.num()? as u32),
            "d" => {
                let n = self.word()?.to_string();
                let op = match n.as_str() {
                    "sum" => Red::Sum,
                    "prod" => Red::Prod,
                    "rand" => Red::And,
                    "ror" => Red::Or,
                    "rxor" => Red::Xor,
                    _ => return Err("bad reduction".into()),
                };
                let arr = self.num()? as u32;
                let with = if self.word()? == "1" {
                    let slot = self.num()? as u32;
                    Some((slot, Box::new(self.node()?)))
                } else {
                    None
                };
                K::Red(op, arr, with)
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
    match op {
        Un::Neg => wrap(a.wrapping_neg(), n.w, n.s),
        Un::BNot => wrap(!a, n.w, n.s),
        Un::LNot => Val::from(a == 0),
        Un::RAnd => Val::from(ub == full),
        Un::ROr => Val::from(ub != 0),
        Un::RXor => Val::from(ub.count_ones() & 1 == 1),
        Un::RNand => Val::from(ub != full),
        Un::RNor => Val::from(ub == 0),
        Un::RXnor => Val::from(ub.count_ones() & 1 == 0),
    }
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
        K::WConst(_) => 0,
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
                Item::Arr(_) => false,
            }))
        }
        K::Fun(f, a) => apply_fun(*f, eval(a, vals), a.w),
        // expanded before the search
        K::Elem(..) | K::Elem2(..) | K::Loop(_) | K::Red(..) => 0,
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
    fn contains(&self, v: Val) -> bool {
        self.0.iter().any(|&(l, h)| l <= v && v <= h)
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
    match &n.k {
        K::Const(v) => (*v, *v),
        K::WConst(_) => full_iv(n),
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
        K::Elem(..) | K::Elem2(..) | K::Loop(_) | K::Red(..) => full_iv(n),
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
    }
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
                // a negative value moves towards -1 as the shift grows: take the corners
                let c = [
                    a.0 >> b.0,
                    a.0 >> b.1.min(126),
                    a.1 >> b.0,
                    a.1 >> b.1.min(126),
                ];
                (*c.iter().min().unwrap(), *c.iter().max().unwrap())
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
            Item::Arr(_) => return None,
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
        K::Const(_) | K::WConst(_) | K::Arg(_) => Ok(()),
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
            Un::RAnd | Un::ROr | Un::RNand | Un::RNor => {
                // a reduction to a known truth value pins the operand (all ones / zero) or
                // excludes that value from one end of its range
                let truth = if lo >= 1 {
                    true
                } else if hi <= 0 {
                    false
                } else {
                    return Ok(());
                };
                let and_like = matches!(op, Un::RAnd | Un::RNand);
                let inv = matches!(op, Un::RNand | Un::RNor);
                let want = truth != inv; // the underlying AND/OR is true
                let (bl, bh) = bounds(a.w, a.s);
                let ones = if a.s { -1 } else { bh };
                match (and_like, want) {
                    (true, true) => bwd(a, ones, ones, rv),
                    (true, false) => {
                        if a.s {
                            bwd(a, bl, -2, rv)
                        } else {
                            bwd(a, bl, bh - 1, rv)
                        }
                    }
                    (false, false) => bwd(a, 0, 0, rv),
                    (false, true) => {
                        if a.s {
                            Ok(())
                        } else {
                            bwd(a, 1, bh, rv)
                        }
                    }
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
            // `x[lsb +: w] in [lo, hi]` with constant `lsb`: x lies in the ranges that carry a
            // value of the interval there.
            let li = fwd(l, rv.doms);
            if li.0 != li.1 || li.0 < 0 {
                return Ok(());
            }
            let Some(v) = peel_var(a, rv.doms) else {
                return Ok(());
            };
            let lsb = li.0 as u32;
            let top = a.w.min(MAXW);
            if lsb + n.w > top || a.s || n.w == 0 || n.w >= 64 {
                return Ok(());
            }
            let hi_bits = top - lsb - n.w;
            if hi_bits > 12 {
                return Ok(());
            }
            // the member values as unsigned field values
            let m = 1i128 << n.w;
            let (blo, bhi) = bounds(n.w, n.s);
            let (lo, hi) = (lo.max(blo), hi.min(bhi));
            if lo > hi {
                return Err(());
            }
            let mut fields: Vec<(i128, i128)> = Vec::new();
            if n.s && lo < 0 {
                if hi < 0 {
                    fields.push((lo + m, hi + m));
                } else {
                    fields.push((0, hi));
                    fields.push((lo + m, m - 1));
                }
            } else {
                fields.push((lo, hi));
            }
            let mut d = Vec::new();
            for h in 0..(1u128 << hi_bits) {
                for &(fl, fh) in &fields {
                    let base_hi = (h << n.w) << lsb;
                    let from = base_hi | ((fl as u128) << lsb);
                    let to = base_hi | ((fh as u128) << lsb) | ((1u128 << lsb) - 1);
                    d.push((from as i128, to as i128));
                }
            }
            d.sort_unstable();
            rv.restrict(v, &Dom(d))
        }
        K::Cat(_)
        | K::Rep(..)
        | K::Fun(..)
        | K::Elem(..)
        | K::Elem2(..)
        | K::Loop(_)
        | K::Red(..) => Ok(()),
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
    /// The value of a variable wider than [`MAXW`] that is state: its bits as limbs.
    curw: Vec<u64>,
    wide: bool,
    /// The size variable of an array: its domain stops at [`SIZE_CAP`].
    size: bool,
}

struct DistInfo {
    var: usize,
    guard: Option<Node>,
    /// `(lo, hi, weight per value)`.
    items: Vec<(Val, Val, f64)>,
    /// The items that hold a random expression (`x dist { y :/ 90 }`, 18.5.4) with their weights.
    dyn_items: Vec<(Item, f64)>,
}

struct Prob {
    /// The variables: the programs' own, then (second phase) the array elements.
    vars: Vec<VarInfo>,
    elem_base: Vec<usize>,
    lens: Vec<usize>,
    hard: Vec<Node>,
    /// `(priority, node, variables mentioned)`.
    softs: Vec<(u32, Node)>,
    dists: Vec<DistInfo>,
    level: Vec<i32>,
    /// Variables that an equality with an expression of two or more other variables defines:
    /// drawn after them (they are determined by the rest).
    defined: Vec<bool>,
    /// A node or variable wider than [`MAXW`] is in a constraint: only the exact solver can do it.
    wide_nodes: bool,
    /// The limbs of the wide variables the last exact solve decided.
    wsol: std::cell::RefCell<Vec<(usize, Vec<u64>)>>,
}

fn collect_vars(n: &Node, out: &mut Vec<u32>) {
    match &n.k {
        K::Var(i) => out.push(*i),
        K::Const(_) | K::WConst(_) | K::Arg(_) => {}
        K::Un(_, a) | K::Cast(a) | K::Rep(_, a) | K::Fun(_, a) | K::Elem(_, a) => {
            collect_vars(a, out)
        }
        K::Elem2(_, a, b) => {
            collect_vars(a, out);
            collect_vars(b, out);
        }
        K::Loop(_) => {}
        K::Red(_, _, w) => {
            if let Some((_, e)) = w {
                collect_vars(e, out)
            }
        }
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
                    Item::Arr(_) => {}
                }
            }
        }
    }
}

thread_local! {
    /// The limbs of the wide arguments of the program whose constraints are being resolved.
    static CUR_WIDE: std::cell::RefCell<Vec<Vec<u64>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Replace arguments by constants and fold constant sub-trees.
fn resolve(n: &Node, args: &[Val]) -> Node {
    let b = |x: &Node| Box::new(resolve(x, args));
    let k = match &n.k {
        K::Const(v) => K::Const(*v),
        K::WConst(l) => K::WConst(l.clone()),
        K::Var(i) => K::Var(*i),
        K::Arg(i) if n.w > MAXW => K::WConst(CUR_WIDE.with(|w| {
            let mut l = w.borrow().get(*i as usize).cloned().unwrap_or_default();
            l.resize((n.w as usize).div_ceil(64), 0);
            l
        })),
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
                    Item::Arr(i) => Item::Arr(*i),
                })
                .collect(),
        ),
        K::Fun(f, a) => K::Fun(*f, b(a)),
        K::Elem(arr, i) => K::Elem(*arr, b(i)),
        K::Elem2(arr, i, j) => K::Elem2(*arr, b(i), b(j)),
        K::Loop(sl) => K::Loop(*sl),
        K::Red(op, arr, w) => K::Red(
            *op,
            *arr,
            w.as_ref().map(|(sl, e)| (*sl, Box::new(resolve(e, args)))),
        ),
    };
    let r = Node::new(n.w, n.s, k);
    let mut vs = Vec::new();
    collect_vars(&r, &mut vs);
    if vs.is_empty() && !r.is_const() && !mentions_arr(&r) && !tree_wide(&r) {
        let v = eval(&r, &[]);
        return Node::new(r.w, r.s, K::Const(v));
    }
    r
}

/// Does the tree hold an array element, a loop variable or a reduction (to be expanded)?
fn mentions_arr(n: &Node) -> bool {
    match &n.k {
        K::Elem(..) | K::Elem2(..) | K::Loop(_) | K::Red(..) => true,
        K::Const(_) | K::WConst(_) | K::Var(_) | K::Arg(_) => false,
        K::Un(_, a) | K::Cast(a) | K::Rep(_, a) | K::Fun(_, a) => mentions_arr(a),
        K::Bin(_, a, b) | K::Sel(a, b) => mentions_arr(a) || mentions_arr(b),
        K::Cond(a, b, c) => mentions_arr(a) || mentions_arr(b) || mentions_arr(c),
        K::Cat(v) => v.iter().any(mentions_arr),
        K::Inside(a, items) => {
            mentions_arr(a)
                || items.iter().any(|it| match it {
                    Item::Val(v) => mentions_arr(v),
                    Item::Range(l, h) => mentions_arr(l) || mentions_arr(h),
                    Item::Arr(_) => false,
                })
        }
    }
}

fn con_mentions_arr(c: &Con) -> bool {
    match c {
        Con::Hard(n) | Con::Soft(n) => mentions_arr(n),
        Con::Dist { guard, x, items } => {
            guard.as_ref().is_some_and(mentions_arr)
                || mentions_arr(x)
                || items.iter().any(|i| {
                    mentions_arr(&i.lo)
                        || i.hi.as_ref().is_some_and(mentions_arr)
                        || mentions_arr(&i.weight)
                })
        }
        Con::DisableSoft(_, g) => g.as_ref().is_some_and(mentions_arr),
        Con::Order(..) => false,
        Con::Foreach { .. } | Con::ForeachRow { .. } | Con::UniqueArr(_) => true,
    }
}

/// The variables a constraint mentions, through nested `foreach` bodies too.
fn con_vars(c: &Con, out: &mut Vec<u32>) {
    match c {
        Con::Hard(n) | Con::Soft(n) => collect_vars(n, out),
        Con::Dist { guard, x, items } => {
            if let Some(g) = guard {
                collect_vars(g, out);
            }
            collect_vars(x, out);
            for i in items {
                collect_vars(&i.lo, out);
            }
        }
        Con::Order(a, b) => {
            out.extend(a);
            out.extend(b);
        }
        Con::DisableSoft(v, _) => out.push(*v),
        Con::Foreach { body, .. } => body.iter().for_each(|b| con_vars(b, out)),
        Con::ForeachRow { row, body, .. } => {
            collect_vars(row, out);
            body.iter().for_each(|b| con_vars(b, out));
        }
        Con::UniqueArr(_) => {}
    }
}

/// The run-time shape of the arrays being expanded.
struct Exp {
    /// The first element variable of each array (global numbering).
    base: Vec<usize>,
    lens: Vec<usize>,
    /// `(width, signed)` of the elements.
    ty: Vec<(u32, bool)>,
    /// The length of each row, for the elements array of a jagged array.
    rowlens: Vec<Option<Vec<usize>>>,
    /// Arrays whose elements are not variables yet (the stage that decides the row lengths):
    /// a constraint that names one is left out.
    dead: Vec<bool>,
}

/// The shape of the jagged arrays for a [`Prob::build`].
struct Jag {
    /// The stage that decides the row lengths: only the row-length arrays have elements.
    rows_stage: bool,
    /// The row lengths chosen for each row-length array (by array number; `None` for the rest).
    rows: Vec<Option<Vec<usize>>>,
}

/// The arrays whose elements a tree names.
fn node_arrs(n: &Node, out: &mut Vec<u32>) {
    match &n.k {
        K::Elem(k, i) => {
            out.push(*k);
            node_arrs(i, out);
        }
        K::Elem2(k, i, j) => {
            out.push(*k);
            node_arrs(i, out);
            node_arrs(j, out);
        }
        K::Red(_, k, w) => {
            out.push(*k);
            if let Some((_, e)) = w {
                node_arrs(e, out);
            }
        }
        K::Const(_) | K::WConst(_) | K::Var(_) | K::Arg(_) | K::Loop(_) => {}
        K::Un(_, a) | K::Cast(a) | K::Rep(_, a) | K::Fun(_, a) => node_arrs(a, out),
        K::Bin(_, a, b) | K::Sel(a, b) => {
            node_arrs(a, out);
            node_arrs(b, out);
        }
        K::Cond(a, b, c) => {
            node_arrs(a, out);
            node_arrs(b, out);
            node_arrs(c, out);
        }
        K::Cat(v) => v.iter().for_each(|x| node_arrs(x, out)),
        K::Inside(a, items) => {
            node_arrs(a, out);
            for it in items {
                match it {
                    Item::Val(v) => node_arrs(v, out),
                    Item::Range(l, h) => {
                        node_arrs(l, out);
                        node_arrs(h, out);
                    }
                    Item::Arr(_) => {}
                }
            }
        }
    }
}

/// The arrays whose elements a constraint names (through nested `foreach` bodies too).
fn con_arrs(c: &Con, out: &mut Vec<u32>) {
    match c {
        Con::Hard(n) | Con::Soft(n) => node_arrs(n, out),
        Con::Dist { guard, x, items } => {
            if let Some(g) = guard {
                node_arrs(g, out);
            }
            node_arrs(x, out);
            for i in items {
                node_arrs(&i.lo, out);
                if let Some(h) = &i.hi {
                    node_arrs(h, out);
                }
                node_arrs(&i.weight, out);
            }
        }
        Con::DisableSoft(_, g) => {
            if let Some(g) = g {
                node_arrs(g, out);
            }
        }
        Con::Order(..) => {}
        Con::Foreach { body, .. } => body.iter().for_each(|b| con_arrs(b, out)),
        Con::ForeachRow { row, body, .. } => {
            node_arrs(row, out);
            body.iter().for_each(|b| con_arrs(b, out));
        }
        Con::UniqueArr(_) => {}
    }
}

/// Does the constraint (not its `foreach` bodies, which are added one by one) name an array whose
/// elements are not variables?
fn con_names_dead(c: &Con, ex: &Exp) -> bool {
    let dead = |k: &u32| ex.dead.get(*k as usize).copied().unwrap_or(false);
    let mut v = Vec::new();
    match c {
        Con::Foreach { arr, .. } | Con::ForeachRow { arr, .. } | Con::UniqueArr(arr) => {
            return dead(arr);
        }
        Con::Order(..) => {}
        _ => con_arrs(c, &mut v),
    }
    v.iter().any(dead)
}

/// Replace array elements, loop variables and reductions by variables and constants.
fn expand(n: &Node, ex: &Exp, loops: &mut Vec<Option<Val>>) -> Node {
    let b = |x: &Node, loops: &mut Vec<Option<Val>>| Box::new(expand(x, ex, loops));
    let k = match &n.k {
        K::Const(_) | K::WConst(_) | K::Var(_) | K::Arg(_) => return n.clone(),
        K::Loop(sl) => {
            let v = loops.get(*sl as usize).copied().flatten().unwrap_or(0);
            return Node::konst(n.w, n.s, v);
        }
        K::Elem(arr, idx) => {
            let (base, len) = (ex.base[*arr as usize], ex.lens[*arr as usize]);
            let idx = expand(idx, ex, loops);
            if let K::Const(i) = idx.k {
                return if i >= 0 && (i as usize) < len {
                    Node::new(n.w, n.s, K::Var((base + i as usize) as u32))
                } else {
                    Node::konst(n.w, n.s, 0)
                };
            }
            let mut acc = Node::konst(n.w, n.s, 0);
            for i in (0..len).rev() {
                let cond = Node::bin(
                    Bin::Eq,
                    1,
                    false,
                    idx.clone(),
                    Node::konst(idx.w, idx.s, i as Val),
                );
                acc = Node::new(
                    n.w,
                    n.s,
                    K::Cond(
                        Box::new(cond),
                        Box::new(Node::new(n.w, n.s, K::Var((base + i) as u32))),
                        Box::new(acc),
                    ),
                );
            }
            return acc;
        }
        K::Elem2(arr, i, j) => {
            let k = *arr as usize;
            let base = ex.base[k];
            let Some(rl) = ex.rowlens.get(k).and_then(|r| r.as_ref()) else {
                return Node::konst(n.w, n.s, 0);
            };
            let (i, j) = (expand(i, ex, loops), expand(j, ex, loops));
            let mut off = Vec::with_capacity(rl.len());
            let mut at = base;
            for &l in rl {
                off.push(at);
                at += l;
            }
            if let (K::Const(ci), K::Const(cj)) = (&i.k, &j.k) {
                return match (usize::try_from(*ci), usize::try_from(*cj)) {
                    (Ok(r), Ok(c)) if r < rl.len() && c < rl[r] => {
                        Node::new(n.w, n.s, K::Var((off[r] + c) as u32))
                    }
                    _ => Node::konst(n.w, n.s, 0),
                };
            }
            let mut acc = Node::konst(n.w, n.s, 0);
            for r in (0..rl.len()).rev() {
                for c in (0..rl[r]).rev() {
                    let ci = Node::bin(
                        Bin::Eq,
                        1,
                        false,
                        i.clone(),
                        Node::konst(i.w, i.s, r as Val),
                    );
                    let cj = Node::bin(
                        Bin::Eq,
                        1,
                        false,
                        j.clone(),
                        Node::konst(j.w, j.s, c as Val),
                    );
                    let cond = Node::bin(Bin::LAnd, 1, false, ci, cj);
                    acc = Node::new(
                        n.w,
                        n.s,
                        K::Cond(
                            Box::new(cond),
                            Box::new(Node::new(n.w, n.s, K::Var((off[r] + c) as u32))),
                            Box::new(acc),
                        ),
                    );
                }
            }
            return acc;
        }
        K::Red(op, arr, with) => {
            let (base, len) = (ex.base[*arr as usize], ex.lens[*arr as usize]);
            let (ew, es) = ex.ty[*arr as usize];
            let ident: Val = match op {
                Red::Prod => 1,
                Red::And => -1,
                _ => 0,
            };
            let mut acc = Node::konst(n.w, n.s, ident);
            for i in 0..len {
                let term = match with {
                    Some((slot, e)) => {
                        if loops.len() <= *slot as usize {
                            loops.resize(*slot as usize + 1, None);
                        }
                        let saved = loops[*slot as usize];
                        loops[*slot as usize] = Some(i as Val);
                        let t = expand(e, ex, loops);
                        loops[*slot as usize] = saved;
                        t
                    }
                    None => Node::new(ew, es, K::Var((base + i) as u32)),
                };
                let term = Node::new(n.w, n.s, K::Cast(Box::new(term)));
                let bop = match op {
                    Red::Sum => Bin::Add,
                    Red::Prod => Bin::Mul,
                    Red::And => Bin::And,
                    Red::Or => Bin::Or,
                    Red::Xor => Bin::Xor,
                };
                acc = Node::bin(bop, n.w, n.s, acc, term);
            }
            return acc;
        }
        K::Un(op, a) => K::Un(*op, b(a, loops)),
        K::Bin(op, a, c) => K::Bin(*op, b(a, loops), b(c, loops)),
        K::Cond(c, a, d) => K::Cond(b(c, loops), b(a, loops), b(d, loops)),
        K::Cast(a) => K::Cast(b(a, loops)),
        K::Sel(a, l) => K::Sel(b(a, loops), b(l, loops)),
        K::Cat(v) => K::Cat(v.iter().map(|x| expand(x, ex, loops)).collect()),
        K::Rep(c, a) => K::Rep(*c, b(a, loops)),
        K::Fun(f, a) => K::Fun(*f, b(a, loops)),
        K::Inside(a, items) => K::Inside(
            b(a, loops),
            items
                .iter()
                .map(|it| match it {
                    Item::Val(v) => Item::Val(expand(v, ex, loops)),
                    Item::Range(l, h) => Item::Range(expand(l, ex, loops), expand(h, ex, loops)),
                    Item::Arr(i) => Item::Arr(*i),
                })
                .collect(),
        ),
    };
    Node::new(n.w, n.s, k)
}

/// Fold a tree without variables into a constant.
fn fold(r: Node) -> Node {
    let mut vs = Vec::new();
    collect_vars(&r, &mut vs);
    if vs.is_empty() && !r.is_const() && !mentions_arr(&r) && !tree_wide(&r) {
        let v = eval(&r, &[]);
        return Node::new(r.w, r.s, K::Const(v));
    }
    r
}

/// Does any node of the tree have a value wider than [`Val`] holds (a wide variable, constant or
/// operation)? Such a tree is never folded or searched: the exact solver blasts it.
fn tree_wide(n: &Node) -> bool {
    if n.w > MAXW || matches!(n.k, K::WConst(_)) {
        return true;
    }
    match &n.k {
        K::Const(_) | K::WConst(_) | K::Var(_) | K::Arg(_) | K::Loop(_) => false,
        K::Un(_, a) | K::Cast(a) | K::Rep(_, a) | K::Fun(_, a) | K::Elem(_, a) => tree_wide(a),
        K::Elem2(_, a, b) => tree_wide(a) || tree_wide(b),
        K::Bin(_, a, b) | K::Sel(a, b) => tree_wide(a) || tree_wide(b),
        K::Cond(a, b, c) => tree_wide(a) || tree_wide(b) || tree_wide(c),
        K::Cat(v) => v.iter().any(tree_wide),
        K::Inside(a, items) => {
            tree_wide(a)
                || items.iter().any(|it| match it {
                    Item::Val(v) => tree_wide(v),
                    Item::Range(l, h) => tree_wide(l) || tree_wide(h),
                    Item::Arr(_) => false,
                })
        }
        K::Red(_, _, w) => w.as_ref().is_some_and(|(_, e)| tree_wide(e)),
    }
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
    /// Variables wider than [`MAXW`] that constraints mention, solved exactly: `(var, limbs)`.
    pub wvals: Vec<(usize, Vec<u64>)>,
    /// The new randc history of each variable (`(var, used values)`).
    pub randc: Vec<(u32, Vec<u64>)>,
    /// Failure: the labelled blocks (numbered across the programs) of an unsatisfiable core.
    pub core: Vec<usize>,
    /// The elements of every dynamic array or queue (global numbering).
    pub arrays: Vec<Vec<Val>>,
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
    /// The element values of every array argument of each program (empty for the others).
    pub arr_args: &'a [Vec<Vec<Val>>],
    /// The limbs of every argument wider than [`MAXW`] (empty for the others), per program.
    pub wide_args: &'a [Vec<Vec<u64>>],
}

/// The constraint lists being collected.
struct Cons {
    hard: Vec<Node>,
    softs: Vec<(u32, Node)>,
    dists: Vec<DistInfo>,
    orders: Vec<(Vec<u32>, Vec<u32>)>,
    prio: u32,
}

impl Cons {
    fn node(&self, n: &Node, args: &[Val], ex: Option<&Exp>, loops: &mut Vec<Option<Val>>) -> Node {
        let r = resolve(n, args);
        match ex {
            Some(ex) => fold(expand(&r, ex, loops)),
            None => r,
        }
    }

    fn push_hard(&mut self, r: Node) -> Result<(), Unsat> {
        match r.k {
            K::Const(0) => Err(Unsat),
            K::Const(_) => Ok(()),
            _ => {
                self.hard.push(r);
                Ok(())
            }
        }
    }

    fn add(
        &mut self,
        c: &Con,
        args: &[Val],
        ex: Option<&Exp>,
        loops: &mut Vec<Option<Val>>,
    ) -> Result<(), Unsat> {
        // the first phase leaves out what names array elements
        if ex.is_none() && con_mentions_arr(c) {
            return Ok(());
        }
        if let Some(e) = ex
            && e.dead.iter().any(|d| *d)
            && con_names_dead(c, e)
        {
            return Ok(());
        }
        match c {
            Con::Hard(n) => {
                let r = self.node(n, args, ex, loops);
                self.push_hard(r)
            }
            Con::Soft(n) => {
                self.prio += 1;
                let r = self.node(n, args, ex, loops);
                if !matches!(r.k, K::Const(_)) {
                    self.softs.push((self.prio, r));
                }
                Ok(())
            }
            Con::DisableSoft(v, g) => {
                self.prio += 1;
                // a guard that is false once the arguments are known leaves the softs alone
                if let Some(g) = g
                    && matches!(self.node(g, args, ex, loops).k, K::Const(0))
                {
                    return Ok(());
                }
                let v = *v;
                self.softs.retain(|(_, n)| {
                    let mut vs = Vec::new();
                    collect_vars(n, &mut vs);
                    !vs.contains(&v)
                });
                Ok(())
            }
            Con::Order(a, b) => {
                self.orders.push((a.clone(), b.clone()));
                Ok(())
            }
            Con::Dist { guard, x, items } => {
                let x = self.node(x, args, ex, loops);
                let guard = guard.as_ref().map(|g| self.node(g, args, ex, loops));
                let mut ditems: Vec<(Val, Val, f64)> = Vec::new();
                let mut inside: Vec<Item> = Vec::new();
                let mut dyn_items: Vec<(Item, f64)> = Vec::new();
                for it in items {
                    let lo = self.node(&it.lo, args, ex, loops);
                    let hi = it.hi.as_ref().map(|h| self.node(h, args, ex, loops));
                    let w = self.node(&it.weight, args, ex, loops);
                    // a weight that is itself random is taken as 1
                    let wv = match &w.k {
                        K::Const(v) => *v,
                        _ => 1,
                    };
                    let konst_hi = match &hi {
                        Some(h) => matches!(h.k, K::Const(_)),
                        None => true,
                    };
                    let K::Const(lov) = &lo.k else {
                        // an item that mentions a random variable: a member of the set, and a
                        // choice the weight applies to as a whole
                        if wv > 0 {
                            let item = match hi {
                                Some(h) => Item::Range(lo, h),
                                None => Item::Val(lo),
                            };
                            inside.push(item.clone());
                            dyn_items.push((item, wv as f64));
                        }
                        continue;
                    };
                    if !konst_hi {
                        if wv > 0 {
                            let item = Item::Range(lo.clone(), hi.clone().expect("a range"));
                            inside.push(item.clone());
                            dyn_items.push((item, wv as f64));
                        }
                        continue;
                    }
                    let hiv = match &hi {
                        Some(h) => match h.k {
                            K::Const(v) => v,
                            _ => continue,
                        },
                        None => *lov,
                    };
                    if hiv < *lov || wv <= 0 {
                        continue;
                    }
                    let count = (hiv - *lov) as f64 + 1.0;
                    let pw = if it.per_range {
                        wv as f64 / count
                    } else {
                        wv as f64
                    };
                    ditems.push((*lov, hiv, pw));
                    inside.push(Item::Range(
                        Node::konst(x.w, x.s, *lov),
                        Node::konst(x.w, x.s, hiv),
                    ));
                }
                // no positive weight at all: the dist leaves the variable unconstrained
                if ditems.is_empty() && dyn_items.is_empty() && !items.is_empty() {
                    return Ok(());
                }
                let member = Node::new(1, false, K::Inside(Box::new(x.clone()), inside));
                let cons = match &guard {
                    Some(g) => Node::bin(Bin::Impl, 1, false, g.clone(), member),
                    None => member,
                };
                self.push_hard(cons)?;
                if let Some(v) = peel_plain_var(&x) {
                    self.dists.push(DistInfo {
                        var: v,
                        guard,
                        items: ditems,
                        dyn_items,
                    });
                }
                Ok(())
            }
            Con::Foreach { arr, slot, body } => {
                let Some(ex) = ex else { return Ok(()) };
                let len = ex.lens.get(*arr as usize).copied().unwrap_or(0);
                if loops.len() <= *slot as usize {
                    loops.resize(*slot as usize + 1, None);
                }
                for i in 0..len {
                    loops[*slot as usize] = Some(i as Val);
                    for b in body {
                        self.add(b, args, Some(ex), loops)?;
                    }
                }
                loops[*slot as usize] = None;
                Ok(())
            }
            Con::ForeachRow {
                arr,
                row,
                slot,
                body,
            } => {
                let Some(ex) = ex else { return Ok(()) };
                let K::Const(ri) = self.node(row, args, Some(ex), loops).k else {
                    return Ok(());
                };
                let len = ex
                    .rowlens
                    .get(*arr as usize)
                    .and_then(|r| r.as_ref())
                    .and_then(|rl| usize::try_from(ri).ok().and_then(|r| rl.get(r)))
                    .copied()
                    .unwrap_or(0);
                if loops.len() <= *slot as usize {
                    loops.resize(*slot as usize + 1, None);
                }
                for i in 0..len {
                    loops[*slot as usize] = Some(i as Val);
                    for b in body {
                        self.add(b, args, Some(ex), loops)?;
                    }
                }
                loops[*slot as usize] = None;
                Ok(())
            }
            Con::UniqueArr(arr) => {
                let Some(ex) = ex else { return Ok(()) };
                let (base, len) = (ex.base[*arr as usize], ex.lens[*arr as usize]);
                let (w, s) = ex.ty[*arr as usize];
                for i in 0..len {
                    for j in i + 1..len {
                        let a = Node::new(w, s, K::Var((base + i) as u32));
                        let b = Node::new(w, s, K::Var((base + j) as u32));
                        self.push_hard(Node::bin(Bin::Ne, 1, false, a, b))?;
                    }
                }
                Ok(())
            }
        }
    }
}

impl Prob {
    /// The problem of the programs. `sizes` is `None` for the first phase (the constraints
    /// that name no array element: it only decides the sizes of the arrays) and the chosen
    /// sizes for the second, where the elements are variables and every constraint is in.
    fn build(inp: &Input<'_>, sizes: Option<&[usize]>, jag: Option<&Jag>) -> Result<Prob, Unsat> {
        // Variables of all programs in order, and the arrays.
        let mut vars: Vec<VarInfo> = Vec::new();
        let mut only: Option<Vec<u32>> = None;
        let mut arrays: Vec<(ArrDecl, usize)> = Vec::new();
        let mut size_mentioned: Vec<u32> = Vec::new();
        // the arrays whose elements a constraint names (a row length is random only then)
        let mut arr_mentioned: Vec<u32> = Vec::new();
        for p in inp.progs.iter() {
            for b in &p.blocks {
                for c in &b.cons {
                    con_vars(c, &mut size_mentioned);
                    if jag.is_some() {
                        con_arrs(c, &mut arr_mentioned);
                    }
                }
            }
        }
        for (pi, p) in inp.progs.iter().enumerate() {
            for d in &p.vars {
                let args = &inp.args[pi];
                let cur = args.get(d.cur as usize).copied().unwrap_or(0);
                let mode_on = d
                    .mode
                    .is_none_or(|m| args.get(m as usize).copied().unwrap_or(1) != 0);
                // the size of an array is random only when a constraint speaks of it
                let size_ok = d.size_of.is_none() || size_mentioned.contains(&(vars.len() as u32));
                vars.push(VarInfo {
                    w: d.w,
                    s: d.s,
                    active: mode_on && size_ok,
                    randc: d.randc,
                    cur: wrap(cur, d.w, d.s),
                    curw: if d.w > MAXW {
                        inp.wide_args
                            .get(pi)
                            .and_then(|a| a.get(d.cur as usize))
                            .cloned()
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    },
                    wide: d.w > MAXW,
                    size: d.size_of.is_some(),
                });
            }
            for a in &p.arrays {
                arrays.push((a.clone(), pi));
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
        let _nstatic = vars.len();
        // the sizes are fixed in the second phase; their elements join the variables
        let mut exp: Option<Exp> = None;
        let mut elem_base = Vec::new();
        let mut lens = Vec::new();
        if let Some(sz) = sizes {
            let mut ex = Exp {
                base: Vec::new(),
                lens: Vec::new(),
                ty: Vec::new(),
                rowlens: Vec::new(),
                dead: Vec::new(),
            };
            for (k, (a, pi)) in arrays.iter().enumerate() {
                let rows_stage = jag.is_some_and(|j| j.rows_stage);
                // (the stage that decides the row lengths gives the other arrays no elements)
                let dead = rows_stage && !a.is_rows;
                let len = if dead {
                    0
                } else {
                    sz.get(k).copied().unwrap_or(0)
                };
                let fixed_rows = jag
                    .filter(|j| !j.rows_stage && a.is_rows)
                    .and_then(|j| j.rows.get(k))
                    .and_then(|r| r.as_ref());
                let row_random = a.is_rows && rows_stage && arr_mentioned.contains(&(k as u32));
                let args = &inp.args[*pi];
                let on = a
                    .mode
                    .is_none_or(|m| args.get(m as usize).copied().unwrap_or(1) != 0);
                let cur = inp
                    .arr_args
                    .get(*pi)
                    .and_then(|v| v.get(a.cur as usize))
                    .cloned()
                    .unwrap_or_default();
                if let Some(v) = vars.get_mut(a.size_var as usize) {
                    v.active = false;
                    v.cur = len as Val;
                }
                ex.base.push(vars.len());
                ex.lens.push(len);
                ex.ty.push((a.w, a.s));
                ex.dead.push(dead);
                ex.rowlens.push(match (a.rows, jag) {
                    (Some(r), Some(j)) if !rows_stage => {
                        j.rows.get(r as usize).and_then(|x| x.clone())
                    }
                    _ => None,
                });
                for j in 0..len {
                    let curv = match fixed_rows {
                        Some(rl) => rl.get(j).copied().unwrap_or(0) as Val,
                        None => match a.fixed_row {
                            Some(m) => Val::from(m),
                            None => cur.get(j).copied().unwrap_or(0),
                        },
                    };
                    vars.push(VarInfo {
                        w: a.w,
                        s: a.s,
                        active: if a.is_rows {
                            row_random && on && only.is_none()
                        } else {
                            on && only.is_none()
                        },
                        randc: false,
                        cur: wrap(curv, a.w, a.s),
                        curw: Vec::new(),
                        wide: a.w > MAXW,
                        size: a.is_rows,
                    });
                }
            }
            elem_base = ex.base.clone();
            lens = ex.lens.clone();
            exp = Some(ex);
        }
        let nv = vars.len();
        let mut st = Cons {
            hard: Vec::new(),
            softs: Vec::new(),
            dists: Vec::new(),
            orders: Vec::new(),
            prio: 0,
        };
        let mut bi = 0usize;
        for (pi, p) in inp.progs.iter().enumerate() {
            let args = &inp.args[pi];
            CUR_WIDE.with(|w| *w.borrow_mut() = inp.wide_args.get(pi).cloned().unwrap_or_default());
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
                let mut loops: Vec<Option<Val>> = Vec::new();
                for c in &blk.cons {
                    st.add(c, args, exp.as_ref(), &mut loops)?;
                }
            }
        }
        let Cons {
            hard,
            softs,
            dists,
            orders,
            ..
        } = st;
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
        let mut defined = vec![false; nv];
        for n in &hard {
            if let K::Bin(Bin::Eq, a, b) = &n.k {
                for (x, y) in [(a, b), (b, a)] {
                    if let Some(v) = peel_plain_var(x) {
                        let mut vs = Vec::new();
                        collect_vars(y, &mut vs);
                        vs.sort_unstable();
                        vs.dedup();
                        if vs.len() >= 2
                            && !vs.contains(&(v as u32))
                            && let Some(d) = defined.get_mut(v)
                        {
                            *d = true;
                        }
                    }
                }
            }
        }
        let wide_nodes = hard.iter().any(tree_wide)
            || softs.iter().any(|(_, n)| tree_wide(n))
            || dists
                .iter()
                .any(|d| d.guard.as_ref().is_some_and(tree_wide));
        Ok(Prob {
            wide_nodes,
            wsol: Default::default(),
            defined,
            vars,
            hard,
            softs,
            dists,
            level,
            elem_base,
            lens,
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
                    let (lo, mut hi) = bounds(v.w, v.s);
                    if v.size {
                        hi = hi.min(SIZE_CAP as Val);
                    }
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

/// Bits of a variable that an unconditional hard constraint pins: `(mask, value, width, signed)`.
type Known = Option<(u128, u128, u32, bool)>;

/// Collect the bit patterns that the unconditional constraint `n` fixes (`x[l +: w] == c`,
/// `x & m == c`, `x % 2^k == c`, joined by `&&`): drawing a value that already has those bits
/// keeps alignment-style constraints from exhausting the search.
fn known_bits(n: &Node, target: usize, vars: &[VarInfo], doms: &[Dom], out: &mut Known) {
    // a constant for now: a literal, or something the propagation has narrowed to one value
    let konst = |x: &Node| match &x.k {
        K::Const(c) => Some(*c),
        _ => {
            let iv = fwd(x, doms);
            (iv.0 == iv.1).then_some(iv.0)
        }
    };
    let full = |w: u32| {
        if w >= 128 {
            u128::MAX
        } else {
            (1u128 << w) - 1
        }
    };
    match &n.k {
        K::Bin(Bin::LAnd, a, b) => {
            known_bits(a, target, vars, doms, out);
            known_bits(b, target, vars, doms, out);
        }
        K::Bin(Bin::Eq, a, b) => {
            let (x, c) = match (konst(a), konst(b)) {
                (None, Some(c)) => (&**a, c),
                (Some(c), None) => (&**b, c),
                _ => return,
            };
            let mut add = |v: usize, mask: u128, val: u128| {
                if v != target {
                    return;
                }
                let Some(vi) = vars.get(v) else { return };
                if !vi.active || vi.wide {
                    return;
                }
                let m = mask & full(vi.w);
                let cur = out.map_or((0, 0), |k| (k.0, k.1));
                // a conflict between two patterns is left to the search
                if cur.0 & m & (cur.1 ^ val) != 0 {
                    return;
                }
                *out = Some((cur.0 | m, (cur.1 & !m) | (val & m), vi.w, vi.s));
            };
            match &x.k {
                K::Sel(a, l) => {
                    if let (Some(v), K::Const(lsb)) = (peel_plain_var(a), &l.k)
                        && (0..120).contains(lsb)
                        && x.w < 120
                    {
                        let m = full(x.w) << *lsb as u32;
                        add(v, m, (ubits(c, x.w) << *lsb as u32) & m);
                    }
                }
                K::Bin(Bin::And, a, b) => {
                    let (v, m) = match (peel_plain_var(a), konst(b), peel_plain_var(b), konst(a)) {
                        (Some(v), Some(m), _, _) => (v, m),
                        (_, _, Some(v), Some(m)) => (v, m),
                        _ => return,
                    };
                    let m = ubits(m, x.w);
                    let cu = ubits(c, x.w);
                    if cu & !m == 0 {
                        add(v, m, cu);
                    }
                }
                K::Bin(op @ (Bin::Shl | Bin::Shr), a, b) => {
                    // `(x << k) == c`: the low `w - k` bits of x are `c >> k`; `(x >> k) == c`:
                    // the bits of x from `k` up are `c`
                    if let (Some(v), Some(k)) = (peel_plain_var(a), konst(b))
                        && (0..i128::from(a.w)).contains(&k)
                        && a.w < 120
                        && !a.s
                    {
                        let k = k as u32;
                        let cu = ubits(c, x.w);
                        if *op == Bin::Shl && cu & full(k) == 0 {
                            let m = full(a.w - k);
                            add(v, m, (cu >> k) & m);
                        } else if *op == Bin::Shr && cu >> (a.w - k) == 0 {
                            add(v, full(a.w - k) << k, cu << k);
                        }
                    }
                }
                K::Bin(Bin::Mod, a, b) => {
                    if let (Some(v), Some(k)) = (peel_plain_var(a), konst(b))
                        && k > 0
                        && (k & (k - 1)) == 0
                        && (0..k).contains(&c)
                        && !vars.get(v).is_some_and(|vi| vi.s)
                    {
                        add(v, (k - 1) as u128, c as u128);
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}

struct Search<'a> {
    vars: &'a [VarInfo],
    dists: &'a [DistInfo],
    level: &'a [i32],
    defined: &'a [bool],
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
                for (c, q) in inq.iter_mut().enumerate() {
                    queue.push(c);
                    *q = true;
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
            // an item that holds a random expression: the values its expression can still take
            // now (`x dist { y :/ 90, ... }` with `y` not yet drawn), weighed as a whole
            for (item, w) in &di.dyn_items {
                let (lo, hi) = match item {
                    Item::Val(n) => {
                        let iv = fwd(n, doms);
                        (iv.0, iv.1)
                    }
                    Item::Range(l, h) => (fwd(l, doms).0, fwd(h, doms).1),
                    Item::Arr(_) => continue,
                };
                let mut x = d.clone();
                x.intersect(lo, hi);
                if x.is_empty() {
                    continue;
                }
                total += *w;
                parts.push((x, *w));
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
        let x = d.nth(below(self.rng, d.size()));
        let mut known: Known = None;
        for n in &self.hard {
            known_bits(n, v, self.vars, doms, &mut known);
        }
        if let Some((m, val, w, sg)) = known {
            // the same value with the pinned bits forced
            let u = (ubits(x, w) & !m) | val;
            let y = wrap(u as i128, w, sg);
            if d.contains(y) {
                return y;
            }
        }
        x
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
                    let (db, di) = (self.defined[b], self.defined[i]);
                    if li < lb
                        || (li == lb && (!di && db || (di == db && d.size() < doms[b].size())))
                    {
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
            let mut x = self.draw(v, &d, &doms);
            if (6..10).contains(&tries) {
                // after a few misses try the corner values: many systems that random draws
                // cannot hit (a product that wraps, a mask) are satisfied by 0, 1 or a bound
                let c = [0, 1, d.lo(), d.hi()][(tries - 6) as usize];
                if d.contains(c) {
                    x = c;
                }
            }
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

/// True when the joint distribution of the solutions matters and the exact sampler can deliver
/// the uniform one cheaply: some constraint couples two random variables, nothing orders them
/// (`solve before`), no `dist` weights or `randc` cycle apply, and the random bits are few.
fn uniform_needs_exact(p: &Prob, hard: &[&Node]) -> bool {
    if !p.dists.is_empty() || p.level.iter().any(|&l| l != 0) {
        return false;
    }
    let mut bits = 0u32;
    for v in &p.vars {
        if v.active && !v.wide {
            if v.randc {
                return false;
            }
            bits += v.w;
        }
    }
    if bits == 0 || bits > 24 {
        return false;
    }
    hard.iter().any(|n| {
        let mut vs = Vec::new();
        collect_vars(n, &mut vs);
        vs.sort_unstable();
        vs.dedup();
        vs.iter()
            .filter(|&&v| p.vars.get(v as usize).is_some_and(|x| x.active))
            .count()
            >= 2
    })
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
    if p.wide_nodes {
        // the search's domains are `Val` intervals: a constraint over wider values is exact only
        let mut ws = Vec::new();
        let r = blast::solve_exact_w(&p.vars, &hard, &p.dists, &p.level, used, rng, &mut ws);
        if r.is_some() {
            *p.wsol.borrow_mut() = ws;
        }
        return r;
    }
    if std::env::var_os("CARC_SOLVER_NOSAT").is_none() && uniform_needs_exact(p, &hard) {
        // 18.5.9: coupled constraints over few bits are sampled uniformly over the legal
        // combinations (drawing variable by variable is not uniform for them)
        if let Some(r) = blast::solve_exact(&p.vars, &hard, &p.dists, &p.level, used, rng) {
            return Some(r);
        }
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
        vars: &p.vars,
        dists: &p.dists,
        level: &p.level,
        defined: &p.defined,
        watch,
        hard,
        rng,
        budget: 20_000 + 400 * p.vars.len() as u64,
    };
    let mut doms = p.initial_doms(used);
    let r = if s.propagate(&mut doms, None) {
        s.dfs(doms)
    } else {
        None
    };
    if r.is_some() || std::env::var_os("CARC_SOLVER_NOSAT").is_some() {
        // (CARC_SOLVER_NOSAT: measurement knob, the search alone as before the exact solver)
        return r;
    }
    // The search is sound but incomplete: what it could not solve goes to the exact solver.
    let hard = s.hard.clone();
    blast::solve_exact(&p.vars, &hard, &p.dists, &p.level, used, s.rng)
}

/// The largest size the solver gives a dynamic array or queue.
const SIZE_CAP: usize = 4096;

/// The current element values of the array `k` (global numbering).
fn array_cur<'a>(inp: &'a Input<'_>, k: usize) -> &'a [Val] {
    let mut n = k;
    for (pi, p) in inp.progs.iter().enumerate() {
        if n < p.arrays.len() {
            return inp
                .arr_args
                .get(pi)
                .and_then(|v| v.get(p.arrays[n].cur as usize))
                .map_or(&[], |v| v.as_slice());
        }
        n -= p.arrays.len();
    }
    &[]
}

/// Randomize: the values of the variables and arrays, or the current ones with `ok` false for
/// a constraint system with no solution.
pub fn randomize(inp: &Input<'_>, rng: &mut dyn Rng64) -> Outcome {
    let narr: usize = inp.progs.iter().map(|p| p.arrays.len()).sum();
    if narr == 0 {
        return attempt(inp, rng, None, None).unwrap_or_else(|| failed(inp));
    }
    // Phase one chooses the sizes of the arrays (from the constraints that name no element);
    // phase two solves everything for those sizes. A size that leaves the elements without
    // a solution is drawn again.
    for _ in 0..8 {
        let Ok(p1) = Prob::build(inp, None, None) else {
            break;
        };
        let used = HashMap::new();
        let Some(sol) = solve_prob(&p1, &[], &used, rng) else {
            break;
        };
        let mut sizes = Vec::with_capacity(narr);
        let mut random_sizes = false;
        let mut k = 0usize;
        let mut vbase = 0usize;
        for p in inp.progs.iter() {
            for a in &p.arrays {
                let sv = a.size_var as usize;
                let n = if p1.vars.get(sv).is_some_and(|v| v.active) {
                    random_sizes = true;
                    sol[sv].clamp(0, SIZE_CAP as Val) as usize
                } else {
                    array_cur(inp, k).len()
                };
                sizes.push(n);
                k += 1;
            }
            vbase += p.vars.len();
        }
        let _ = vbase;
        // multi-dimensional arrays: the row lengths come between the sizes and the elements
        let mut jag = None;
        let mut random_rows = false;
        if inp.progs.iter().any(|p| p.arrays.iter().any(|a| a.is_rows)) {
            match solve_rows(inp, rng, &mut sizes) {
                Some((j, r)) => {
                    jag = Some(j);
                    random_rows = r;
                }
                None => {
                    if !random_sizes {
                        break;
                    }
                    continue;
                }
            }
        }
        if let Some(o) = attempt(inp, rng, Some(&sizes), jag.as_ref()) {
            return o;
        }
        if !random_sizes && !random_rows {
            break;
        }
    }
    failed(inp)
}

/// The total number of elements the solver gives a multi-dimensional array.
const FLAT_CAP: usize = 1 << 18;

/// The row lengths of the multi-dimensional arrays, for the outer sizes `sizes`: random for the
/// arrays whose row lengths a constraint names (those that name no element of another array are
/// solved together), else the current ones. Sets the sizes of the element arrays. The flag says
/// whether a row length was drawn.
fn solve_rows(inp: &Input<'_>, rng: &mut dyn Rng64, sizes: &mut [usize]) -> Option<(Jag, bool)> {
    let decls: Vec<ArrDecl> = inp
        .progs
        .iter()
        .flat_map(|p| p.arrays.iter().cloned())
        .collect();
    let mut named: Vec<u32> = Vec::new();
    for p in inp.progs.iter() {
        for b in &p.blocks {
            for c in &b.cons {
                con_arrs(c, &mut named);
            }
        }
    }
    let any_named = decls
        .iter()
        .enumerate()
        .any(|(k, a)| a.is_rows && named.contains(&(k as u32)));
    let mut rows: Vec<Option<Vec<usize>>> = vec![None; decls.len()];
    let mut random = false;
    let mut sol: Option<(Prob, Vec<Val>)> = None;
    if any_named {
        let stage = Jag {
            rows_stage: true,
            rows: Vec::new(),
        };
        let prob = Prob::build(inp, Some(sizes), Some(&stage)).ok()?;
        let active = decls.iter().enumerate().any(|(k, a)| {
            a.is_rows
                && prob.vars[prob.elem_base[k]..prob.elem_base[k] + prob.lens[k]]
                    .iter()
                    .any(|v| v.active)
        });
        if active {
            random = true;
            let used = HashMap::new();
            let all: Vec<usize> = (0..prob.softs.len()).collect();
            let s = solve_prob(&prob, &all, &used, rng)
                .or_else(|| solve_prob(&prob, &[], &used, rng))?;
            sol = Some((prob, s));
        } else {
            let s: Vec<Val> = prob.vars.iter().map(|v| v.cur).collect();
            sol = Some((prob, s));
        }
    }
    for (k, a) in decls.iter().enumerate() {
        if !a.is_rows {
            continue;
        }
        let n = sizes[k];
        let lens: Vec<usize> = match &sol {
            Some((prob, s)) => (0..n)
                .map(|i| s[prob.elem_base[k] + i].clamp(0, SIZE_CAP as Val) as usize)
                .collect(),
            None => {
                let cur = array_cur(inp, k);
                (0..n)
                    .map(|i| match a.fixed_row {
                        Some(m) => m as usize,
                        None => cur.get(i).copied().unwrap_or(0).clamp(0, SIZE_CAP as Val) as usize,
                    })
                    .collect()
            }
        };
        rows[k] = Some(lens);
    }
    for (k, a) in decls.iter().enumerate() {
        if let Some(r) = a.rows {
            let total: usize = rows
                .get(r as usize)
                .and_then(|x| x.as_ref())
                .map_or(0, |l| l.iter().sum());
            if total > FLAT_CAP {
                return None;
            }
            sizes[k] = total;
        }
    }
    Some((
        Jag {
            rows_stage: false,
            rows,
        },
        random,
    ))
}

/// One solve of the programs (for the array sizes `sizes`, when there are arrays).
fn attempt(
    inp: &Input<'_>,
    rng: &mut dyn Rng64,
    sizes: Option<&[usize]>,
    jag: Option<&Jag>,
) -> Option<Outcome> {
    let nvars_total: usize = inp.progs.iter().map(|p| p.vars.len()).sum();
    let mut vals: Vec<Val> = vec![0; nvars_total];
    let prob = Prob::build(inp, sizes, jag).ok()?;
    for (i, v) in prob.vars.iter().take(nvars_total).enumerate() {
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
    let sol = sol?;
    let mut wide = Vec::new();
    let wvals: Vec<(usize, Vec<u64>)> = prob.wsol.take();
    let mut randc: Vec<(u32, Vec<u64>)> = Vec::new();
    for (i, v) in prob.vars.iter().enumerate() {
        if i >= nvars_total {
            break;
        }
        vals[i] = sol[i];
        if v.wide && v.active && !wvals.iter().any(|(k, _)| *k == i) {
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
    let arrays = (0..prob.lens.len())
        .map(|k| sol[prob.elem_base[k]..prob.elem_base[k] + prob.lens[k]].to_vec())
        .collect();
    Some(Outcome {
        ok: true,
        vals,
        wide,
        wvals,
        randc,
        core: Vec::new(),
        arrays,
    })
}

fn failed(inp: &Input<'_>) -> Outcome {
    let n: usize = inp.progs.iter().map(|p| p.vars.len()).sum();
    let mut vals = vec![0; n];
    let mut k = 0;
    let mut arrays = Vec::new();
    for (pi, p) in inp.progs.iter().enumerate() {
        for d in &p.vars {
            vals[k] = wrap(
                inp.args[pi].get(d.cur as usize).copied().unwrap_or(0),
                d.w,
                d.s,
            );
            k += 1;
        }
        for a in &p.arrays {
            arrays.push(
                inp.arr_args
                    .get(pi)
                    .and_then(|v| v.get(a.cur as usize))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
    }
    Outcome {
        ok: false,
        vals,
        wide: Vec::new(),
        wvals: Vec::new(),
        randc: inp.randc.to_vec(),
        core: unsat_core(inp),
        arrays,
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
            arr_args: inp.arr_args,
            wide_args: inp.wide_args,
        };
        match Prob::build(&sub, None, None) {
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

fn map_items(n: &Node, arrs: &[Vec<Val>], p: &Prog) -> Node {
    let b = |x: &Node| Box::new(map_items(x, arrs, p));
    let k = match &n.k {
        K::Const(_) | K::WConst(_) | K::Var(_) | K::Arg(_) | K::Loop(_) => return n.clone(),
        K::Un(o, a) => K::Un(*o, b(a)),
        K::Bin(o, a, c) => K::Bin(*o, b(a), b(c)),
        K::Cond(c, a, d) => K::Cond(b(c), b(a), b(d)),
        K::Cast(a) => K::Cast(b(a)),
        K::Sel(a, l) => K::Sel(b(a), b(l)),
        K::Cat(v) => K::Cat(v.iter().map(|x| map_items(x, arrs, p)).collect()),
        K::Rep(c, a) => K::Rep(*c, b(a)),
        K::Fun(f, a) => K::Fun(*f, b(a)),
        K::Elem(arr, i) => K::Elem(*arr, b(i)),
        K::Elem2(arr, i, j) => K::Elem2(*arr, b(i), b(j)),
        K::Red(op, arr, w) => K::Red(*op, *arr, w.as_ref().map(|(sl, e)| (*sl, b(e)))),
        K::Inside(a, items) => {
            let mut out = Vec::new();
            for it in items {
                match it {
                    Item::Val(v) => out.push(Item::Val(map_items(v, arrs, p))),
                    Item::Range(l, h) => {
                        out.push(Item::Range(map_items(l, arrs, p), map_items(h, arrs, p)));
                    }
                    Item::Arr(i) => {
                        let (w, sg) = p.args.get(*i as usize).copied().unwrap_or((32, false));
                        let ew = w & !ARG_ARRAY;
                        for &v in arrs.get(*i as usize).map_or(&[][..], |x| x.as_slice()) {
                            out.push(Item::Val(Node::konst(ew, sg, v)));
                        }
                    }
                }
            }
            K::Inside(b(a), out)
        }
    };
    Node { w: n.w, s: n.s, k }
}

fn map_con(c: &Con, arrs: &[Vec<Val>], p: &Prog) -> Con {
    let m = |n: &Node| map_items(n, arrs, p);
    match c {
        Con::Hard(n) => Con::Hard(m(n)),
        Con::Soft(n) => Con::Soft(m(n)),
        Con::Dist { guard, x, items } => Con::Dist {
            guard: guard.as_ref().map(m),
            x: m(x),
            items: items
                .iter()
                .map(|d| DItem {
                    lo: m(&d.lo),
                    hi: d.hi.as_ref().map(m),
                    weight: m(&d.weight),
                    per_range: d.per_range,
                })
                .collect(),
        },
        Con::DisableSoft(v, g) => Con::DisableSoft(*v, g.as_ref().map(m)),
        Con::Foreach { arr, slot, body } => Con::Foreach {
            arr: *arr,
            slot: *slot,
            body: body.iter().map(|c| map_con(c, arrs, p)).collect(),
        },
        Con::ForeachRow {
            arr,
            row,
            slot,
            body,
        } => Con::ForeachRow {
            arr: *arr,
            row: m(row),
            slot: *slot,
            body: body.iter().map(|c| map_con(c, arrs, p)).collect(),
        },
        other => other.clone(),
    }
}

fn has_arr_item(n: &Node) -> bool {
    match &n.k {
        K::Inside(a, items) => {
            has_arr_item(a)
                || items.iter().any(|it| match it {
                    Item::Arr(_) => true,
                    Item::Val(v) => has_arr_item(v),
                    Item::Range(l, h) => has_arr_item(l) || has_arr_item(h),
                })
        }
        K::Un(_, a) | K::Cast(a) | K::Rep(_, a) | K::Fun(_, a) | K::Elem(_, a) => has_arr_item(a),
        K::Elem2(_, a, b) => has_arr_item(a) || has_arr_item(b),
        K::Bin(_, a, b) | K::Sel(a, b) => has_arr_item(a) || has_arr_item(b),
        K::Cond(a, b, c) => has_arr_item(a) || has_arr_item(b) || has_arr_item(c),
        K::Cat(v) => v.iter().any(has_arr_item),
        K::Red(_, _, w) => w.as_ref().is_some_and(|(_, e)| has_arr_item(e)),
        K::Const(_) | K::WConst(_) | K::Var(_) | K::Arg(_) | K::Loop(_) => false,
    }
}

fn con_has_arr_item(c: &Con) -> bool {
    match c {
        Con::Hard(n) | Con::Soft(n) => has_arr_item(n),
        Con::Dist { guard, x, items } => {
            guard.as_ref().is_some_and(has_arr_item)
                || has_arr_item(x)
                || items.iter().any(|d| has_arr_item(&d.lo))
        }
        Con::DisableSoft(_, g) => g.as_ref().is_some_and(has_arr_item),
        Con::Foreach { body, .. } | Con::ForeachRow { body, .. } => {
            body.iter().any(con_has_arr_item)
        }
        _ => false,
    }
}

/// `inside {arr}` over an array argument: one `Val` item per element of the array `arrs[i]`.
/// `None` when the program has no such item.
pub fn expand_arr_items(p: &Prog, arrs: &[Vec<Val>]) -> Option<Prog> {
    if !p.blocks.iter().any(|b| b.cons.iter().any(con_has_arr_item)) {
        return None;
    }
    let mut q = p.clone();
    for b in &mut q.blocks {
        b.cons = b.cons.iter().map(|c| map_con(c, arrs, p)).collect();
    }
    Some(q)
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
            arrays: Vec::new(),
            vars: vars
                .iter()
                .enumerate()
                .map(|(i, &(w, s, randc))| VarDecl {
                    w,
                    s,
                    randc,
                    cur: i as u32,
                    mode: None,
                    size_of: None,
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
                arr_args: &[],
                wide_args: &[],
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
    fn variables_and_constants_wider_than_120_bits() {
        // x 200 bits: x[199:136] == 0xabcd, x > 2^199 - 1 is false, x + 1 != 0, ^x == 1
        let x = var(0, 200, false);
        let sel = |lo: i128, w: u32| {
            Node::new(
                w,
                false,
                K::Sel(Box::new(x.clone()), Box::new(Node::konst(8, false, lo))),
            )
        };
        let big = Node::new(200, false, K::WConst(vec![0, 0, 0, 1 << 7]));
        let p = prog(
            &[(200, false, false)],
            vec![
                Con::Hard(Node::bin(
                    Bin::Eq,
                    1,
                    false,
                    sel(136, 64),
                    c(0xabcd, 64, false),
                )),
                Con::Hard(Node::bin(Bin::Lt, 1, false, x.clone(), big.clone())),
                Con::Hard(Node::new(1, false, K::Un(Un::RXor, Box::new(x.clone())))),
                Con::Hard(Node::bin(Bin::Gt, 1, false, sel(0, 64), c(7, 64, false))),
            ],
        );
        let t = p.to_text();
        assert_eq!(t, Prog::parse(&t).unwrap().to_text());
        let mut seen = std::collections::HashSet::new();
        for seed in 0..20 {
            let mut o = run(&p, seed, &[]);
            assert!(o.ok);
            let l = o.wvals.pop().expect("a wide solution").1;
            assert_eq!(l.len(), 4);
            let hi = (u128::from(l[3]) << 64 | u128::from(l[2])) >> 8;
            assert_eq!(hi as u64, 0xabcd);
            assert!(l[3] >> 7 == 0, "below 2^199");
            assert!(l[0] > 7);
            let ones: u32 = l.iter().map(|x| x.count_ones()).sum();
            assert_eq!(ones % 2, 1);
            seen.insert(l[0]);
        }
        assert!(seen.len() > 10);
        // unsatisfiable: x < 5 && x > 9
        let q = prog(
            &[(200, false, false)],
            vec![
                Con::Hard(Node::bin(
                    Bin::Lt,
                    1,
                    false,
                    x.clone(),
                    Node::new(200, false, K::WConst(vec![5, 0, 0, 0])),
                )),
                Con::Hard(Node::bin(
                    Bin::Gt,
                    1,
                    false,
                    x.clone(),
                    Node::new(200, false, K::WConst(vec![9, 0, 0, 0])),
                )),
            ],
        );
        assert!(!run(&q, 1, &[]).ok);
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
    fn reduction_to_known_bit_wide_operand() {
        // `o == |v`, `a == &v`, `n == ~|v` with a 64-bit `v` and 1-bit results: the operand is
        // pinned (zero / all ones) by propagation, so the search cannot exhaust its budget
        for (op, w) in [
            (Un::ROr, 64),
            (Un::RAnd, 64),
            (Un::RNor, 64),
            (Un::RNand, 100),
        ] {
            let red = Node::new(1, false, K::Un(op, Box::new(var(1, w, false))));
            let p = prog(
                &[(1, false, false), (w, false, false)],
                vec![Con::Hard(Node::bin(
                    Bin::Eq,
                    1,
                    false,
                    var(0, 1, false),
                    red,
                ))],
            );
            for seed in 0..40 {
                let o = run(&p, seed, &[]);
                assert!(o.ok, "{op:?} seed {seed}");
                let full = (1i128 << w) - 1;
                let v = o.vals[1];
                let expect = match op {
                    Un::ROr => v != 0,
                    Un::RAnd => v == full,
                    Un::RNor => v == 0,
                    _ => v != full,
                };
                assert_eq!(o.vals[0] == 1, expect, "{op:?} seed {seed}");
            }
        }
    }

    #[test]
    fn pinned_bit_patterns_do_not_exhaust_the_search() {
        // e[63:32] == c1 && e[15:0] == c2 on 64 bits; (b & 0xFFF) == 0; c % 4096 == 0 with a
        // lower bound: alignment-style constraints are satisfiable on every seed
        let sel = |v: Node, lsb: i128, w: u32| {
            Node::new(w, false, K::Sel(Box::new(v), Box::new(c(lsb, 32, false))))
        };
        let eq = |a: Node, b: Node| Con::Hard(Node::bin(Bin::Eq, 1, false, a, b));
        let p = prog(
            &[(64, false, false), (32, false, false), (32, false, false)],
            vec![
                eq(sel(var(0, 64, false), 32, 32), c(0xdead_beef, 32, false)),
                eq(sel(var(0, 64, false), 0, 16), c(0x1234, 16, false)),
                eq(
                    Node::bin(Bin::And, 32, false, var(1, 32, false), c(0xfff, 32, false)),
                    c(0, 32, false),
                ),
                eq(
                    Node::bin(Bin::Mod, 32, false, var(2, 32, false), c(4096, 32, false)),
                    c(0, 32, false),
                ),
                Con::Hard(Node::bin(
                    Bin::Gt,
                    1,
                    false,
                    var(2, 32, false),
                    c(0x1000, 32, false),
                )),
            ],
        );
        for seed in 0..100 {
            let o = run(&p, seed, &[]);
            assert!(o.ok, "seed {seed}");
            assert_eq!(o.vals[0] >> 32, 0xdead_beef);
            assert_eq!(o.vals[0] & 0xffff, 0x1234);
            assert_eq!(o.vals[1] & 0xfff, 0);
            assert!(o.vals[2] % 4096 == 0 && o.vals[2] > 0x1000);
        }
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

    /// Random systems over three 4-bit variables: the solver finds a solution exactly when brute
    /// force does, and every solution it returns satisfies every constraint (propagation is sound).
    #[test]
    fn random_systems_agree_with_brute_force() {
        struct G(u64);
        impl G {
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
        fn gen_expr(g: &mut G, depth: u32, w: u32, s: bool, vars: &[(u32, bool)]) -> Node {
            // an expression of type (w, s)
            let leaf = depth == 0 || g.below(4) == 0;
            if leaf {
                if g.below(2) == 0 {
                    let i = g.below(vars.len() as u64) as usize;
                    let v = Node::new(vars[i].0, vars[i].1, K::Var(i as u32));
                    return if (vars[i].0, vars[i].1) == (w, s) {
                        v
                    } else {
                        Node::new(w, s, K::Cast(Box::new(v)))
                    };
                }
                return Node::konst(w, s, g.below(16) as i128 - 4);
            }
            match g.below(12) {
                0..=3 => {
                    let op = [Bin::Add, Bin::Sub, Bin::Mul, Bin::And, Bin::Or, Bin::Xor]
                        [g.below(6) as usize];
                    let a = gen_expr(g, depth - 1, w, s, vars);
                    let b = gen_expr(g, depth - 1, w, s, vars);
                    Node::bin(op, w, s, a, b)
                }
                4 => {
                    let a = gen_expr(g, depth - 1, w, s, vars);
                    let b = gen_expr(g, depth - 1, 3, false, vars);
                    let op = [Bin::Shl, Bin::Shr, Bin::AShr][g.below(3) as usize];
                    Node::bin(op, w, s, a, b)
                }
                5 => {
                    let c = gen_bool(g, depth - 1, vars);
                    let a = gen_expr(g, depth - 1, w, s, vars);
                    let b = gen_expr(g, depth - 1, w, s, vars);
                    Node::new(w, s, K::Cond(Box::new(c), Box::new(a), Box::new(b)))
                }
                6 => {
                    let a = gen_expr(g, depth - 1, w, s, vars);
                    Node::new(
                        w,
                        s,
                        K::Un([Un::Neg, Un::BNot][g.below(2) as usize], Box::new(a)),
                    )
                }
                7 => {
                    let a = gen_expr(g, depth - 1, 8, false, vars);
                    Node::new(
                        w,
                        s,
                        K::Sel(
                            Box::new(a),
                            Box::new(Node::konst(32, false, g.below(5) as i128)),
                        ),
                    )
                }
                8 => {
                    let a = gen_expr(g, depth - 1, w, s, vars);
                    let b = gen_expr(g, depth - 1, w, s, vars);
                    Node::bin([Bin::Div, Bin::Mod][g.below(2) as usize], w, s, a, b)
                }
                9 => {
                    let a = gen_expr(g, depth - 1, 2, false, vars);
                    let b = gen_expr(g, depth - 1, 3, false, vars);
                    let cat = Node::new(5, false, K::Cat(vec![a, b]));
                    Node::new(w, s, K::Cast(Box::new(cat)))
                }
                10 => {
                    let a = gen_expr(g, depth - 1, 4, false, vars);
                    let f = [Fun::CountOnes, Fun::OneHot, Fun::OneHot0][g.below(3) as usize];
                    let n = Node::new(4, false, K::Fun(f, Box::new(a)));
                    Node::new(w, s, K::Cast(Box::new(n)))
                }
                _ => {
                    let a = gen_expr(g, depth - 1, 4, true, vars);
                    Node::new(w, s, K::Cast(Box::new(a)))
                }
            }
        }
        fn gen_bool(g: &mut G, depth: u32, vars: &[(u32, bool)]) -> Node {
            let w = [4u32, 6][g.below(2) as usize];
            let s = g.below(2) == 0;
            match g.below(6) {
                0..=2 => {
                    let op =
                        [Bin::Eq, Bin::Ne, Bin::Lt, Bin::Le, Bin::Gt, Bin::Ge][g.below(6) as usize];
                    let a = gen_expr(g, depth.min(2), w, s, vars);
                    let b = gen_expr(g, depth.min(2), w, s, vars);
                    Node::bin(op, 1, false, a, b)
                }
                3 => {
                    let a = gen_bool(g, depth.saturating_sub(1), vars);
                    let b = gen_bool(g, depth.saturating_sub(1), vars);
                    let op = [Bin::LAnd, Bin::LOr, Bin::Impl][g.below(3) as usize];
                    Node::bin(op, 1, false, a, b)
                }
                4 => {
                    let x = gen_expr(g, 1, w, s, vars);
                    let items = (0..1 + g.below(3))
                        .map(|_| {
                            if g.below(2) == 0 {
                                Item::Val(Node::konst(w, s, g.below(8) as i128))
                            } else {
                                let lo = g.below(6) as i128;
                                Item::Range(
                                    Node::konst(w, s, lo),
                                    Node::konst(w, s, lo + g.below(5) as i128),
                                )
                            }
                        })
                        .collect();
                    Node::new(1, false, K::Inside(Box::new(x), items))
                }
                _ => {
                    let a = gen_expr(g, depth.min(2), w, s, vars);
                    Node::lnot(a)
                }
            }
        }
        let seed = std::env::var("SOLVE_FUZZ_SEED")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0x1234_5678_9abc_def1);
        let mut g = G(seed | 1);
        let mut agree = 0;
        let mut solved = 0;
        for case in 0..6000 {
            let vars: Vec<(u32, bool)> = (0..3).map(|_| (4u32, g.below(2) == 0)).collect();
            let ncons = 1 + g.below(3) as usize;
            let cons: Vec<Node> = (0..ncons).map(|_| gen_bool(&mut g, 3, &vars)).collect();
            // brute force
            let mut any = false;
            'outer: for a in 0..16i128 {
                for b in 0..16i128 {
                    for c in 0..16i128 {
                        let v = [
                            wrap(a, 4, vars[0].1),
                            wrap(b, 4, vars[1].1),
                            wrap(c, 4, vars[2].1),
                        ];
                        if cons.iter().all(|n| eval(n, &v) != 0) {
                            any = true;
                            break 'outer;
                        }
                    }
                }
            }
            let p = prog(
                &vars.iter().map(|&(w, s)| (w, s, false)).collect::<Vec<_>>(),
                cons.iter().cloned().map(Con::Hard).collect(),
            );
            let o = run(&p, 100 + case as u64, &[]);
            if o.ok {
                solved += 1;
                assert!(
                    cons.iter().all(|n| eval(n, &o.vals) != 0),
                    "case {case}: returned values violate a constraint: {:?} {:?}",
                    o.vals,
                    cons
                );
            }
            assert_eq!(
                o.ok, any,
                "case {case}: solver ok={} brute force={any}: {cons:?}",
                o.ok
            );
            agree += 1;
        }
        assert!(
            solved > 100,
            "too few satisfiable systems: {solved} of {agree}"
        );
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
