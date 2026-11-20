// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bodies: SSA control-flow graphs (spec section 4).

use crate::define_id;
use crate::design::{FuncId, ProcId};
use crate::index::IndexVec;
use crate::ops::{EventExpr, Op};
use crate::types::{SrcLoc, Symbol, TimeUnit, TypeId};

define_id!(
    /// Body in `Definition::bodies`.
    BodyId,
    "body"
);
define_id!(
    /// Basic block in a body.
    BlockId,
    "bb"
);
define_id!(
    /// SSA value in a body.
    ValueId,
    "%"
);
define_id!(
    /// Local (automatic variable or temporary) in a body.
    LocalId,
    "loc"
);

/// A defining op with its type.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct ValueDef {
    /// Result type (`Void` for effect-only ops).
    pub ty: TypeId,
    /// The op.
    pub op: Op,
    /// Source location.
    pub loc: SrcLoc,
}

/// Direction of a function/task argument local.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ArgDir {
    Input,
    Output,
    Inout,
    Ref,
}

/// A body-local place.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct Local {
    /// Name (for printing).
    pub name: Symbol,
    /// Type.
    pub ty: TypeId,
    /// Direction if this local is an argument of the function/task.
    pub dir: Option<ArgDir>,
}

/// A basic block: ops in order, then a terminator.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct Block {
    /// Op results in execution order.
    pub ops: Vec<ValueId>,
    /// How control leaves the block.
    pub term: Terminator,
    /// Location of the terminator.
    pub term_loc: SrcLoc,
}

/// A CFG.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct Body {
    /// Blocks.
    pub blocks: IndexVec<BlockId, Block>,
    /// Values.
    pub values: IndexVec<ValueId, ValueDef>,
    /// Locals.
    pub locals: IndexVec<LocalId, Local>,
    /// Entry block.
    pub entry: BlockId,
    /// Function/task arguments, by position.
    pub params: Vec<LocalId>,
    /// The time unit this body's delays, `$time` and `%t` are in when it is not its Definition's
    /// (`carc-schedule`'s `flatten` merges instances of different `timescale`s into one Definition:
    /// each copied body keeps the unit of the instance it came from).
    #[serde(default)]
    pub time_unit: Option<TimeUnit>,
    /// The body of an `always @*` that elaboration turned into an explicit change-event process
    /// (LRM 9.2.2.2.2: `always @*` does not run at time 0 without an event, unlike `always_comb`).
    /// [`runs_at_time0`] is false for it, whatever the body computes, so the Verilator rule
    /// (a combinational `always @(x)` runs once at initialisation) does not apply.
    #[serde(default)]
    pub no_time0: bool,
}

impl Body {
    /// Successor blocks of `b` in terminator order.
    pub fn successors(&self, b: BlockId) -> Vec<BlockId> {
        self.blocks[b].term.successors()
    }
    /// True if any terminator can suspend the body (so it is a coroutine).
    pub fn may_suspend(&self) -> bool {
        self.blocks.iter().any(|b| b.term.is_suspending())
    }

