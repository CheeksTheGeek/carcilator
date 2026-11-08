//! Guarded reads of clocked units (v8-guard, `docs/spikes/v8-guard.md`).
//!
//! A clocked unit that reads a free-running counter beside an enable (`if (en) r <= timer;`) is
//! woken at every change of the counter although the read is dead while the enable is off. This
//! module finds, for every block of a unit body, the *facts* that hold on every path from the
//! entry to it: atoms of the form "variable `x` is non-zero / zero / equal / not equal to a
//! constant" that the branches on the way established. A variable read in a block with facts is
//! a guarded data read: a change of it need not wake the unit while the atoms are false, because
//! the unit would not read it. The guard variables themselves stay ordinary reads, so every
//! change of one wakes the unit (and the unit then runs on the current values of both).
//!
//! Only two-state native variables of at most 64 bits are atoms (an X/Z guard has no atom: the
//! read stays unguarded, so the unit runs).

use carc_ir::{
    BinOp, BlockId, Body, DefId, Design, Idx, Op, Place, Terminator, UnOp, ValueId, VarId,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum AtomKind {
    NonZero,
    Zero,
    Eq(u64),
    Ne(u64),
}

/// "Variable `var` (of the top state, `w` bits) satisfies `kind`".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Atom {
    pub var: usize,
    pub w: u32,
    pub kind: AtomKind,
}

impl Atom {
    /// The test on the state `s` as a Rust `bool` expression.
    pub fn expr(&self) -> String {
        let v = self.var;
        match self.kind {
            AtomKind::NonZero => format!("(s.v{v} != 0)"),
            AtomKind::Zero => format!("(s.v{v} == 0)"),
            AtomKind::Eq(c) => format!("(s.v{v} == {})", crate::fast::lit(u128::from(c), self.w)),
            AtomKind::Ne(c) => format!("(s.v{v} != {})", crate::fast::lit(u128::from(c), self.w)),
        }
    }

    /// How selective the test is (higher: false more often); only a heuristic for picking which
    /// atoms of a conjunction to test at the writer.
    pub fn score(&self) -> u32 {
        match self.kind {
            AtomKind::Eq(_) => 3,
            AtomKind::NonZero if self.w == 1 => 2,
            AtomKind::NonZero | AtomKind::Zero => 1,
            AtomKind::Ne(_) => 0,
        }
    }
}

/// Is the guarded wake on? Opt in with `CARC_GUARD_WAKE=1` (generation time); `CARC_NO_GUARD_WAKE=1` wins.
/// Off by default: measured on XiangShan mini-chisel3/6 it costs 2-3 % of the cycles (docs/spikes/v8-guard.md).
pub(crate) fn guard_wake() -> bool {
    std::env::var_os("CARC_GUARD_WAKE").is_some()
        && std::env::var_os("CARC_NO_GUARD_WAKE").is_none()
}

/// The facts a read is under: a disjunction of conjunctions of atoms.
pub(crate) type Conjs = Vec<Vec<Atom>>;

struct Ctx<'a> {
    d: &'a Design,
    def: DefId,
    body: &'a Body,
    fwd: &'a HashMap<usize, usize>,
}