    /// Small constant folding for select offsets: constants and `+ - * & | << >>`, zero-extension
    /// and truncation of them (slang leaves `1 - 1` style offsets of a `[N:0]` range unfolded).
    pub fn const_value(&self, v: ValueId) -> Option<u64> {
        use crate::ops::{BinOp, Op};
        match &self.values[v].op {
            Op::Const(crate::types::Const::Bits(b)) if b.unknown.iter().all(|u| *u == 0) => {
                (b.value.len() <= 1 && b.width <= 64).then(|| b.value.first().copied().unwrap_or(0))
            }
            Op::ZExt(a) | Op::Cast(a) | Op::Trunc(a) => self.const_value(*a),
            Op::Bin(op, a, b) => {
                let (x, y) = (self.const_value(*a)?, self.const_value(*b)?);
                match op {
                    BinOp::Add => Some(x.wrapping_add(y)),
                    BinOp::Sub => Some(x.wrapping_sub(y)),
                    BinOp::Mul => Some(x.wrapping_mul(y)),
                    BinOp::And => Some(x & y),
                    BinOp::Or => Some(x | y),
                    BinOp::Shl if y < 64 => Some(x << y),
                    BinOp::Shr if y < 64 => Some(x >> y),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The plain variables this body reads only through `Extract`s of a constant offset (`v[3]`,
    /// `bus[i*W +: W]` with `i` constant): variable -> the distinct `(lsb, width)` parts read.
    /// A variable with any other use of its value (an operand of another op, a terminator, an
    /// index of a place, a read that is never used, a non-constant offset, an offset that does not
    /// fit a `u32`) is left out, so is one also read through another kind of place.
    pub fn const_extract_reads(
        &self,
    ) -> std::collections::BTreeMap<crate::design::VarId, std::collections::BTreeSet<(u64, u32)>>
    {
        use crate::place::Place;
        use std::collections::{BTreeMap, BTreeSet};
        // per value: Some(parts) while every use so far is a constant extract
        let mut uses: BTreeMap<ValueId, Option<BTreeSet<(u64, u32)>>> = BTreeMap::new();
        let mut note = |id: ValueId, part: Option<(u64, u32)>| {
            let e = uses.entry(id).or_insert_with(|| Some(BTreeSet::new()));
            match (e.as_mut(), part) {
                (Some(set), Some(p)) => {
                    set.insert(p);
                }
                _ => *e = None,
            }
        };
        for vd in self.values.iter() {
            match &vd.op {
                Op::Extract { value, lsb, width } => {
                    let part = self
                        .const_value(*lsb)
                        .filter(|k| *k <= u64::from(u32::MAX))
                        .map(|k| (k, *width));
                    note(*value, part);
                    note(*lsb, None);
                }
                op => op.operands(&mut |x| note(x, None)),
            }
        }
        for b in self.blocks.iter() {
            b.term.operands(&mut |x| note(x, None));
        }
        let mut out: BTreeMap<crate::design::VarId, BTreeSet<(u64, u32)>> = BTreeMap::new();
        let mut whole: BTreeSet<crate::design::VarId> = BTreeSet::new();
        for (id, vd) in self.values.iter_enumerated() {
            let (Op::Read(p) | Op::Triggered(p)) = &vd.op else {
                continue;
            };
            let Some(Place::Var(v)) = p.root() else {
                continue;
            };
            let part = match (&vd.op, p, uses.get(&id)) {
                (Op::Read(_), Place::Var(_), Some(Some(parts))) => Some(parts),
                _ => None,
            };
            match part {
                Some(parts) => out.entry(*v).or_default().extend(parts.iter().copied()),
                None => {
                    whole.insert(*v);
                }
            }
        }
        out.retain(|v, _| !whole.contains(v));
        out
    }

    /// Variables an `always_comb` body reads through bits that none of its writes covers. LRM
    /// 9.2.2.2.1 leaves out of the implicit sensitivity list only the expressions the block also
    /// writes (by longest static prefix): a block that writes `v[1]` still wakes when `v[0]`
    /// changes (`prim_arbiter_fixed` is a tree of such blocks over one `req_tree`). A write is a
    /// constant part-select of a plain variable (`v[k]`, `v[k +: w]`) or the whole variable; a read
    /// is an `Extract` of a constant offset from a read of the variable, or the whole variable.
    /// Anything else (a call, a dynamic offset, an element or member select, a hierarchical
    /// place) keeps the variable excluded, as before.
    pub fn comb_uncovered_reads(&self) -> std::collections::BTreeSet<crate::design::VarId> {
        use crate::ops::{Arg, Op};
        use crate::place::Place;
        use std::collections::{BTreeMap, BTreeSet};
        type Ranges = Vec<(u64, u64)>;
        let mut wr: BTreeMap<crate::design::VarId, Ranges> = BTreeMap::new();
        let mut whole: BTreeSet<crate::design::VarId> = BTreeSet::new();
        let mut note = |me: &Self, p: &Place, wr: &mut BTreeMap<_, Ranges>| {
            let mut stack = vec![p];
            while let Some(p) = stack.pop() {
                match p {
                    Place::Concat(ps) => stack.extend(ps.iter()),
                    Place::Slice(b, lsb, w, _) if matches!(**b, Place::Var(_)) => {
                        let Place::Var(v) = **b else { unreachable!() };
                        match me.const_value(*lsb) {
                            Some(k) => wr.entry(v).or_default().push((k, k + u64::from(*w))),
                            None => {
                                whole.insert(v);
                            }
                        }
                    }
                    other => {
                        if let Some(Place::Var(v)) = other.root() {
                            whole.insert(*v);
                        }
                    }
                }
            }
        };
        for vd in self.values.iter() {
            match &vd.op {
                Op::Write { place, .. } => note(self, place, &mut wr),
                Op::Agg { target, .. } => note(self, target, &mut wr),
                Op::Call { args, .. } | Op::SysCall(_, args) | Op::DpiCall { args, .. } => {
                    for a in args {
                        if let Arg::Place(p) = a {
                            note(self, p, &mut wr);
                        }
                    }
                }
                _ => {}
            }
        }
        // how each `Read(Var v)` value is used
        let mut uses: BTreeMap<ValueId, Vec<Option<(u64, u64)>>> = BTreeMap::new();
        for vd in self.values.iter() {
            match &vd.op {
                Op::Extract { value, lsb, width } => {
                    let r = self.const_value(*lsb).map(|k| (k, k + u64::from(*width)));
                    uses.entry(*value).or_default().push(r);
                }
                op => op.operands(&mut |x| uses.entry(x).or_default().push(None)),
            }
        }
        // a value used by an `Extract` as its `lsb` operand is not a read of the variable's bits
        // either; `operands` is not consulted for `Extract` above, so count its `lsb` here
        for vd in self.values.iter() {
            if let Op::Extract { lsb, .. } = &vd.op {
                uses.entry(*lsb).or_default().push(None);
            }
        }
        let mut out = BTreeSet::new();
        for (id, vd) in self.values.iter_enumerated() {
            let Op::Read(Place::Var(v)) = &vd.op else {
                continue;
            };
            if whole.contains(v) {
                continue;
            }
            let Some(w) = wr.get(v) else { continue };
            let mut merged = w.clone();
            merged.sort_unstable();
            let mut m: Ranges = Vec::new();
            for (lo, hi) in merged {
                match m.last_mut() {
                    Some(l) if lo <= l.1 => l.1 = l.1.max(hi),
                    _ => m.push((lo, hi)),
                }
            }
            let covered = |(lo, hi): (u64, u64)| m.iter().any(|&(a, b)| a <= lo && hi <= b);
            let u = uses.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            if u.is_empty() {
                continue;
            }
            let all_parts = u.iter().all(Option::is_some);
            let uncovered = if all_parts {
                u.iter().flatten().any(|r| !covered(*r))
            } else {
                // a read of the whole variable, or of an unknown part, is not a write's expression
                true
            };
            if uncovered {
                out.insert(*v);
            }
        }
        out
    }

    /// Variables the body assigns as a whole, with a blocking assignment in its entry block, before
    /// anything in the body can read them (no earlier read of the variable, no call before the
    /// write). Every later read sees the body's own value, so the variable's old value, and a
    /// change made to it by another process, cannot change what the body computes. Empty for a
    /// body that can suspend (a read after a delay may see another process's value).
    pub fn written_first_vars(&self) -> Vec<crate::design::VarId> {
        use crate::ops::WriteKind;
        use crate::place::Place;
        let mut out: Vec<crate::design::VarId> = Vec::new();
        if self.may_suspend() {
            return out;
        }
        let mut read: Vec<crate::design::VarId> = Vec::new();
        for &v in &self.blocks[self.entry].ops {
            match &self.values[v].op {
                Op::Read(p) | Op::Triggered(p) => {
                    if let Some(Place::Var(x)) = p.root() {
                        read.push(*x);
                    }
                }
                Op::Write {
                    place: Place::Var(x),
                    kind: WriteKind::Blocking,
                    ..
                } if !read.contains(x) && !out.contains(x) => out.push(*x),
                Op::Call { .. } | Op::SysCall(..) | Op::DpiCall { .. } | Op::Dpi(..) => break,
                _ => {}
            }
        }
        out
    }
}

/// How `x`/`z` conditions branch.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum XBranch {
    /// LRM: an unknown condition takes the else branch.
    Else,
    /// Unknown condition takes the then branch.
    Then,
}

/// `case` flavours.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CaseMode {
    /// `case`: `===`.
    Case,
    /// `casez`: Z (and `?`) are wildcards in either operand.
    CaseZ,
    /// `casex`: X and Z are wildcards in either operand.
    CaseX,
    /// `case inside`: `==?`, item wildcards only, ranges allowed.
    Inside,
}

/// unique/priority qualifiers.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum UniqPrio {
    None,
    Unique,
    Unique0,
    Priority,
    /// A `unique if` chain lowered to a switch on `1'b1` over its conditions (LRM 12.4.2).
    IfUnique,
    /// `unique0 if`, or `unique if` that ends in `else` (no violation when none is true).
    IfUnique0,
    /// `priority if` without a final `else`.
    IfPriority,
}

impl UniqPrio {
    /// Is "no item/condition matched" a violation?
    pub fn reports_no_match(self) -> bool {
        matches!(
            self,
            UniqPrio::Unique | UniqPrio::Priority | UniqPrio::IfUnique | UniqPrio::IfPriority
        )
    }
    /// Is "more than one item/condition matched" a violation?
    pub fn checks_overlap(self) -> bool {
        matches!(
            self,
            UniqPrio::Unique | UniqPrio::Unique0 | UniqPrio::IfUnique | UniqPrio::IfUnique0
        )
    }
    /// Does the violation have no "no match" part (`unique0`)?
    pub fn is_unique0(self) -> bool {
        matches!(self, UniqPrio::Unique0 | UniqPrio::IfUnique0)
    }
    /// The text of a no-match report.
    pub fn no_match_msg(self) -> &'static str {
        match self {
            UniqPrio::IfUnique | UniqPrio::IfPriority => {
                "if statement has no true condition and no else"
            }
            _ => "case statement has no matching item and no default",
        }
    }
    /// The text of an overlap report.
    pub fn overlap_msg(self) -> &'static str {
        match self {
            UniqPrio::IfUnique | UniqPrio::IfUnique0 => {
                "if statement has more than one true condition"
            }
            _ => "case statement has more than one matching item",
        }
    }
}

/// Can two arms of this switch match one value? `false` when every item is a distinct known
/// constant of a plain `case`: a `unique` overlap check cannot fire and need not be emitted.
pub fn switch_may_overlap(body: &Body, cases: &[(CaseLabel, BlockId)], mode: CaseMode) -> bool {
    if mode != CaseMode::Case {
        return true;
    }
    let mut seen: std::collections::HashSet<(u32, Vec<u64>)> = Default::default();
    for (label, _) in cases {
        let mut mine: Vec<(u32, Vec<u64>)> = Vec::new();
        for it in &label.items {
            let CaseItem::Value(v) = it else { return true };
            let Op::Const(crate::types::Const::Bits(cb)) = &body.values[*v].op else {
                return true;
            };
            if cb.unknown.iter().any(|w| *w != 0) {
                return true;
            }
            let mut val = cb.value.clone();
            while val.last() == Some(&0) {
                val.pop();
            }
            mine.push((cb.width, val));
        }
        for k in &mine {
            if seen.contains(k) {
                return true;
            }
        }
        seen.extend(mine);
    }
    false
}

/// One item of a case label.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CaseItem {
    /// Match against a value.
    Value(ValueId),
    /// Inclusive range (only with `CaseMode::Inside`).
    Range(ValueId, ValueId),
}