impl Ctx<'_> {
    fn width(&self, v: ValueId) -> Option<u32> {
        self.d
            .types
            .bits_info(self.body.values[v].ty)
            .map(|i| i.width)
    }

    /// The whole two-state native variable a value reads (through zero-extension and casts).
    fn var_of(&self, v: ValueId) -> Option<(usize, u32)> {
        match &self.body.values[v].op {
            Op::Read(Place::Var(x)) => {
                let x = self.fwd.get(&x.index()).copied().unwrap_or(x.index());
                let w = crate::fast::nat_width_2s(self.d, self.def, VarId::new(x))?;
                (w <= 64).then_some((x, w))
            }
            Op::ZExt(a) | Op::Cast(a) => self.var_of(*a),
            _ => None,
        }
    }

    fn const_of(&self, v: ValueId) -> Option<u64> {
        match &self.body.values[v].op {
            Op::Const(carc_ir::Const::Bits(b)) => (b.width <= 64
                && b.unknown.iter().all(|u| *u == 0))
            .then(|| b.value.first().copied().unwrap_or(0)),
            Op::ZExt(a) | Op::Cast(a) => self.const_of(*a),
            _ => None,
        }
    }

    /// Atoms implied by `v` being true (`pol`) or false.
    fn atoms(&self, v: ValueId, pol: bool, out: &mut Vec<Atom>) {
        match &self.body.values[v].op {
            Op::Read(_) => {
                if let Some((var, w)) = self.var_of(v) {
                    let kind = if pol {
                        AtomKind::NonZero
                    } else {
                        AtomKind::Zero
                    };
                    out.push(Atom { var, w, kind });
                }
            }
            Op::ZExt(a) | Op::Cast(a) => self.atoms(*a, pol, out),
            Op::Un(UnOp::LogNot, a) => self.atoms(*a, !pol, out),
            Op::Un(UnOp::Not, a) if self.width(v) == Some(1) => self.atoms(*a, !pol, out),
            Op::Un(UnOp::RedOr, a) if matches!(self.body.values[*a].op, Op::Read(_)) => {
                self.atoms(*a, pol, out)
            }
            Op::Bin(BinOp::LogAnd, a, b) if pol => {
                self.atoms(*a, true, out);
                self.atoms(*b, true, out);
            }
            Op::Bin(BinOp::And, a, b) if pol && self.width(v) == Some(1) => {
                self.atoms(*a, true, out);
                self.atoms(*b, true, out);
            }
            Op::Bin(BinOp::LogOr, a, b) if !pol => {
                self.atoms(*a, false, out);
                self.atoms(*b, false, out);
            }
            Op::Bin(BinOp::Or, a, b) if !pol && self.width(v) == Some(1) => {
                self.atoms(*a, false, out);
                self.atoms(*b, false, out);
            }
            Op::Bin(op @ (BinOp::Eq | BinOp::CaseEq | BinOp::Ne | BinOp::CaseNe), a, b) => {
                let eq = matches!(op, BinOp::Eq | BinOp::CaseEq) == pol;
                let (x, c) = match (self.var_of(*a), self.const_of(*b)) {
                    (Some(x), Some(c)) => (x, c),
                    _ => match (self.var_of(*b), self.const_of(*a)) {
                        (Some(x), Some(c)) => (x, c),
                        _ => return,
                    },
                };
                let ((var, w), c) = (x, c);
                // a constant wider than the variable is never equal to it: no atom (weaker)
                if w < 64 && c >> w != 0 {
                    return;
                }
                let kind = match (eq, w, c) {
                    (true, 1, 1) | (false, 1, 0) => AtomKind::NonZero,
                    (true, 1, 0) | (false, 1, 1) => AtomKind::Zero,
                    (true, _, 0) => AtomKind::Zero,
                    (false, _, 0) => AtomKind::NonZero,
                    (true, _, c) => AtomKind::Eq(c),
                    (false, _, c) => AtomKind::Ne(c),
                };
                out.push(Atom { var, w, kind });
            }
            _ => {}
        }
    }
}

fn intersect(a: &[Atom], b: &[Atom]) -> Vec<Atom> {
    a.iter().filter(|x| b.contains(x)).copied().collect()
}

/// The atoms that hold in every block reachable from `entry`, over the jumps of `Jump`, `Branch`
/// and `Switch`. Empty when the graph has a back edge (loop) or no block has a fact.
pub(crate) fn block_facts(
    d: &Design,
    def: DefId,
    body: &Body,
    entry: BlockId,
    fwd: &HashMap<usize, usize>,
) -> HashMap<usize, Vec<Atom>> {
    let cx = Ctx { d, def, body, fwd };
    // reverse post-order of the forward graph; a back edge refuses the body
    let n = body.blocks.len();
    let mut color = vec![0u8; n];
    let mut post: Vec<usize> = Vec::new();
    let mut stack: Vec<(usize, Vec<BlockId>)> = vec![(entry.index(), body.successors(entry))];
    color[entry.index()] = 1;
    while let Some((b, succ)) = stack.last_mut() {
        match succ.pop() {
            Some(s) => match color[s.index()] {
                0 => {
                    color[s.index()] = 1;
                    let ss = body.successors(s);
                    stack.push((s.index(), ss));
                }
                1 => return HashMap::new(),
                _ => {}
            },
            None => {
                color[*b] = 2;
                post.push(*b);
                stack.pop();
            }
        }
    }
    post.reverse();
    let mut facts: HashMap<usize, Option<Vec<Atom>>> = HashMap::new();
    facts.insert(entry.index(), Some(Vec::new()));
    // the contribution of every predecessor edge, merged as the blocks come in order
    let mut any = false;
    for &b in &post {
        let here: Vec<Atom> = facts.get(&b).cloned().flatten().unwrap_or_default();
        let blk = &body.blocks[BlockId::new(b)];
        let mut edges: Vec<(BlockId, Vec<Atom>)> = Vec::new();
        match &blk.term {
            Terminator::Branch {
                cond, then_, else_, ..
            } if then_ != else_ => {
                let (mut t, mut e) = (here.clone(), here.clone());
                let mut at = Vec::new();
                cx.atoms(*cond, true, &mut at);
                t.extend(at);
                let mut ae = Vec::new();
                cx.atoms(*cond, false, &mut ae);
                e.extend(ae);
                t.sort();
                t.dedup();
                e.sort();
                e.dedup();
                edges.push((*then_, t));
                edges.push((*else_, e));
            }
            t => {
                for s in t.successors() {
                    edges.push((s, here.clone()));
                }
            }
        }
        for (s, f) in edges {
            let slot = facts.entry(s.index()).or_insert(None);
            *slot = Some(match slot.take() {
                None => f,
                Some(old) => intersect(&old, &f),
            });
        }
    }
    let mut out = HashMap::new();
    for (b, f) in facts {
        if let Some(f) = f
            && !f.is_empty()
        {
            any = true;
            out.insert(b, f);
        }
    }
    let _ = any;
    out
}