/// All items of one `case` arm (`a, b, c:`).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub struct CaseLabel {
    /// Items; the arm matches if any item matches.
    pub items: Vec<CaseItem>,
}

/// `fork ... join` flavours.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum JoinKind {
    Join,
    JoinAny,
    JoinNone,
}

/// What `disable` kills.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Target {
    /// All forked children of the current thread (`disable fork`).
    ForkChildren,
    /// All threads of a process of this definition (`disable <named block>` at process level).
    Process(ProcId),
    /// The current activation of a task/function.
    Func(FuncId),
    /// A named block or fork of this definition (numbered by the front end): the thread that is
    /// inside it continues at the block's exit, every thread started inside it ends (LRM 9.6.2).
    Scope(u32),
}

/// `$finish`/`$stop` as terminators.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FinishKind {
    Finish(u8),
    Stop(u8),
}

/// Immediate assertion flavours.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AssertKind {
    Assert,
    Assume,
    Cover,
}

/// Block terminators.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub enum Terminator {
    /// Unconditional.
    Jump(BlockId),
    /// Two-way.
    Branch {
        cond: ValueId,
        then_: BlockId,
        else_: BlockId,
        x_is: XBranch,
    },
    /// Multi-way.
    Switch {
        value: ValueId,
        cases: Vec<(CaseLabel, BlockId)>,
        default: BlockId,
        mode: CaseMode,
        check: UniqPrio,
    },
    /// Leave the function, end one process iteration, or end a fork child.
    Return(Option<ValueId>),
    /// `#amount`; `amount` is in the definition's time unit.
    Delay { amount: ValueId, resume: BlockId },
    /// `@(...)`
    Wait { event: EventExpr, resume: BlockId },
    /// `wait (cond)`: `cond_body` returns a bit; resumes once it is true.
    WaitCond { cond_body: BodyId, resume: BlockId },
    /// `wait fork`: resumes once every child thread this thread forked has ended.
    WaitFork { resume: BlockId },
    /// `fork`: each branch block starts a child thread; the parent continues at `resume` per `join`.
    Fork {
        branches: Vec<BlockId>,
        join: JoinKind,
        resume: BlockId,
    },
    /// `disable` that has no successor (ends the thread, or the interpreter reports an error).
    /// Front ends emit `Op::Disable` instead, which continues with the next op.
    Disable(Target),
    /// Enter the named block/fork `scope` (see `Target::Scope`): continue at `body`; `disable` of
    /// the scope continues at `exit` instead. `exit` starts with `Op::ScopeLeave(scope)`. Used only
    /// for blocks that are disabled from another thread or that contain forks.
    ScopeEnter {
        scope: u32,
        body: BlockId,
        exit: BlockId,
    },
    /// End of simulation request; ends the thread.
    Finish(FinishKind),
    /// Immediate assertion: evaluate `cond`, continue at `pass` or `fail`.
    Assert {
        kind: AssertKind,
        cond: ValueId,
        pass: BlockId,
        fail: BlockId,
    },
    /// Never reached.
    Unreachable,
}

impl Terminator {
    /// Successor blocks (resume and branch targets; fork branches included).
    pub fn successors(&self) -> Vec<BlockId> {
        match self {
            Terminator::Jump(b) => vec![*b],
            Terminator::Branch { then_, else_, .. } => vec![*then_, *else_],
            Terminator::Switch { cases, default, .. } => {
                let mut v: Vec<BlockId> = cases.iter().map(|(_, b)| *b).collect();
                v.push(*default);
                v
            }
            Terminator::Delay { resume, .. }
            | Terminator::Wait { resume, .. }
            | Terminator::WaitCond { resume, .. }
            | Terminator::WaitFork { resume } => vec![*resume],
            Terminator::Fork {
                branches, resume, ..
            } => {
                let mut v = branches.clone();
                v.push(*resume);
                v
            }
            Terminator::Assert { pass, fail, .. } => vec![*pass, *fail],
            Terminator::ScopeEnter { body, exit, .. } => vec![*body, *exit],
            Terminator::Return(_)
            | Terminator::Disable(_)
            | Terminator::Finish(_)
            | Terminator::Unreachable => vec![],
        }
    }
    /// Visit value operands.
    pub fn operands(&self, f: &mut impl FnMut(ValueId)) {
        match self {
            Terminator::Branch { cond, .. } | Terminator::Assert { cond, .. } => f(*cond),
            Terminator::Switch { value, cases, .. } => {
                f(*value);
                for (l, _) in cases {
                    for it in &l.items {
                        match it {
                            CaseItem::Value(v) => f(*v),
                            CaseItem::Range(a, b) => {
                                f(*a);
                                f(*b);
                            }
                        }
                    }
                }
            }
            Terminator::Return(Some(v)) => f(*v),
            Terminator::Delay { amount, .. } => f(*amount),
            Terminator::Wait { event, .. } => {
                for t in &event.terms {
                    t.place.values(f);
                }
            }
            _ => {}
        }
    }
    /// Visit every successor block without allocating (same order as [`Terminator::successors`]).
    pub fn for_each_successor(&self, f: &mut impl FnMut(BlockId)) {
        match self {
            Terminator::Jump(b) => f(*b),
            Terminator::Branch { then_, else_, .. } => {
                f(*then_);
                f(*else_);
            }
            Terminator::Switch { cases, default, .. } => {
                cases.iter().for_each(|(_, b)| f(*b));
                f(*default);
            }
            Terminator::Delay { resume, .. }
            | Terminator::Wait { resume, .. }
            | Terminator::WaitCond { resume, .. }
            | Terminator::WaitFork { resume } => f(*resume),
            Terminator::Fork {
                branches, resume, ..
            } => {
                branches.iter().for_each(|b| f(*b));
                f(*resume);
            }
            Terminator::Assert { pass, fail, .. } => {
                f(*pass);
                f(*fail);
            }
            Terminator::ScopeEnter { body, exit, .. } => {
                f(*body);
                f(*exit);
            }
            Terminator::Return(_)
            | Terminator::Disable(_)
            | Terminator::Finish(_)
            | Terminator::Unreachable => {}
        }
    }
    /// Mutable visitor over the successor blocks (same order as [`Terminator::successors`]).
    pub fn successors_mut(&mut self, f: &mut impl FnMut(&mut BlockId)) {
        match self {
            Terminator::Jump(b) => f(b),
            Terminator::Branch { then_, else_, .. } => {
                f(then_);
                f(else_);
            }
            Terminator::Switch { cases, default, .. } => {
                cases.iter_mut().for_each(|(_, b)| f(b));
                f(default);
            }
            Terminator::Delay { resume, .. }
            | Terminator::Wait { resume, .. }
            | Terminator::WaitCond { resume, .. }
            | Terminator::WaitFork { resume } => f(resume),
            Terminator::Fork {
                branches, resume, ..
            } => {
                branches.iter_mut().for_each(&mut *f);
                f(resume);
            }
            Terminator::Assert { pass, fail, .. } => {
                f(pass);
                f(fail);
            }
            Terminator::ScopeEnter { body, exit, .. } => {
                f(body);
                f(exit);
            }
            Terminator::Return(_)
            | Terminator::Disable(_)
            | Terminator::Finish(_)
            | Terminator::Unreachable => {}
        }
    }
    /// Mutable form of [`Terminator::operands`]: visits the same operands in the same order.
    pub fn operands_mut(&mut self, f: &mut impl FnMut(&mut ValueId)) {
        match self {
            Terminator::Branch { cond, .. } | Terminator::Assert { cond, .. } => f(cond),
            Terminator::Switch { value, cases, .. } => {
                f(value);
                for (l, _) in cases {
                    for it in &mut l.items {
                        match it {
                            CaseItem::Value(v) => f(v),
                            CaseItem::Range(a, b) => {
                                f(a);
                                f(b);
                            }
                        }
                    }
                }
            }
            Terminator::Return(Some(v)) => f(v),
            Terminator::Delay { amount, .. } => f(amount),
            Terminator::Wait { event, .. } => {
                for t in &mut event.terms {
                    t.place.values_mut(f);
                }
            }
            _ => {}
        }
    }
    /// True for `Delay`, `Wait`, `WaitCond` and blocking `Fork`s.
    pub fn is_suspending(&self) -> bool {
        match self {
            Terminator::Delay { .. }
            | Terminator::Wait { .. }
            | Terminator::WaitCond { .. }
            | Terminator::WaitFork { .. } => true,
            Terminator::Fork { join, .. } => *join != JoinKind::JoinNone,
            _ => false,
        }
    }
}

/// Does `always @(ev) body` run once at time 0, as Verilator runs it? Verilator turns a clocked
/// process into a combinational one when every sensitivity is a plain change, nothing in it waits
/// or schedules (no non-blocking write, `force`, event trigger or task), and every variable it
/// reads before writing is in the sensitivity list or is a parameter (`V3Active.cpp`
/// `m_canBeComb`, which master keeps after #8911: only such a process fires at initialisation).
/// Any other `always @(x)` waits for a change (LRM 9.4.2). `task_call` says whether a call is to
/// a task (or to anything that may wait).
pub fn runs_at_time0(
    def: &crate::design::Definition,
    body: &Body,
    ev: &crate::ops::EventExpr,
    task_call: impl Fn(&crate::ops::Callee) -> bool,
) -> bool {
    !body.no_time0 && comb_like(def, body, ev, task_call, true)
}

/// An `always @*` that waits for its first event ([`Body::no_time0`]) whose body is a pure function of what it reads: the
/// [`runs_at_time0`] rule without the time reads (`$time` & co. give another value on a later run) and without a blocking write
/// to one of its own event terms (`always @* n++`). After its first run, running it again on unchanged terms changes nothing, so a
/// generator may evaluate it like a combinational process from then on; before it, the body must not run.
pub fn star_comb(
    def: &crate::design::Definition,
    body: &Body,
    ev: &crate::ops::EventExpr,
    task_call: impl Fn(&crate::ops::Callee) -> bool,
) -> bool {
    use crate::ops::{Op, WriteKind};
    if !body.no_time0 || !comb_like(def, body, ev, task_call, false) {
        return false;
    }
    let sens: Vec<_> = ev
        .terms
        .iter()
        .filter_map(|t| t.place.root().cloned())
        .collect();
    !body.blocks.iter().flat_map(|b| b.ops.iter()).any(|&v| {
        matches!(&body.values[v].op, Op::Write { kind: WriteKind::Blocking, place, .. }
            if place.root().is_some_and(|r| sens.contains(r)))
    })
}

fn comb_like(
    def: &crate::design::Definition,
    body: &Body,
    ev: &crate::ops::EventExpr,
    task_call: impl Fn(&crate::ops::Callee) -> bool,
    allow_time: bool,
) -> bool {
    use crate::design::{VarId, VarKind};
    use crate::ops::{Edge, WriteKind};
    use crate::place::Place;
    if ev.terms.is_empty() || ev.terms.iter().any(|t| t.edge != Edge::Change) || body.may_suspend()
    {
        return false;
    }
    let var_of = |p: &Place| -> Option<VarId> {
        match p.root() {
            Some(Place::Var(v)) => Some(*v),
            _ => None,
        }
    };
    let sens: Vec<VarId> = ev.terms.iter().filter_map(|t| var_of(&t.place)).collect();
    let mut written: Vec<VarId> = Vec::new();
    for blk in body.blocks.iter() {
        if matches!(blk.term, Terminator::Finish(_) | Terminator::Assert { .. }) {
            return false;
        }
        for &v in &blk.ops {
            match &body.values[v].op {
                Op::Call { callee, .. } if task_call(callee) => return false,
                Op::Trigger(_) | Op::NbTrigger(_) | Op::Dpi(..) | Op::DpiCall { .. } => {
                    return false;
                }
                // An impure node (`$display`, `$finish`, file and random calls) keeps the process
                // from being combinational (`if (!nodep->isPure()) m_canBeComb = false`).
                Op::SysCall(f, _) => {
                    use crate::ops::SysFn as F;
                    if matches!(f, F::Time | F::STime | F::RealTime) && !allow_time {
                        return false;
                    }
                    if !matches!(
                        f,
                        F::Time
                            | F::STime
                            | F::RealTime
                            | F::Clog2
                            | F::CountOnes
                            | F::OneHot
                            | F::OneHot0
                            | F::IsUnknown
                    ) {
                        return false;
                    }
                }
                Op::Write { kind, place, .. } => match kind {
                    WriteKind::Blocking => written.extend(var_of(place)),
                    _ => return false,
                },
                Op::Read(p) => {
                    if let Some(x) = var_of(p) {
                        let var = &def.vars[x];
                        // A declaration initialiser does not count: Verilator turns it into an
                        // `initial` assignment, so only a parameter has a fixed value.
                        let fixed = matches!(var.kind, VarKind::Param { .. });
                        if !written.contains(&x) && !sens.contains(&x) && !fixed {
                            return false;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    true
}
